//! API keys en el almacén seguro del sistema (Administrador de credenciales de Windows / Secret Service en Linux).
//! Nunca se guardan en la base de datos, el frontend, los registros ni archivos de configuración.
use crate::error::*;

const SERVICE: &str = "MisterCommissions";
const USER: &str = "openrouter_api_key";

fn entry() -> R<keyring::Entry> {
    Ok(keyring::Entry::new(SERVICE, USER)?)
}

pub fn get() -> R<Option<String>> {
    match entry()?.get_password() {
        Ok(p) => Ok(Some(p)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub fn set(key: &str) -> R<()> {
    let key = key.trim();
    if key.len() < 20 || key.len() > 300 || !key.chars().all(|c| c.is_ascii_graphic()) {
        return err("La API key no tiene un formato válido.");
    }
    entry()?.set_password(key)?;
    Ok(())
}

pub fn clear() -> R<()> {
    match entry()?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e.into()),
    }
}
