//! Aplicación de escritorio (Tauri). Toda la lógica está en los módulos comunes; aquí solo hay arranque,
//! comandos nativos (abrir archivos, notificaciones) y el modo «conectado a un servidor»: en ese modo cada comando
//! se ejecuta en el servidor del equipo (una sola base central) en vez de la base local.
use crate::error::*;
use crate::state::AppState;
use crate::{agent_cmds, api, bot, commands, db, schema, secrets, settings};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};

#[derive(Clone)]
pub struct Remote {
    pub url: String,
    pub token: String,
}

#[derive(Default)]
pub struct RemoteCfg(pub Mutex<Option<Remote>>);

type St<'a> = State<'a, Arc<AppState>>;

fn remote_file(dir: &std::path::Path) -> PathBuf {
    dir.join("remote.json")
}

fn load_remote(dir: &std::path::Path) -> Option<Remote> {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(remote_file(dir)).ok()?).ok()?;
    let url = v["url"].as_str()?.trim_end_matches('/').to_string();
    let token = secrets::get_named(secrets::SERVER_TOKEN).ok()??;
    Some(Remote { url, token })
}

fn http() -> R<reqwest::Client> {
    Ok(reqwest::Client::builder().timeout(Duration::from_secs(90)).user_agent("MisterCommissions-desktop").build()?)
}

pub async fn remote_call(r: &Remote, cmd: &str, args: &Value) -> R<Value> {
    let resp = http()?
        .post(format!("{}/api/call", r.url))
        .bearer_auth(&r.token)
        .json(&json!({"cmd": cmd, "args": args}))
        .send()
        .await
        .map_err(|e| AppError(format!("Sin conexión con el servidor del equipo ({e}).")))?;
    let status = resp.status().as_u16();
    let v: Value = resp.json().await.unwrap_or(Value::Null);
    match status {
        200 => Ok(v["result"].clone()),
        401 => err("El servidor rechazó el token de acceso. Revísalo en Configuración › Servidor."),
        _ => err(v["error"].as_str().unwrap_or("El servidor respondió con un error.").to_string()),
    }
}

/// Comando único: la interfaz llama a todo por nombre. Local → base local; servidor → API remota.
#[tauri::command]
async fn call(st: St<'_>, remote: State<'_, RemoteCfg>, cmd: String, args: Option<Value>) -> R<Value> {
    let args = args.unwrap_or(json!({}));
    let r = remote.0.lock().ok().and_then(|g| g.clone());
    let Some(r) = r else { return api::call(&st, &cmd, &args).await };
    let path = |a: &Value| a["path"].as_str().map(String::from).ok_or_else(|| AppError("Falta la ruta.".into()));
    match cmd.as_str() {
        "read_text_file" => api::call(&st, &cmd, &args).await,
        "export_csv" => {
            let s = remote_call(&r, "export_csv_text", &args).await?;
            std::fs::write(path(&args)?, s.as_str().unwrap_or(""))?;
            Ok(Value::Null)
        }
        "export_json" | "ics_export" => {
            let s = remote_call(&r, if cmd == "ics_export" { "ics_text" } else { "export_json_text" }, &args).await?;
            std::fs::write(path(&args)?, s.as_str().unwrap_or(""))?;
            Ok(Value::Null)
        }
        c if api::LOCAL_ONLY.contains(&c) => err("No disponible en modo servidor: las claves y los archivos se gestionan en el servidor del equipo."),
        _ => remote_call(&r, &cmd, &args).await,
    }
}

#[tauri::command]
fn app_info(app: AppHandle, st: St, remote: State<RemoteCfg>) -> R<Value> {
    let err = st.init_error.lock().ok().and_then(|e| e.clone());
    let size = std::fs::metadata(st.db_path()).map(|m| m.len()).unwrap_or(0);
    let ver = st.conn().ok().and_then(|c| db::version(&c).ok());
    let r = remote.0.lock().ok().and_then(|g| g.as_ref().map(|r| r.url.clone()));
    Ok(json!({
        "version": app.package_info().version.to_string(), "data_dir": st.dir.to_string_lossy(), "db_size": size, "db_version": ver,
        "init_error": err, "platform": std::env::consts::OS, "remote": r,
    }))
}

/// Conecta este escritorio al servidor del equipo (comprueba la URL y el token antes de guardar).
#[tauri::command]
async fn remote_set(app: AppHandle, st: St<'_>, remote: State<'_, RemoteCfg>, url: String, token: String) -> R<Value> {
    let url = url.trim().trim_end_matches('/').to_string();
    if !(url.starts_with("https://") || url.starts_with("http://localhost") || url.starts_with("http://127.0.0.1")) {
        return err("Usa una dirección https:// (o http://localhost para pruebas).");
    }
    let r = Remote { url: url.clone(), token: token.trim().to_string() };
    let info = remote_call(&r, "settings_get", &json!({})).await.map(|_| ())?;
    secrets::set_named(secrets::SERVER_TOKEN, &r.token)?;
    std::fs::write(remote_file(&st.dir), json!({"url": url}).to_string())?;
    *remote.0.lock().map_err(|_| AppError("bloqueo".into()))? = Some(r);
    let _ = app.emit("agent-changed", json!({"what": "remote"}));
    let _ = info;
    Ok(json!({"ok": true, "url": url}))
}

#[tauri::command]
fn remote_clear(app: AppHandle, st: St, remote: State<RemoteCfg>) -> R<()> {
    let _ = std::fs::remove_file(remote_file(&st.dir));
    let _ = secrets::clear_named(secrets::SERVER_TOKEN);
    *remote.0.lock().map_err(|_| AppError("bloqueo".into()))? = None;
    let _ = app.emit("agent-changed", json!({"what": "remote"}));
    Ok(())
}

/// Abre con la aplicación predeterminada solo archivos dentro de la carpeta de datos.
#[tauri::command]
fn open_path(app: AppHandle, st: St, path: String) -> R<()> {
    use tauri_plugin_opener::OpenerExt;
    let p = std::fs::canonicalize(&path).map_err(|_| AppError("El archivo ya no existe.".into()))?;
    let base = std::fs::canonicalize(&st.dir)?;
    if !p.starts_with(&base) {
        return err("Ruta no permitida.");
    }
    app.opener().open_path(p.to_string_lossy(), None::<&str>).map_err(|e| AppError(format!("No se pudo abrir: {e}")))
}

#[tauri::command]
fn open_url(app: AppHandle, url: String) -> R<()> {
    use tauri_plugin_opener::OpenerExt;
    let u = url.trim();
    if !(u.starts_with("https://") || u.starts_with("http://")) || u.len() > 4000 {
        return err("Solo se pueden abrir enlaces http(s).");
    }
    app.opener().open_url(u, None::<&str>).map_err(|e| AppError(format!("No se pudo abrir el enlace: {e}")))
}

#[tauri::command]
fn open_data_dir(app: AppHandle, st: St) -> R<()> {
    use tauri_plugin_opener::OpenerExt;
    app.opener().open_path(st.dir.to_string_lossy(), None::<&str>).map_err(|e| AppError(e.to_string()))
}

// ---------- Recordatorios (notificaciones del sistema, solo con la base local) ----------

fn spawn_reminders(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(15)).await;
        loop {
            let remote = app.state::<RemoteCfg>().0.lock().map(|g| g.is_some()).unwrap_or(false);
            if !remote {
                if let Err(e) = check_reminders(&app) {
                    eprintln!("recordatorios: {e}");
                }
            }
            tokio::time::sleep(Duration::from_secs(300)).await;
        }
    });
}

fn check_reminders(app: &AppHandle) -> R<()> {
    use tauri_plugin_notification::NotificationExt;
    let st = app.state::<Arc<AppState>>();
    let today = schema::today();
    let alerts = {
        let c = st.conn()?;
        if settings::get(&c, "notify").and_then(|v| v.as_bool()) == Some(false) {
            return Ok(());
        }
        let hours = settings::get(&c, "reminder_hours").and_then(|v| v.as_f64()).unwrap_or(24.0);
        let mut seen: HashSet<String> = settings::get(&c, "notified").and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
        seen.retain(|k| k.ends_with(&today.to_string()));
        let fresh: Vec<_> = commands::due_alerts(&c, today, hours)?.into_iter().filter(|a| !seen.contains(&a.0)).collect();
        for a in &fresh {
            seen.insert(a.0.clone());
        }
        settings::set_internal(&c, "notified", &json!(seen))?;
        fresh
    };
    for (_, title, body) in alerts.iter().take(5) {
        let _ = app.notification().builder().title(title).body(body).show();
    }
    if alerts.len() > 5 {
        let _ = app.notification().builder().title("MisterCommissions").body(format!("Y {} entregas más requieren atención.", alerts.len() - 5)).show();
    }
    let due: Vec<(i64, String)> = {
        let c = st.conn()?;
        let mut q = c.prepare("SELECT id, title FROM reminders WHERE deleted_at IS NULL AND done = 0 AND notified = 0 AND due_at <= ?")?;
        let v: Vec<(i64, String)> = q.query_map([schema::now()], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
        for (id, _) in &v {
            c.execute("UPDATE reminders SET notified = 1 WHERE id = ?", [id])?;
        }
        v
    };
    for (_, t) in due.iter().take(5) {
        let _ = app.notification().builder().title("Recordatorio").body(t).show();
    }
    Ok(())
}

/// En modo servidor la interfaz se refresca cuando el servidor cuenta cambios (del otro integrante o del bot).
fn spawn_remote_watch(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut last: Option<u64> = None;
        loop {
            tokio::time::sleep(Duration::from_secs(10)).await;
            let Some(r) = app.state::<RemoteCfg>().0.lock().ok().and_then(|g| g.clone()) else {
                last = None;
                continue;
            };
            let Ok(c) = http() else { continue };
            let n = match c.get(format!("{}/api/changes", r.url)).bearer_auth(&r.token).send().await {
                Ok(resp) => resp.json::<Value>().await.ok().and_then(|v| v["changes"].as_u64()),
                Err(_) => None,
            };
            if let Some(n) = n {
                if last.is_some_and(|l| l != n) {
                    let _ = app.emit("agent-changed", json!({"what": "remote"}));
                }
                last = Some(n);
            }
        }
    });
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            // Datos del usuario fuera del directorio de instalación: las actualizaciones nunca los tocan.
            // MC_DATA_DIR permite probar con datos aislados sin tocar los reales.
            let dir = match std::env::var_os("MC_DATA_DIR") {
                Some(d) => PathBuf::from(d),
                None => app.path().app_data_dir()?,
            };
            std::fs::create_dir_all(&dir)?;
            let (conn, init_error) = match db::open(&dir.join("mistercommissions.db"), &dir.join("backups")) {
                Ok(c) => {
                    if let Err(e) = db::auto_backup(&c, &dir.join("backups")) {
                        eprintln!("copia automática: {e}");
                    }
                    (Some(c), None)
                }
                Err(e) => (None, Some(e.0)),
            };
            let remote = load_remote(&dir);
            let mut st = AppState::new(conn, dir, init_error);
            let h = app.handle().clone();
            st.events = Box::new(move |what, id| {
                let _ = h.emit("agent-changed", json!({"what": what, "id": id}));
            });
            let st = Arc::new(st);
            let local = remote.is_none();
            app.manage(st.clone());
            app.manage(RemoteCfg(Mutex::new(remote)));
            spawn_reminders(app.handle().clone());
            spawn_remote_watch(app.handle().clone());
            if local {
                // Modo local: el bot y la cola del agente funcionan mientras la app esté abierta.
                tauri::async_runtime::spawn(async move {
                    bot::spawn(st.clone());
                    agent_cmds::spawn_inbox(st);
                });
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![call, app_info, remote_set, remote_clear, open_path, open_url, open_data_dir])
        .run(tauri::generate_context!())
        .expect("no se pudo iniciar MisterCommissions");
}
