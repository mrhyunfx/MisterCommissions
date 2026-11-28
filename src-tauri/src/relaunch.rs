//! Reinicio tras actualizar en Windows. El instalador NSIS intenta reabrir la app con `/R`, pero en algunas cuentas
//! (p. ej. el Administrador integrado) ese reinicio falla en silencio. Antes de instalar, la app deja una copia de sí
//! misma en %TEMP% que espera a que el ejecutable instalado cambie y el instalador termine, y entonces reabre la app
//! (solo si NSIS no lo hizo ya).
#![cfg_attr(not(windows), allow(unused_imports, dead_code))]
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

pub const FLAG: &str = "--relaunch-after-update";

fn stamp(p: &Path) -> Option<(u64, SystemTime)> {
    let m = std::fs::metadata(p).ok()?;
    Some((m.len(), m.modified().ok()?))
}

#[cfg(windows)]
fn running(image_filter: &str) -> bool {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("tasklist")
        .args(["/FI", &format!("IMAGENAME eq {image_filter}"), "/FO", "CSV", "/NH"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).contains(".exe"))
        .unwrap_or(false)
}

/// Lanza el ayudante desacoplado. Llamar justo antes de `install()`.
#[cfg(windows)]
pub fn prepare() -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let (len, modified) = stamp(&exe).ok_or("No se pudo leer el ejecutable actual.")?;
    let helper = std::env::temp_dir().join("mc-relaunch-helper.exe");
    std::fs::copy(&exe, &helper).map_err(|e| e.to_string())?;
    let secs = modified.duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    std::process::Command::new(&helper)
        .arg(FLAG)
        .arg(&exe)
        .arg(len.to_string())
        .arg(secs.to_string())
        .creation_flags(DETACHED_PROCESS | CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(not(windows))]
pub fn prepare() -> Result<(), String> {
    Ok(())
}

/// Punto de entrada del ayudante: devuelve true si el proceso se lanzó en modo ayudante.
pub fn maybe_run() -> bool {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) != Some(FLAG) || args.len() < 5 {
        return false;
    }
    #[cfg(windows)]
    {
        let target = PathBuf::from(&args[2]);
        let len: u64 = args[3].parse().unwrap_or(0);
        let secs: u64 = args[4].parse().unwrap_or(0);
        let deadline = Instant::now() + Duration::from_secs(15 * 60);
        // 1) Espera a que el instalador reemplace el ejecutable (tamaño o fecha distintos).
        loop {
            if Instant::now() > deadline {
                return true;
            }
            if let Some((l, m)) = stamp(&target) {
                let s = m.duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                if l != len || s != secs {
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        // 2) Espera a que termine el instalador ("MisterCommissions-x.y.z-installer.exe").
        let mut quiet = 0;
        while quiet < 3 && Instant::now() < deadline {
            quiet = if running("MisterCommissions*") { 0 } else { quiet + 1 };
            std::thread::sleep(Duration::from_millis(700));
        }
        // 3) Reabre solo si el instalador no lo hizo.
        std::thread::sleep(Duration::from_millis(1500));
        let name = target.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if !running(&name) {
            let _ = std::process::Command::new(&target).current_dir(target.parent().unwrap_or(Path::new("."))).spawn();
        }
    }
    true
}
