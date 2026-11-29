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
    pub username: String,
}

/// Servidor remoto de este escritorio. `active` = None → modo local.
#[derive(Default)]
pub struct RemoteCfg {
    pub active: Mutex<Option<Remote>>,
    pub last_sync: Mutex<Option<String>>,
}

type St<'a> = State<'a, Arc<AppState>>;

fn remote_file(dir: &std::path::Path) -> PathBuf {
    dir.join("remote.json")
}

fn read_remote_file(dir: &std::path::Path) -> Value {
    std::fs::read_to_string(remote_file(dir)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(json!({}))
}

/// La sesión (JWT) va en el Administrador de credenciales; el archivo solo guarda URL, usuario y modo.
fn load_remote(dir: &std::path::Path) -> Option<Remote> {
    let v = read_remote_file(dir);
    if v["active"] != true {
        return None;
    }
    let url = v["url"].as_str()?.trim_end_matches('/').to_string();
    let token = secrets::get_named(secrets::SERVER_TOKEN).ok()??;
    Some(Remote { url, token, username: v["username"].as_str().unwrap_or("").into() })
}

fn http() -> R<reqwest::Client> {
    Ok(reqwest::Client::builder().timeout(Duration::from_secs(90)).user_agent("MisterCommissions-desktop").build()?)
}

fn clean_url(url: &str) -> R<String> {
    let u = url.trim().trim_end_matches('/').to_string();
    if !(u.starts_with("https://") || u.starts_with("http://localhost") || u.starts_with("http://127.0.0.1")) {
        return err("Usa una dirección https:// (o http://localhost para pruebas).");
    }
    Ok(u)
}

async fn answer(resp: reqwest::Response) -> R<Value> {
    let status = resp.status().as_u16();
    let v: Value = resp.json().await.unwrap_or(Value::Null);
    match status {
        200 => Ok(v),
        401 => err(v["error"].as_str().unwrap_or("Sesión caducada: inicia sesión de nuevo en Configuración › Discord y servidor.").to_string()),
        _ => err(v["error"].as_str().map(String::from).unwrap_or_else(|| format!("El servidor respondió {status}."))),
    }
}

pub async fn remote_call(r: &Remote, cmd: &str, args: &Value) -> R<Value> {
    let resp = http()?
        .post(format!("{}/api/call", r.url))
        .bearer_auth(&r.token)
        .json(&json!({"cmd": cmd, "args": args}))
        .send()
        .await
        .map_err(|e| AppError(format!("Sin conexión con el servidor del equipo ({e}).")))?;
    Ok(answer(resp).await?["result"].clone())
}

fn set_mode(app: &AppHandle, st: &Arc<AppState>, remote: &RemoteCfg, r: Option<Remote>) -> R<()> {
    let on = r.is_some();
    *remote.active.lock().map_err(|_| AppError("bloqueo".into()))? = r;
    st.remote_mode.store(on, std::sync::atomic::Ordering::SeqCst);
    st.bot_restart.notify_one();
    if !on {
        // De vuelta a local: la cola local retoma lo pendiente.
        let s2 = st.clone();
        tauri::async_runtime::spawn(async move { agent_cmds::spawn_inbox(s2) });
    }
    let _ = app.emit("agent-changed", json!({"what": "remote"}));
    Ok(())
}

fn active(remote: &RemoteCfg) -> R<Remote> {
    remote.active.lock().ok().and_then(|g| g.clone()).ok_or_else(|| AppError("Activa el modo remoto e inicia sesión primero.".into()))
}

/// Estado del servidor (o de una URL a probar) y de la sesión de este escritorio.
#[tauri::command]
async fn remote_info(st: St<'_>, remote: State<'_, RemoteCfg>, url: Option<String>) -> R<Value> {
    let file = read_remote_file(&st.dir);
    let cur = remote.active.lock().ok().and_then(|g| g.clone());
    let target = match url.filter(|u| !u.trim().is_empty()) {
        Some(u) => Some(clean_url(&u)?),
        None => cur.as_ref().map(|r| r.url.clone()).or_else(|| file["url"].as_str().map(String::from)),
    };
    let health = match &target {
        Some(u) => match http()?.get(format!("{u}/health")).timeout(Duration::from_secs(20)).send().await {
            Ok(resp) => resp.json::<Value>().await.unwrap_or(json!({"ok": false, "error": "Respuesta no válida: ¿es un servidor de MisterCommissions?"})),
            Err(e) => json!({"ok": false, "error": format!("Sin conexión: {e}")}),
        },
        None => Value::Null,
    };
    let has_session = secrets::get_named(secrets::SERVER_TOKEN).ok().flatten().is_some();
    Ok(json!({
        "mode": if cur.is_some() { "remote" } else { "local" }, "url": target, "has_session": has_session,
        "username": cur.as_ref().map(|r| r.username.clone()).or_else(|| file["username"].as_str().map(String::from)),
        "last_sync": remote.last_sync.lock().ok().and_then(|g| g.clone()), "health": health,
    }))
}

/// Inicia sesión (o crea la primera cuenta si el servidor está vacío) y activa el modo remoto.
#[tauri::command]
async fn remote_login(app: AppHandle, st: St<'_>, remote: State<'_, RemoteCfg>, url: String, username: String, password: String, create: Option<bool>) -> R<Value> {
    let url = clean_url(&url)?;
    let path = if create == Some(true) { "setup" } else { "login" };
    let resp = http()?
        .post(format!("{url}/api/{path}"))
        .json(&json!({"username": username, "password": password}))
        .send()
        .await
        .map_err(|e| AppError(format!("Sin conexión con el servidor ({e}).")))?;
    let v = answer(resp).await?;
    let token = v["token"].as_str().ok_or("El servidor no devolvió una sesión.")?.to_string();
    let user = v["username"].as_str().unwrap_or("").to_string();
    secrets::set_named(secrets::SERVER_TOKEN, &token)?;
    std::fs::write(remote_file(&st.dir), json!({"url": url, "username": user, "active": true}).to_string())?;
    set_mode(&app, &st, &remote, Some(Remote { url: url.clone(), token, username: user.clone() }))?;
    Ok(json!({"ok": true, "url": url, "username": user}))
}

/// Modo local. `logout` borra además la sesión guardada.
#[tauri::command]
fn remote_local(app: AppHandle, st: St, remote: State<RemoteCfg>, logout: Option<bool>) -> R<()> {
    let mut f = read_remote_file(&st.dir);
    f["active"] = json!(false);
    std::fs::write(remote_file(&st.dir), f.to_string())?;
    if logout == Some(true) {
        let _ = secrets::clear_named(secrets::SERVER_TOKEN);
    }
    set_mode(&app, &st, &remote, None)
}

/// Vuelve al modo remoto con la sesión guardada.
#[tauri::command]
fn remote_resume(app: AppHandle, st: St, remote: State<RemoteCfg>) -> R<()> {
    let mut f = read_remote_file(&st.dir);
    let url = f["url"].as_str().ok_or("Primero inicia sesión en un servidor.")?.to_string();
    let token = secrets::get_named(secrets::SERVER_TOKEN)?.ok_or("Inicia sesión de nuevo.")?;
    f["active"] = json!(true);
    std::fs::write(remote_file(&st.dir), f.to_string())?;
    set_mode(&app, &st, &remote, Some(Remote { url, token, username: f["username"].as_str().unwrap_or("").into() }))
}

#[tauri::command]
async fn remote_create_user(remote: State<'_, RemoteCfg>, username: String, password: String) -> R<Value> {
    let r = active(&remote)?;
    let resp = http()?.post(format!("{}/api/users", r.url)).bearer_auth(&r.token).json(&json!({"username": username, "password": password})).send().await.map_err(|e| AppError(e.to_string()))?;
    answer(resp).await
}

/// Sube la base local de este escritorio al servidor (migración de SQLite a la base central).
#[tauri::command]
async fn remote_upload_local(app: AppHandle, st: St<'_>, remote: State<'_, RemoteCfg>) -> R<Value> {
    let r = active(&remote)?;
    let bytes = {
        let c = st.conn()?;
        let p = db::snapshot(&c, &st.backups(), "subida-al-servidor")?;
        std::fs::read(p)?
    };
    let resp = http()?
        .post(format!("{}/api/import-sqlite", r.url))
        .bearer_auth(&r.token)
        .header("Content-Type", "application/octet-stream")
        .body(bytes)
        .timeout(Duration::from_secs(300))
        .send()
        .await
        .map_err(|e| AppError(format!("Sin conexión con el servidor ({e}).")))?;
    let v = answer(resp).await?;
    let _ = app.emit("agent-changed", json!({"what": "remote"}));
    Ok(v)
}

/// Sincronización manual: refresca este escritorio y pide al servidor leer Discord y procesar los lotes ya.
#[tauri::command]
async fn remote_sync(app: AppHandle, remote: State<'_, RemoteCfg>) -> R<Value> {
    let r = active(&remote)?;
    let resp = http()?.get(format!("{}/api/changes", r.url)).bearer_auth(&r.token).send().await.map_err(|e| AppError(e.to_string()))?;
    let v = answer(resp).await?;
    let discord = remote_call(&r, "discord_sync", &json!({})).await;
    if let Ok(mut g) = remote.last_sync.lock() {
        *g = Some(schema::now());
    }
    let _ = app.emit("agent-changed", json!({"what": "remote"}));
    Ok(json!({"changes": v, "discord": discord.map_err(|e| e.0)}))
}

/// Comando único: la interfaz llama a todo por nombre. Local → base local; servidor → API remota.
#[tauri::command]
async fn call(st: St<'_>, remote: State<'_, RemoteCfg>, cmd: String, args: Option<Value>) -> R<Value> {
    let args = args.unwrap_or(json!({}));
    let r = remote.active.lock().ok().and_then(|g| g.clone());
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
    let r = remote.active.lock().ok().and_then(|g| g.as_ref().map(|r| r.url.clone()));
    Ok(json!({
        "version": app.package_info().version.to_string(), "data_dir": st.dir.to_string_lossy(), "db_size": size, "db_version": ver,
        "init_error": err, "platform": std::env::consts::OS, "remote": r,
    }))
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
            let remote = app.state::<RemoteCfg>().active.lock().map(|g| g.is_some()).unwrap_or(false);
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
            let Some(r) = app.state::<RemoteCfg>().active.lock().ok().and_then(|g| g.clone()) else {
                last = None;
                continue;
            };
            let Ok(c) = http() else { continue };
            let n = match c.get(format!("{}/api/changes", r.url)).bearer_auth(&r.token).send().await {
                Ok(resp) => resp.json::<Value>().await.ok().and_then(|v| v["changes"].as_u64()),
                Err(_) => None,
            };
            if let Some(n) = n {
                if let Ok(mut g) = app.state::<RemoteCfg>().last_sync.lock() {
                    *g = Some(schema::now());
                }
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
            st.remote_mode.store(remote.is_some(), std::sync::atomic::Ordering::SeqCst);
            let st = Arc::new(st);
            app.manage(st.clone());
            app.manage(RemoteCfg { active: Mutex::new(remote), last_sync: Default::default() });
            spawn_reminders(app.handle().clone());
            spawn_remote_watch(app.handle().clone());
            // Modo local: el bot y la cola funcionan mientras la app esté abierta; en modo remoto quedan en pausa.
            tauri::async_runtime::spawn(async move {
                bot::spawn(st.clone());
                agent_cmds::spawn_inbox_ticker(st.clone());
                agent_cmds::spawn_inbox(st);
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![call, app_info, remote_info, remote_login, remote_local, remote_resume, remote_create_user, remote_upload_local, remote_sync, open_path, open_url, open_data_dir])
        .run(tauri::generate_context!())
        .expect("no se pudo iniciar MisterCommissions");
}
