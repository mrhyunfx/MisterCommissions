//! Claves en el almacén seguro del sistema (Administrador de credenciales de Windows / Secret Service en Linux).
//! Nunca se guardan en la base de datos, el frontend, los registros ni archivos de configuración.
use crate::error::*;

const SERVICE: &str = "MisterCommissions";
pub const OPENROUTER: &str = "openrouter_api_key";
pub const DISCORD: &str = "discord_bot_token";
pub const GEMINI: &str = "gemini_api_key";

pub const SERVER_TOKEN: &str = "server_token";

/// En el servidor (Docker) no hay almacén de credenciales: las claves llegan por variables de entorno
/// MC_SECRET_<USUARIO>, p. ej. MC_SECRET_DISCORD_BOT_TOKEN y MC_SECRET_OPENROUTER_API_KEY.
/// También se aceptan los nombres de despliegue DISCORD_BOT_TOKEN y OPENROUTER_API_KEY.
fn env(user: &str) -> Option<String> {
    let alias = match user {
        DISCORD => Some("DISCORD_BOT_TOKEN"),
        OPENROUTER => Some("OPENROUTER_API_KEY"),
        _ => None,
    };
    [Some(format!("MC_SECRET_{}", user.to_uppercase())), alias.map(String::from)]
        .into_iter()
        .flatten()
        .find_map(|k| std::env::var(k).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty()))
}

#[cfg(feature = "desktop")]
fn entry(user: &str) -> R<keyring::Entry> {
    Ok(keyring::Entry::new(SERVICE, user)?)
}

pub fn get_named(user: &str) -> R<Option<String>> {
    if let Some(v) = env(user) {
        return Ok(Some(v));
    }
    #[cfg(feature = "desktop")]
    {
        match entry(user)?.get_password() {
            Ok(p) => Ok(Some(p)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
    #[cfg(not(feature = "desktop"))]
    {
        let _ = SERVICE;
        Ok(None)
    }
}

pub fn set_named(user: &str, key: &str) -> R<()> {
    let key = key.trim();
    if key.len() < 20 || key.len() > 300 || !key.chars().all(|c| c.is_ascii_graphic()) {
        return err("La clave no tiene un formato válido.");
    }
    #[cfg(feature = "desktop")]
    {
        entry(user)?.set_password(key)?;
        Ok(())
    }
    #[cfg(not(feature = "desktop"))]
    {
        let _ = (user, key);
        err("En el servidor las claves se configuran con variables de entorno (MC_SECRET_…).")
    }
}

pub fn clear_named(user: &str) -> R<()> {
    #[cfg(feature = "desktop")]
    {
        match entry(user)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.into()),
        }
    }
    #[cfg(not(feature = "desktop"))]
    err(format!("En el servidor «{user}» se configura con variables de entorno."))
}

pub fn get() -> R<Option<String>> {
    get_named(OPENROUTER)
}
pub fn set(key: &str) -> R<()> {
    set_named(OPENROUTER, key)
}
pub fn clear() -> R<()> {
    clear_named(OPENROUTER)
}
