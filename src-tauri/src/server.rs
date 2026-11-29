//! Backend del equipo (modo servidor remoto, p. ej. Northflank): API de comandos idéntica a la del escritorio,
//! cuentas individuales con contraseña (Argon2) y sesiones JWT. Los secretos (Discord, OpenRouter, PostgreSQL)
//! solo existen como variables de entorno del servidor; nunca viajan a los escritorios.
use crate::api;
use crate::error::*;
use crate::state::AppState;
use crate::store::{self, Store};
use rand_core::OsRng;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone)]
pub struct Srv {
    pub st: Arc<AppState>,
    pub store: Arc<Store>,
    pub jwt: Arc<String>,
    /// Intentos fallidos de inicio de sesión por usuario (bloqueo temporal).
    pub fails: Arc<Mutex<HashMap<String, (u32, Instant)>>>,
    /// Última vez que se guardó una instantánea en PostgreSQL.
    pub saved_at: Arc<Mutex<Option<String>>>,
    /// Serializa las escrituras de instantáneas.
    pub persist: Arc<tokio::sync::Mutex<()>>,
}

impl Srv {
    pub fn new(st: Arc<AppState>, store: Arc<Store>, jwt: String) -> Self {
        Srv { st, store, jwt: Arc::new(jwt), fails: Default::default(), saved_at: Default::default(), persist: Default::default() }
    }

    /// Guarda la base de trabajo en PostgreSQL si cambió. Devuelve true si escribió.
    pub async fn persist(&self) -> R<bool> {
        let _g = self.persist.lock().await;
        let bytes = {
            let c = self.st.conn()?;
            store::serialize(&c, &self.st.dir.join("persist.tmp"))?
        };
        let wrote = self.store.save(&bytes).await?;
        if wrote {
            if let Ok(mut s) = self.saved_at.lock() {
                *s = Some(crate::schema::now());
            }
        }
        Ok(wrote)
    }
}

#[derive(Serialize, Deserialize)]
struct Claims {
    sub: String,
    exp: usize,
}

const SESSION_DAYS: u64 = 30;

fn token_for(srv: &Srv, user: &str) -> R<String> {
    let exp = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default() + Duration::from_secs(SESSION_DAYS * 86400)).as_secs() as usize;
    jsonwebtoken::encode(&jsonwebtoken::Header::default(), &Claims { sub: user.into(), exp }, &jsonwebtoken::EncodingKey::from_secret(srv.jwt.as_bytes())).map_err(|e| AppError(format!("JWT: {e}")))
}

fn who(srv: &Srv, h: &HeaderMap) -> Option<String> {
    let tok = h.get("authorization")?.to_str().ok()?.strip_prefix("Bearer ")?;
    let v = jsonwebtoken::Validation::new(jsonwebtoken::Algorithm::HS256);
    jsonwebtoken::decode::<Claims>(tok.trim(), &jsonwebtoken::DecodingKey::from_secret(srv.jwt.as_bytes()), &v).ok().map(|d| d.claims.sub)
}

pub fn hash_password(pw: &str) -> R<String> {
    Argon2::default().hash_password(pw.as_bytes(), &SaltString::generate(&mut OsRng)).map(|h| h.to_string()).map_err(|e| AppError(format!("hash: {e}")))
}

fn verify_password(pw: &str, hash: &str) -> bool {
    PasswordHash::new(hash).is_ok_and(|h| Argon2::default().verify_password(pw.as_bytes(), &h).is_ok())
}

fn valid_user(u: &str, pw: &str) -> R<()> {
    if !(3..=32).contains(&u.len()) || !u.chars().all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c)) {
        return err("El usuario debe tener 3–32 caracteres: letras, números, «_», «-» o «.».");
    }
    if pw.chars().count() < 10 {
        return err("La contraseña debe tener al menos 10 caracteres.");
    }
    Ok(())
}

type Resp = (StatusCode, Json<Value>);
fn bad(code: StatusCode, msg: impl Into<String>) -> Resp {
    (code, Json(json!({"error": msg.into()})))
}

#[derive(Deserialize)]
struct Login {
    username: String,
    password: String,
}

/// Primera cuenta: solo cuando el servidor aún no tiene ninguna.
async fn setup(State(srv): State<Srv>, Json(b): Json<Login>) -> Resp {
    let u = b.username.trim().to_lowercase();
    if let Err(e) = valid_user(&u, &b.password) {
        return bad(StatusCode::BAD_REQUEST, e.0);
    }
    match srv.store.user_count().await {
        Ok(0) => {}
        Ok(_) => return bad(StatusCode::FORBIDDEN, "El servidor ya tiene cuentas: inicia sesión o pide a un integrante que te cree una."),
        Err(e) => return bad(StatusCode::SERVICE_UNAVAILABLE, e.0),
    }
    let r = async { srv.store.add_user(&u, &hash_password(&b.password)?).await?.then_some(()).ok_or("La cuenta ya existe.")?; token_for(&srv, &u) }.await;
    match r {
        Ok(t) => (StatusCode::OK, Json(json!({"token": t, "username": u}))),
        Err(e) => bad(StatusCode::BAD_REQUEST, e.0),
    }
}

async fn login(State(srv): State<Srv>, Json(b): Json<Login>) -> Resp {
    let u = b.username.trim().to_lowercase();
    if let Some((n, t)) = srv.fails.lock().ok().and_then(|f| f.get(&u).copied()) {
        if n >= 5 && t.elapsed() < Duration::from_secs(300) {
            return bad(StatusCode::TOO_MANY_REQUESTS, "Demasiados intentos fallidos; espera 5 minutos.");
        }
    }
    let hash = match srv.store.user_hash(&u).await {
        Ok(h) => h,
        Err(e) => return bad(StatusCode::SERVICE_UNAVAILABLE, e.0),
    };
    // Sin cuenta también se verifica un hash, para no revelar qué usuarios existen por el tiempo de respuesta.
    static DUMMY: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| hash_password("cuenta-inexistente").unwrap_or_default());
    let ok = verify_password(&b.password, hash.as_deref().unwrap_or(DUMMY.as_str())) && hash.is_some();
    if !ok {
        if let Ok(mut f) = srv.fails.lock() {
            let e = f.entry(u).or_insert((0, Instant::now()));
            *e = (e.0 + 1, Instant::now());
        }
        return bad(StatusCode::UNAUTHORIZED, "Usuario o contraseña incorrectos.");
    }
    if let Ok(mut f) = srv.fails.lock() {
        f.remove(&u);
    }
    match token_for(&srv, &u) {
        Ok(t) => (StatusCode::OK, Json(json!({"token": t, "username": u}))),
        Err(e) => bad(StatusCode::INTERNAL_SERVER_ERROR, e.0),
    }
}

/// Un integrante con sesión crea la cuenta del otro.
async fn add_user(State(srv): State<Srv>, h: HeaderMap, Json(b): Json<Login>) -> Resp {
    if who(&srv, &h).is_none() {
        return bad(StatusCode::UNAUTHORIZED, "Inicia sesión.");
    }
    let u = b.username.trim().to_lowercase();
    if let Err(e) = valid_user(&u, &b.password) {
        return bad(StatusCode::BAD_REQUEST, e.0);
    }
    match async { Ok::<_, AppError>(srv.store.add_user(&u, &hash_password(&b.password)?).await?) }.await {
        Ok(true) => (StatusCode::OK, Json(json!({"ok": true, "username": u}))),
        Ok(false) => bad(StatusCode::CONFLICT, "Ese usuario ya existe."),
        Err(e) => bad(StatusCode::BAD_REQUEST, e.0),
    }
}

#[derive(Deserialize)]
struct NewPassword {
    current: String,
    password: String,
}

async fn change_password(State(srv): State<Srv>, h: HeaderMap, Json(b): Json<NewPassword>) -> Resp {
    let Some(u) = who(&srv, &h) else { return bad(StatusCode::UNAUTHORIZED, "Inicia sesión.") };
    if let Err(e) = valid_user(&u, &b.password) {
        return bad(StatusCode::BAD_REQUEST, e.0);
    }
    // Una sesión robada o un equipo desatendido no bastan: hace falta la contraseña actual.
    match srv.store.user_hash(&u).await {
        Ok(Some(h)) if verify_password(&b.current, &h) => {}
        Ok(_) => return bad(StatusCode::BAD_REQUEST, "La contraseña actual no es correcta."),
        Err(e) => return bad(StatusCode::SERVICE_UNAVAILABLE, e.0),
    }
    match async { srv.store.set_password(&u, &hash_password(&b.password)?).await }.await {
        Ok(()) => (StatusCode::OK, Json(json!({"ok": true}))),
        Err(e) => bad(StatusCode::BAD_REQUEST, e.0),
    }
}

async fn call(State(srv): State<Srv>, h: HeaderMap, Json(body): Json<Value>) -> Resp {
    let Some(user) = who(&srv, &h) else { return bad(StatusCode::UNAUTHORIZED, "Sesión inválida o caducada: inicia sesión de nuevo.") };
    let cmd = body["cmd"].as_str().unwrap_or("");
    if api::LOCAL_ONLY.contains(&cmd) {
        return bad(StatusCode::BAD_REQUEST, "Este comando no está disponible en el servidor.");
    }
    match api::call(&srv.st, cmd, &body["args"]).await {
        Ok(v) => (StatusCode::OK, Json(json!({"result": v}))),
        Err(e) => {
            eprintln!("{user} · {cmd}: {e}");
            bad(StatusCode::BAD_REQUEST, e.0)
        }
    }
}

async fn changes(State(srv): State<Srv>, h: HeaderMap) -> Resp {
    let Some(user) = who(&srv, &h) else { return bad(StatusCode::UNAUTHORIZED, "Inicia sesión.") };
    let saved = srv.saved_at.lock().ok().and_then(|s| s.clone());
    (StatusCode::OK, Json(json!({"changes": srv.st.changes.load(Ordering::SeqCst), "saved_at": saved, "username": user})))
}

/// Estado público mínimo (sin datos del negocio ni secretos) para comprobar el servicio y el bot.
async fn health(State(srv): State<Srv>) -> Resp {
    let db = srv.st.conn().is_ok();
    let users = srv.store.user_count().await;
    let bot = srv.st.bot.lock().map(|b| json!({"state": b.state, "user": b.user, "guild": b.guild_name, "last_event_at": b.last_event_at, "error": b.error})).unwrap_or(Value::Null);
    let ok = db && users.is_ok();
    (
        if ok { StatusCode::OK } else { StatusCode::SERVICE_UNAVAILABLE },
        Json(json!({
            "ok": ok, "service": "mistercommissions", "version": env!("CARGO_PKG_VERSION"), "storage": srv.store.kind(),
            "storage_ok": users.is_ok(), "needs_setup": users.as_ref().is_ok_and(|n| *n == 0), "saved_at": srv.saved_at.lock().ok().and_then(|s| s.clone()), "bot": bot,
        })),
    )
}

/// Migración de los datos de un escritorio (archivo SQLite) a la base central. Valida el archivo, guarda antes
/// el estado actual en el historial de PostgreSQL y migra el esquema a la versión actual.
async fn import_sqlite(State(srv): State<Srv>, h: HeaderMap, body: Bytes) -> Resp {
    let Some(user) = who(&srv, &h) else { return bad(StatusCode::UNAUTHORIZED, "Inicia sesión.") };
    let r = async {
        if body.len() < 512 || !body.starts_with(b"SQLite format 3\0") {
            return err("El archivo no es una base de datos SQLite.");
        }
        srv.persist().await?;
        let tmp = srv.st.dir.join("import.tmp.db");
        std::fs::write(&tmp, &body)?;
        let res = (|| {
            crate::db::validate_backup(&tmp)?;
            let mut g = srv.st.db.lock().map_err(|_| AppError("Base de datos bloqueada.".into()))?;
            let c = g.as_mut().ok_or("La base del servidor no está disponible.")?;
            crate::db::restore(c, &tmp, &srv.st.backups())?;
            crate::db::version(c)
        })();
        let _ = std::fs::remove_file(&tmp);
        let v = res?;
        srv.persist().await?;
        srv.st.notify("import", 0);
        srv.st.bot_restart.notify_one();
        Ok(v)
    }
    .await;
    match r {
        Ok(v) => {
            eprintln!("{user} importó una base SQLite (esquema v{v})");
            (StatusCode::OK, Json(json!({"ok": true, "schema_version": v})))
        }
        Err(e) => bad(StatusCode::BAD_REQUEST, e.0),
    }
}

pub fn router(srv: Srv) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/api/setup", post(setup))
        .route("/api/login", post(login))
        .route("/api/users", post(add_user))
        .route("/api/password", post(change_password))
        .route("/api/changes", get(changes))
        .route("/api/call", post(call))
        .route("/api/import-sqlite", post(import_sqlite))
        .layer(axum::extract::DefaultBodyLimit::max(64 * 1024 * 1024))
        .with_state(srv)
}

/// Variables de despliegue: aplica una vez el servidor y las categorías de tickets (después se editan en la app).
pub fn apply_env(c: &rusqlite::Connection) -> R<()> {
    use crate::settings;
    if settings::get(c, "env_applied").is_some() {
        return Ok(());
    }
    let ids = |s: String| -> Vec<String> { s.split([',', ' ', ';']).map(str::trim).filter(|x| !x.is_empty()).map(String::from).collect() };
    let mut any = false;
    if let Ok(g) = std::env::var("DISCORD_GUILD_ID") {
        let g = g.trim().to_string();
        if !g.is_empty() {
            settings::set(c, "discord_guild", &json!(g))?;
            any = true;
        }
    }
    if let Ok(cats) = std::env::var("DISCORD_TICKET_CATEGORY_IDS") {
        let v = ids(cats);
        if !v.is_empty() {
            settings::set(c, "discord_categories", &json!(v))?;
        }
    }
    if any && crate::secrets::get_named(crate::secrets::DISCORD).ok().flatten().is_some() {
        settings::set(c, "discord_enabled", &json!(true))?;
    }
    settings::set_internal(c, "env_applied", &json!(true))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn accounts_jwt_sync_and_sqlite_import() {
        let dir = tempfile::tempdir().unwrap();
        let st = Arc::new(AppState::new(Some(crate::db::open_memory().unwrap()), dir.path().to_path_buf(), None));
        let srv = Srv::new(st.clone(), Arc::new(Store::memory()), "x".repeat(40));
        let app = router(srv.clone());
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let http = reqwest::Client::new();
        let post = |p: &str, b: Value, t: Option<&str>| {
            let mut r = http.post(format!("{base}{p}")).json(&b);
            if let Some(t) = t {
                r = r.bearer_auth(t);
            }
            r.send()
        };
        let h: Value = http.get(format!("{base}/health")).send().await.unwrap().json().await.unwrap();
        assert_eq!((h["ok"].as_bool(), h["needs_setup"].as_bool()), (Some(true), Some(true)));
        assert_eq!(post("/api/setup", json!({"username": "Obed", "password": "corta"}), None).await.unwrap().status(), 400);
        let r: Value = post("/api/setup", json!({"username": "Obed", "password": "una-clave-larga"}), None).await.unwrap().json().await.unwrap();
        let tok = r["token"].as_str().unwrap().to_string();
        assert_eq!(r["username"], "obed");
        assert_eq!(post("/api/setup", json!({"username": "otro", "password": "una-clave-larga"}), None).await.unwrap().status(), 403, "solo la primera cuenta");
        assert_eq!(post("/api/users", json!({"username": "socio", "password": "otra-clave-larga"}), Some(&tok)).await.unwrap().status(), 200);
        assert_eq!(post("/api/login", json!({"username": "socio", "password": "mal-mal-mal"}), None).await.unwrap().status(), 401);
        let r: Value = post("/api/login", json!({"username": "SOCIO", "password": "otra-clave-larga"}), None).await.unwrap().json().await.unwrap();
        let tok2 = r["token"].as_str().unwrap().to_string();
        assert_eq!(post("/api/call", json!({"cmd": "settings_get", "args": {}}), Some("falso")).await.unwrap().status(), 401);
        assert_eq!(post("/api/password", json!({"current": "no-es-esta-clave", "password": "nueva-clave-larga"}), Some(&tok2)).await.unwrap().status(), 400);
        assert_eq!(post("/api/password", json!({"current": "otra-clave-larga", "password": "nueva-clave-larga"}), Some(&tok2)).await.unwrap().status(), 200);
        assert_eq!(post("/api/login", json!({"username": "socio", "password": "nueva-clave-larga"}), None).await.unwrap().status(), 200);
        // Un integrante escribe, el otro lo ve y su contador de cambios avanza.
        let before: Value = http.get(format!("{base}/api/changes")).bearer_auth(&tok2).send().await.unwrap().json().await.unwrap();
        let r = post("/api/call", json!({"cmd": "entity_save", "args": {"entity": "clients", "data": {"name": "Kai"}}}), Some(&tok)).await.unwrap();
        assert_eq!(r.status(), 200);
        let after: Value = http.get(format!("{base}/api/changes")).bearer_auth(&tok2).send().await.unwrap().json().await.unwrap();
        assert!(after["changes"].as_u64() > before["changes"].as_u64());
        let v: Value = post("/api/call", json!({"cmd": "entity_list", "args": {"entity": "clients"}}), Some(&tok2)).await.unwrap().json().await.unwrap();
        assert_eq!(v["result"]["total"], 1);
        assert_eq!(post("/api/call", json!({"cmd": "backup_restore", "args": {"path": "/etc/passwd"}}), Some(&tok)).await.unwrap().status(), 400);
        // Persistencia: instantánea solo si cambió.
        assert!(srv.persist().await.unwrap());
        assert!(!srv.persist().await.unwrap());
        // Importar la base de un escritorio (otro archivo SQLite con 2 clientes).
        let src = dir.path().join("escritorio.db");
        {
            let c = crate::db::open(&src, &dir.path().join("b")).unwrap();
            for n in ["Luna", "Rex"] {
                crate::schema::save(&c, crate::schema::entity("clients").unwrap(), json!({"name": n}).as_object().unwrap()).unwrap();
            }
        }
        let bytes = std::fs::read(&src).unwrap();
        let r = http.post(format!("{base}/api/import-sqlite")).bearer_auth(&tok).body(b"basura".to_vec()).send().await.unwrap();
        assert_eq!(r.status(), 400);
        let r = http.post(format!("{base}/api/import-sqlite")).bearer_auth(&tok).body(bytes).send().await.unwrap();
        assert_eq!(r.status(), 200);
        let v: Value = post("/api/call", json!({"cmd": "entity_list", "args": {"entity": "clients"}}), Some(&tok2)).await.unwrap().json().await.unwrap();
        assert_eq!(v["result"]["total"], 2);
        // La instantánea guardada en el almacén contiene los datos importados.
        let snap = srv.store.latest().await.unwrap().unwrap();
        let p = dir.path().join("check.db");
        std::fs::write(&p, snap).unwrap();
        let n: i64 = rusqlite::Connection::open(&p).unwrap().query_row("SELECT COUNT(*) FROM clients", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 2);
    }
}
