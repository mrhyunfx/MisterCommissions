use serde::{Serialize, Serializer};

/// Error único de la app: un mensaje en español listo para mostrar.
#[derive(Debug, Clone, PartialEq)]
pub struct AppError(pub String);
pub type R<T> = Result<T, AppError>;

impl std::fmt::Display for AppError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for AppError {}

impl Serialize for AppError {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.0)
    }
}

pub fn err<T>(m: impl Into<String>) -> R<T> {
    Err(AppError(m.into()))
}

impl From<String> for AppError {
    fn from(s: String) -> Self {
        AppError(s)
    }
}
impl From<&str> for AppError {
    fn from(s: &str) -> Self {
        AppError(s.to_string())
    }
}
impl From<rusqlite::Error> for AppError {
    fn from(e: rusqlite::Error) -> Self {
        let m = e.to_string();
        if m.contains("FOREIGN KEY") {
            return AppError("No se puede completar: hay registros relacionados (por ejemplo pagos o comisiones) que dependen de este elemento.".into());
        }
        if m.contains("UNIQUE") {
            return AppError(format!("Ya existe un registro con ese identificador ({m})."));
        }
        AppError(format!("Error de base de datos: {m}"))
    }
}

macro_rules! from_err {
    ($($t:ty => $p:expr),*) => {
        $(impl From<$t> for AppError {
            fn from(e: $t) -> Self { AppError(format!("{}{}", $p, e)) }
        })*
    };
}
from_err!(
    std::io::Error => "Error de archivo: ",
    serde_json::Error => "JSON inválido: ",
    reqwest::Error => "Error de red: "
);
#[cfg(feature = "desktop")]
from_err!(
    keyring::Error => "Almacén de credenciales: ",
    tauri::Error => "Error interno: "
);
