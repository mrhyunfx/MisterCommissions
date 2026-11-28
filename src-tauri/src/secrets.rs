//! Claves en el almacén seguro del sistema (Administrador de credenciales de Windows / Secret Service en Linux).
//! Nunca se guardan en la base de datos, el frontend, los registros ni archivos de configuración.
use crate::error::*;

const SERVICE: &str = "MisterCommissions";
pub const OPENROUTER: &str = "openrouter_api_key";
pub const DISCORD: &str = "discord_bot_token";

fn entry(user: &str) -> R<keyring::Entry> {
    Ok(keyring::Entry::new(SERVICE, user)?)
}

pub fn get_named(user: &str) -> R<Option<String>> {
    match entry(user)?.get_password() {
        Ok(p) => Ok(Some(p)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub fn set_named(user: &str, key: &str) -> R<()> {
    let key = key.trim();
    if key.len() < 20 || key.len() > 300 || !key.chars().all(|c| c.is_ascii_graphic()) {
        return err("La clave no tiene un formato válido.");
    }
    entry(user)?.set_password(key)?;
    Ok(())
}

pub fn clear_named(user: &str) -> R<()> {
    match entry(user)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e.into()),
    }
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
