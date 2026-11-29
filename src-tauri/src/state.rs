//! Estado compartido de la app, independiente de Tauri: lo usan el escritorio, el servidor (VPS) y las pruebas.
use crate::ai;
use crate::error::*;
use rusqlite::Connection;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

pub struct AppState {
    pub db: Mutex<Option<Connection>>,
    pub dir: PathBuf,
    pub init_error: Mutex<Option<String>>,
    pub model: Mutex<Option<(ai::ModelInfo, Instant)>>,
    pub agent_busy: AtomicBool,
    pub inbox_busy: AtomicBool,
    /// Aviso a la interfaz cuando cambian los datos (el escritorio emite un evento; el servidor no hace nada).
    pub events: Box<dyn Fn(&str, i64) + Send + Sync>,
    /// Contador de cambios: los escritorios conectados a un servidor lo consultan para refrescar.
    pub changes: AtomicU64,
    /// Estado del bot de Discord (conexión, errores recientes).
    pub bot: Mutex<crate::bot::Status>,
    /// Señal para reiniciar el bot tras cambiar su configuración.
    pub bot_restart: tokio::sync::Notify,
    /// Trabajos de sincronización para el bot (importar, sincronizar un canal).
    pub bot_jobs: Mutex<Option<tokio::sync::mpsc::UnboundedSender<crate::bot::Job>>>,
    /// Escritorio conectado a un servidor remoto: el bot y la cola local se detienen para no duplicar trabajo.
    pub remote_mode: AtomicBool,
    /// Trabajador de la canalización de tickets en marcha.
    pub pipeline_busy: AtomicBool,
}

pub struct Guard<'a>(MutexGuard<'a, Option<Connection>>);
impl std::ops::Deref for Guard<'_> {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        self.0.as_ref().unwrap()
    }
}
impl std::ops::DerefMut for Guard<'_> {
    fn deref_mut(&mut self) -> &mut Connection {
        self.0.as_mut().unwrap()
    }
}

impl AppState {
    pub fn new(conn: Option<Connection>, dir: PathBuf, init_error: Option<String>) -> Self {
        AppState {
            db: Mutex::new(conn),
            dir,
            init_error: Mutex::new(init_error),
            model: Mutex::new(None),
            agent_busy: Default::default(),
            inbox_busy: Default::default(),
            events: Box::new(|_, _| {}),
            changes: Default::default(),
            bot: Default::default(),
            bot_restart: Default::default(),
            bot_jobs: Default::default(),
            remote_mode: Default::default(),
            pipeline_busy: Default::default(),
        }
    }
    pub fn conn(&self) -> R<Guard<'_>> {
        let g = self.db.lock().map_err(|_| AppError("Base de datos bloqueada.".into()))?;
        if g.is_none() {
            return err("La base de datos no está disponible. Restaura una copia de seguridad desde la pantalla de recuperación.");
        }
        Ok(Guard(g))
    }
    pub fn db_path(&self) -> PathBuf {
        self.dir.join("mistercommissions.db")
    }
    pub fn backups(&self) -> PathBuf {
        self.dir.join("backups")
    }
    pub fn notify(&self, what: &str, id: i64) {
        self.changes.fetch_add(1, Ordering::SeqCst);
        (self.events)(what, id);
    }
}
