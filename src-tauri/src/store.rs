//! Almacén duradero del servidor en PostgreSQL: cuentas del equipo y la base de trabajo.
//! La lógica de la app sigue usando SQLite en el contenedor (la misma de escritorio, probada); su contenido se
//! guarda en PostgreSQL como instantáneas versionadas cada pocos segundos y al apagar. Al arrancar se restaura la
//! última, así que un redeploy o la pérdida del disco del contenedor no borran datos.
use crate::error::*;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::Mutex;

/// Instantáneas que se conservan como historial (copias de seguridad dentro de PostgreSQL).
pub const KEEP: i64 = 20;

pub enum Store {
    Pg(Pg),
    /// Sin DATABASE_URL (pruebas o desarrollo): todo en memoria y se pierde al reiniciar.
    Mem(Mutex<Mem>),
}

#[derive(Default)]
pub struct Mem {
    users: HashMap<String, String>,
    snaps: Vec<Vec<u8>>,
}

pub struct Pg {
    url: String,
    client: tokio::sync::Mutex<Option<tokio_postgres::Client>>,
}

pub fn sha(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

/// sslmode como libpq: disable (sin TLS), prefer (por defecto), require (TLS sin verificar el certificado),
/// verify-ca / verify-full (TLS verificando el certificado).
fn parse_url(url: &str) -> R<(tokio_postgres::Config, bool, bool)> {
    let (base, query) = url.split_once('?').unwrap_or((url, ""));
    let mut mode = "prefer".to_string();
    let rest: Vec<&str> = query
        .split('&')
        .filter(|kv| {
            if let Some(v) = kv.strip_prefix("sslmode=") {
                mode = v.to_string();
                false
            } else {
                !kv.is_empty()
            }
        })
        .collect();
    let clean = if rest.is_empty() { base.to_string() } else { format!("{base}?{}", rest.join("&")) };
    let mut cfg: tokio_postgres::Config = clean.parse().map_err(|e| AppError(format!("DATABASE_URL inválida: {e}")))?;
    let (ssl, verify) = match mode.as_str() {
        "disable" => (tokio_postgres::config::SslMode::Disable, false),
        "require" => (tokio_postgres::config::SslMode::Require, false),
        "verify-ca" | "verify-full" => (tokio_postgres::config::SslMode::Require, true),
        _ => (tokio_postgres::config::SslMode::Prefer, false),
    };
    cfg.ssl_mode(ssl);
    Ok((cfg, verify, mode == "disable"))
}

impl Pg {
    async fn connect(&self) -> R<tokio_postgres::Client> {
        let (cfg, verify, plain) = parse_url(&self.url)?;
        let pg = |e: tokio_postgres::Error| AppError(format!("PostgreSQL: {e}"));
        if plain {
            let (client, conn) = cfg.connect(tokio_postgres::NoTls).await.map_err(pg)?;
            tokio::spawn(async move {
                if let Err(e) = conn.await {
                    eprintln!("postgres: {e}");
                }
            });
            return Ok(client);
        }
        let tls = native_tls::TlsConnector::builder()
            .danger_accept_invalid_certs(!verify)
            .danger_accept_invalid_hostnames(!verify)
            .build()
            .map_err(|e| AppError(format!("TLS: {e}")))?;
        let (client, conn) = cfg.connect(postgres_native_tls::MakeTlsConnector::new(tls)).await.map_err(pg)?;
        tokio::spawn(async move {
            if let Err(e) = conn.await {
                eprintln!("postgres: {e}");
            }
        });
        Ok(client)
    }

    /// Cliente vivo; si la conexión se cayó, se reconecta.
    async fn with<T>(&self, f: impl AsyncFnOnce(&tokio_postgres::Client) -> Result<T, tokio_postgres::Error>) -> R<T> {
        let mut g = self.client.lock().await;
        if g.as_ref().is_none_or(|c| c.is_closed()) {
            *g = Some(self.connect().await?);
        }
        let r = f(g.as_ref().unwrap()).await;
        if r.is_err() && g.as_ref().is_some_and(|c| c.is_closed()) {
            *g = None;
        }
        r.map_err(|e| AppError(format!("PostgreSQL: {e}")))
    }
}

impl Store {
    pub fn postgres(url: &str) -> R<Store> {
        parse_url(url)?;
        Ok(Store::Pg(Pg { url: url.to_string(), client: Default::default() }))
    }
    pub fn memory() -> Store {
        Store::Mem(Default::default())
    }
    pub fn kind(&self) -> &'static str {
        match self {
            Store::Pg(_) => "postgres",
            Store::Mem(_) => "memoria",
        }
    }

    pub async fn init(&self) -> R<()> {
        if let Store::Pg(p) = self {
            p.with(async |c| {
                c.batch_execute(
                    "CREATE TABLE IF NOT EXISTS mc_users (username TEXT PRIMARY KEY, password_hash TEXT NOT NULL, created_at TIMESTAMPTZ NOT NULL DEFAULT now());
                     CREATE TABLE IF NOT EXISTS mc_snapshots (id BIGSERIAL PRIMARY KEY, created_at TIMESTAMPTZ NOT NULL DEFAULT now(), size INTEGER NOT NULL, sha TEXT NOT NULL, data BYTEA NOT NULL);",
                )
                .await
            })
            .await?;
        }
        Ok(())
    }

    pub async fn user_count(&self) -> R<i64> {
        match self {
            Store::Pg(p) => p.with(async |c| c.query_one("SELECT COUNT(*) FROM mc_users", &[]).await.map(|r| r.get(0))).await,
            Store::Mem(m) => Ok(m.lock().map(|m| m.users.len() as i64).unwrap_or(0)),
        }
    }

    pub async fn user_hash(&self, name: &str) -> R<Option<String>> {
        match self {
            Store::Pg(p) => p.with(async |c| c.query_opt("SELECT password_hash FROM mc_users WHERE username = $1", &[&name]).await.map(|r| r.map(|r| r.get(0)))).await,
            Store::Mem(m) => Ok(m.lock().ok().and_then(|m| m.users.get(name).cloned())),
        }
    }

    /// Crea una cuenta; false si el nombre ya existe.
    pub async fn add_user(&self, name: &str, hash: &str) -> R<bool> {
        match self {
            Store::Pg(p) => p.with(async |c| c.execute("INSERT INTO mc_users (username, password_hash) VALUES ($1, $2) ON CONFLICT DO NOTHING", &[&name, &hash]).await.map(|n| n == 1)).await,
            Store::Mem(m) => {
                let mut m = m.lock().map_err(|_| AppError("bloqueo".into()))?;
                if m.users.contains_key(name) {
                    return Ok(false);
                }
                m.users.insert(name.into(), hash.into());
                Ok(true)
            }
        }
    }

    pub async fn set_password(&self, name: &str, hash: &str) -> R<()> {
        match self {
            Store::Pg(p) => p.with(async |c| c.execute("UPDATE mc_users SET password_hash = $2 WHERE username = $1", &[&name, &hash]).await.map(|_| ())).await,
            Store::Mem(m) => {
                if let Ok(mut m) = m.lock() {
                    m.users.insert(name.into(), hash.into());
                }
                Ok(())
            }
        }
    }

    pub async fn latest(&self) -> R<Option<Vec<u8>>> {
        match self {
            Store::Pg(p) => p.with(async |c| c.query_opt("SELECT data FROM mc_snapshots ORDER BY id DESC LIMIT 1", &[]).await.map(|r| r.map(|r| r.get(0)))).await,
            Store::Mem(m) => Ok(m.lock().ok().and_then(|m| m.snaps.last().cloned())),
        }
    }

    /// Guarda una instantánea si cambió respecto a la última y recorta el historial.
    pub async fn save(&self, data: &[u8]) -> R<bool> {
        let h = sha(data);
        match self {
            Store::Pg(p) => {
                p.with(async |c| {
                    let last: Option<String> = c.query_opt("SELECT sha FROM mc_snapshots ORDER BY id DESC LIMIT 1", &[]).await?.map(|r| r.get(0));
                    if last.as_deref() == Some(h.as_str()) {
                        return Ok(false);
                    }
                    c.execute("INSERT INTO mc_snapshots (size, sha, data) VALUES ($1, $2, $3)", &[&(data.len() as i32), &h, &data]).await?;
                    c.execute("DELETE FROM mc_snapshots WHERE id NOT IN (SELECT id FROM mc_snapshots ORDER BY id DESC LIMIT $1)", &[&KEEP]).await?;
                    Ok(true)
                })
                .await
            }
            Store::Mem(m) => {
                let mut m = m.lock().map_err(|_| AppError("bloqueo".into()))?;
                if m.snaps.last().is_some_and(|s| sha(s) == h) {
                    return Ok(false);
                }
                m.snaps.push(data.to_vec());
                let n = m.snaps.len();
                if n as i64 > KEEP {
                    m.snaps.drain(..n - KEEP as usize);
                }
                Ok(true)
            }
        }
    }
}

/// Copia consistente de la base SQLite en bytes (API de backup de SQLite).
pub fn serialize(conn: &rusqlite::Connection, tmp: &std::path::Path) -> R<Vec<u8>> {
    let _ = std::fs::remove_file(tmp);
    conn.backup(rusqlite::DatabaseName::Main, tmp, None)?;
    let b = std::fs::read(tmp)?;
    let _ = std::fs::remove_file(tmp);
    Ok(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sslmodes() {
        let (_, v, plain) = parse_url("postgres://u:p@h:5432/db?sslmode=disable").unwrap();
        assert!(plain && !v);
        let (c, v, plain) = parse_url("postgresql://u:p@h:5432/db?sslmode=verify-full&application_name=mc").unwrap();
        assert!(!plain && v);
        assert_eq!(c.get_application_name(), Some("mc"));
        let (c, _, _) = parse_url("postgres://u:p@h/db").unwrap();
        assert_eq!(c.get_ssl_mode(), tokio_postgres::config::SslMode::Prefer);
        assert!(Store::postgres("no es una url").is_err());
    }

    #[tokio::test]
    async fn memory_store_dedupes_and_prunes() {
        let s = Store::memory();
        assert!(s.add_user("obed", "h").await.unwrap());
        assert!(!s.add_user("obed", "h2").await.unwrap());
        assert_eq!(s.user_count().await.unwrap(), 1);
        assert!(s.save(b"a").await.unwrap());
        assert!(!s.save(b"a").await.unwrap());
        for i in 0..30u8 {
            s.save(&[i, 1]).await.unwrap();
        }
        assert_eq!(s.latest().await.unwrap().unwrap(), vec![29, 1]);
    }

    /// PostgreSQL real: TEST_DATABASE_URL=postgres://... cargo test --features server store -- --ignored
    #[tokio::test]
    #[ignore]
    async fn real_postgres_roundtrip() {
        let s = Store::postgres(&std::env::var("TEST_DATABASE_URL").unwrap()).unwrap();
        s.init().await.unwrap();
        s.init().await.unwrap();
        let name = format!("prueba{}", std::process::id());
        assert!(s.add_user(&name, "hash").await.unwrap());
        assert_eq!(s.user_hash(&name).await.unwrap().as_deref(), Some("hash"));
        let data: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        s.save(&data).await.unwrap();
        assert!(!s.save(&data).await.unwrap());
        assert_eq!(s.latest().await.unwrap().unwrap(), data);
    }
}
