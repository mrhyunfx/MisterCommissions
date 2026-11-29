//! Apertura de SQLite, migraciones versionadas (PRAGMA user_version) con copia automática previa y copias de seguridad.
use crate::error::*;
use chrono::Local;
use rusqlite::{Connection, DatabaseName, OpenFlags};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/001_init.sql"),
    include_str!("../migrations/002_agent.sql"),
    include_str!("../migrations/003_discord.sql"),
    include_str!("../migrations/004_ai_queue.sql"),
    include_str!("../migrations/005_ticket_status.sql"),
    include_str!("../migrations/006_pipeline.sql"),
    include_str!("../migrations/007_images.sql"),
];

fn pragmas(conn: &Connection) -> R<()> {
    conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA busy_timeout = 4000;")?;
    Ok(())
}

pub fn version(conn: &Connection) -> R<usize> {
    Ok(conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? as usize)
}

/// Abre (o crea) la base de datos. Antes de migrar una base existente guarda una copia en `backups`.
pub fn open(path: &Path, backups: &Path) -> R<Connection> {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p)?;
    }
    let mut conn = Connection::open(path)?;
    pragmas(&conn)?;
    let v = version(&conn)?;
    if v > MIGRATIONS.len() {
        return err("La base de datos fue creada por una versión más reciente de MisterCommissions. Actualiza la aplicación.");
    }
    if v > 0 && v < MIGRATIONS.len() {
        snapshot(&conn, backups, "antes-de-migrar")?;
    }
    migrate(&mut conn)?;
    Ok(conn)
}

pub fn open_memory() -> R<Connection> {
    let mut conn = Connection::open_in_memory()?;
    conn.execute_batch("PRAGMA foreign_keys = ON;")?;
    migrate(&mut conn)?;
    Ok(conn)
}

/// Cada migración corre en su propia transacción: si falla, la base queda como estaba.
pub fn migrate(conn: &mut Connection) -> R<()> {
    let v = version(conn)?;
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(v) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql).map_err(|e| AppError(format!("Falló la migración {}: {e}. Tus datos no se modificaron.", i + 1)))?;
        tx.pragma_update(None, "user_version", (i + 1) as i64)?;
        tx.commit()?;
    }
    crate::domain::seed(conn)?;
    Ok(())
}

fn safe(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '-' }).collect()
}

pub fn snapshot(conn: &Connection, dir: &Path, reason: &str) -> R<PathBuf> {
    std::fs::create_dir_all(dir)?;
    // Milisegundos + sufijo: dos copias en el mismo segundo nunca se sobrescriben.
    let stamp = Local::now().format("%Y%m%d-%H%M%S%3f");
    let mut p = dir.join(format!("mc-{stamp}-{}.db", safe(reason)));
    let mut n = 1;
    while p.exists() {
        p = dir.join(format!("mc-{stamp}{n}-{}.db", safe(reason)));
        n += 1;
    }
    conn.backup(DatabaseName::Main, &p, None)?;
    Ok(p)
}

pub fn list_backups(dir: &Path) -> R<Vec<Value>> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "db") {
                let md = e.metadata()?;
                let modified = md.modified().ok().map(|t| chrono::DateTime::<Local>::from(t).format("%Y-%m-%dT%H:%M:%S").to_string());
                out.push(json!({"name": e.file_name().to_string_lossy(), "path": p.to_string_lossy(), "size": md.len(), "modified": modified}));
            }
        }
    }
    out.sort_by(|a, b| b["name"].as_str().cmp(&a["name"].as_str()));
    Ok(out)
}

/// Copia automática diaria; conserva las 30 automáticas más recientes.
pub fn auto_backup(conn: &Connection, dir: &Path) -> R<Option<PathBuf>> {
    let today = Local::now().format("mc-%Y%m%d-").to_string();
    let all = list_backups(dir)?;
    let has_today = all.iter().any(|b| b["name"].as_str().is_some_and(|n| n.starts_with(&today) && n.ends_with("-auto.db")));
    let made = if has_today { None } else { Some(snapshot(conn, dir, "auto")?) };
    let autos: Vec<_> = list_backups(dir)?.into_iter().filter(|b| b["name"].as_str().is_some_and(|n| n.ends_with("-auto.db"))).collect();
    for b in autos.iter().skip(30) {
        if let Some(p) = b["path"].as_str() {
            let _ = std::fs::remove_file(p);
        }
    }
    Ok(made)
}

/// Comprueba que un archivo es una copia válida de MisterCommissions.
pub fn validate_backup(src: &Path) -> R<usize> {
    let c = Connection::open_with_flags(src, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_| AppError("No se pudo abrir el archivo como base de datos.".into()))?;
    let ok: String = c.query_row("PRAGMA quick_check", [], |r| r.get(0)).map_err(|_| AppError("El archivo no es una base de datos SQLite válida.".into()))?;
    if ok != "ok" {
        return err("La copia de seguridad está dañada.");
    }
    let has: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='commissions')", [], |r| r.get(0))?;
    let v = version(&c)?;
    if !has || v == 0 {
        return err("El archivo no es una copia de seguridad de MisterCommissions.");
    }
    if v > MIGRATIONS.len() {
        return err("La copia es de una versión más reciente de la aplicación.");
    }
    Ok(v)
}

/// Restaura una copia. Antes guarda el estado actual para poder deshacer.
pub fn restore(conn: &mut Connection, src: &Path, dir: &Path) -> R<PathBuf> {
    validate_backup(src)?;
    let safety = snapshot(conn, dir, "antes-de-restaurar")?;
    conn.restore(DatabaseName::Main, src, None::<fn(rusqlite::backup::Progress)>)?;
    pragmas(conn)?;
    migrate(conn)?;
    Ok(safety)
}
