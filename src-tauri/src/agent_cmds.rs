//! Comandos del agente: instrucciones en lenguaje natural, bandeja de entrada, aprobaciones, deshacer,
//! resúmenes diario/semanal y conector de Discord. La IA solo se invoca cuando hay información nueva o una petición.
use crate::agent::{self, RunInput};
use crate::ai;
use crate::commands::{ai_settings, key, model_info, AppState};
use crate::error::*;
use crate::{brief, discord, production, schema, secrets, settings, stats};
use rusqlite::params;
use serde_json::{json, Map, Value};
use std::sync::atomic::Ordering;
use tauri::{AppHandle, Emitter, Manager, State};

type St<'a> = State<'a, AppState>;

async fn ready_client(st: &AppState) -> R<ai::Client> {
    let client = ai::Client::new(ai::BASE_URL, &key()?)?;
    let model = ai_settings(&*st.conn()?).0;
    let info = model_info(st, &client, &model, false).await?;
    if !info.tools {
        return err(format!("El modelo «{model}» no admite herramientas (tool calling) con el proveedor disponible; el agente está desactivado. Elige otro modelo en Configuración › IA."));
    }
    Ok(client)
}

fn notify_ui(app: &AppHandle, what: &str, id: i64) {
    let _ = app.emit("agent-changed", json!({"what": what, "id": id}));
}

#[tauri::command]
pub async fn agent_chat(app: AppHandle, st: St<'_>, text: String, image: Option<String>) -> R<Value> {
    if text.trim().is_empty() {
        return err("Escribe una instrucción.");
    }
    let client = ready_client(&st).await?;
    let r = agent::run(&st, &client, RunInput { text, image, source: "chat".into(), inbox_id: None }).await?;
    notify_ui(&app, "run", r["run"]["id"].as_i64().unwrap_or(0));
    Ok(r)
}

#[tauri::command]
pub fn agent_status(st: St) -> R<Value> {
    let c = st.conn()?;
    let pending: i64 = c.query_row("SELECT COUNT(*) FROM ai_actions WHERE status = 'proposed'", [], |r| r.get(0))?;
    let inbox: i64 = c.query_row("SELECT COUNT(*) FROM inbox WHERE deleted_at IS NULL AND status IN ('pending','needs_input','error')", [], |r| r.get(0))?;
    let has_key = secrets::get().map(|k| k.is_some()).unwrap_or(false);
    let info = st.model.lock().ok().and_then(|g| g.as_ref().map(|m| m.0.clone()));
    Ok(json!({"busy": st.agent_busy.load(Ordering::SeqCst), "mode": agent::mode(&c), "has_key": has_key, "pending_approvals": pending, "inbox_open": inbox, "model_info": info}))
}

#[tauri::command]
pub fn agent_run(st: St, id: i64) -> R<Value> {
    agent::run_view(&*st.conn()?, id)
}

#[tauri::command]
pub fn agent_approve(app: AppHandle, st: St, ids: Vec<i64>) -> R<Vec<Value>> {
    let c = st.conn()?;
    let r = agent::approve(&c, &ids)?;
    refresh_runs(&c, &ids)?;
    notify_ui(&app, "approve", 0);
    Ok(r)
}

#[tauri::command]
pub fn agent_reject(app: AppHandle, st: St, ids: Vec<i64>) -> R<()> {
    let c = st.conn()?;
    agent::reject(&c, &ids)?;
    refresh_runs(&c, &ids)?;
    notify_ui(&app, "reject", 0);
    Ok(())
}

#[tauri::command]
pub fn agent_undo(app: AppHandle, st: St, ids: Vec<i64>) -> R<Vec<String>> {
    let c = st.conn()?;
    let r = agent::undo(&c, &ids)?;
    notify_ui(&app, "undo", 0);
    Ok(r)
}

/// Una ejecución sin propuestas pendientes pasa a «done»; su elemento de bandeja, a «procesado».
fn refresh_runs(c: &rusqlite::Connection, action_ids: &[i64]) -> R<()> {
    for id in action_ids {
        let run: Option<i64> = c.query_row("SELECT run_id FROM ai_actions WHERE id = ?", [id], |r| r.get(0)).ok();
        if let Some(run) = run {
            let left: i64 = c.query_row("SELECT COUNT(*) FROM ai_actions WHERE run_id = ? AND status = 'proposed'", [run], |r| r.get(0))?;
            if left == 0 {
                c.execute("UPDATE ai_runs SET status = 'done' WHERE id = ? AND status = 'needs_approval'", [run])?;
                c.execute("UPDATE inbox SET status = 'processed', updated_at = ? WHERE run_id = ? AND status = 'needs_input'", params![schema::now(), run])?;
            }
        }
    }
    Ok(())
}

// ---------- Bandeja de entrada ----------

/// Añade un elemento (sin duplicar contenido idéntico) y lo procesa en segundo plano si la IA está disponible.
pub fn inbox_insert(c: &rusqlite::Connection, data: &Map<String, Value>) -> R<(i64, bool)> {
    let content = data.get("content").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let image = data.get("image").and_then(Value::as_str).filter(|s| !s.is_empty());
    if content.is_empty() && image.is_none() {
        return err("El elemento está vacío.");
    }
    if let Some(img) = image {
        let ok = ["data:image/png;base64,", "data:image/jpeg;base64,", "data:image/webp;base64,"].iter().any(|p| img.starts_with(p));
        if !ok || img.len() > 7_000_000 {
            return err("La imagen debe ser PNG, JPG o WebP de menos de 5 MB.");
        }
    }
    let h = ai::hash(&[content.as_str(), image.unwrap_or("")]);
    let dup: Option<i64> = c.query_row("SELECT id FROM inbox WHERE content_hash = ? AND deleted_at IS NULL", [&h], |r| r.get(0)).ok();
    if let Some(id) = dup {
        return Ok((id, true));
    }
    let mut m = data.clone();
    m.insert("content".into(), json!(if content.is_empty() { "(captura de pantalla)".to_string() } else { content }));
    m.insert("status".into(), json!("pending"));
    let id = schema::save(c, schema::entity("inbox")?, &m)?;
    c.execute("UPDATE inbox SET content_hash = ? WHERE id = ?", params![h, id])?;
    Ok((id, false))
}

#[tauri::command]
pub fn inbox_add(app: AppHandle, st: St, content: String, source: Option<String>, sender: Option<String>, image: Option<String>) -> R<Value> {
    let (id, dup) = {
        let c = st.conn()?;
        let mut m = Map::new();
        m.insert("content".into(), json!(content));
        m.insert("source".into(), json!(source.unwrap_or_else(|| "manual".into())));
        m.insert("sender".into(), json!(sender));
        m.insert("image".into(), json!(image));
        inbox_insert(&c, &m)?
    };
    if !dup {
        spawn_inbox(app.clone());
    }
    notify_ui(&app, "inbox", id);
    Ok(json!({"id": id, "duplicate": dup}))
}

#[tauri::command]
pub fn inbox_retry(app: AppHandle, st: St, id: i64) -> R<()> {
    st.conn()?.execute("UPDATE inbox SET status = 'pending', updated_at = ? WHERE id = ?", params![schema::now(), id])?;
    spawn_inbox(app);
    Ok(())
}

/// Procesa en orden los elementos pendientes, de uno en uno. No hace nada si no hay IA configurada.
pub fn spawn_inbox(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let st = app.state::<AppState>();
        if st.inbox_busy.swap(true, Ordering::SeqCst) {
            return;
        }
        loop {
            let next: Option<(i64, String, Option<String>, String)> = match st.conn() {
                Ok(c) => c
                    .query_row("SELECT id, content, image, source FROM inbox WHERE status = 'pending' AND deleted_at IS NULL ORDER BY id LIMIT 1", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                    .ok(),
                Err(_) => None,
            };
            let Some((id, content, image, source)) = next else { break };
            let client = match ready_client(&st).await {
                Ok(c) => c,
                Err(_) => break, // sin IA: los elementos quedan pendientes para procesarlos más tarde
            };
            // Espera si hay una instrucción del usuario en curso.
            while st.agent_busy.load(Ordering::SeqCst) {
                tokio::time::sleep(std::time::Duration::from_millis(700)).await;
            }
            if let Ok(c) = st.conn() {
                let _ = c.execute("UPDATE inbox SET status = 'processing', updated_at = ? WHERE id = ?", params![schema::now(), id]);
            }
            notify_ui(&app, "inbox", id);
            let r = agent::run(&st, &client, RunInput { text: content, image, source, inbox_id: Some(id) }).await;
            if let (Err(e), Ok(c)) = (&r, st.conn()) {
                let _ = c.execute("UPDATE inbox SET status = 'error', summary = ?, updated_at = ? WHERE id = ?", params![e.0, schema::now(), id]);
            }
            notify_ui(&app, "inbox", id);
        }
        st.inbox_busy.store(false, Ordering::SeqCst);
    });
}

/// Lee un archivo de texto elegido por el usuario en el diálogo (solo texto, máx. 2 MB).
#[tauri::command]
pub fn read_text_file(path: String) -> R<String> {
    let p = std::path::Path::new(&path);
    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if !["txt", "md", "eml", "csv", "json", "html"].contains(&ext.as_str()) {
        return err("Solo se admiten archivos de texto (.txt, .md, .eml, .csv, .json, .html).");
    }
    if std::fs::metadata(p)?.len() > 2 * 1024 * 1024 {
        return err("El archivo supera 2 MB.");
    }
    Ok(String::from_utf8_lossy(&std::fs::read(p)?).to_string())
}

// ---------- Planificación, estimaciones y resúmenes ----------

#[tauri::command]
pub fn production_overview(st: St) -> R<Value> {
    production::overview(&*st.conn()?, schema::today())
}

#[tauri::command]
pub fn production_apply(app: AppHandle, st: St) -> R<Value> {
    let c = st.conn()?;
    let tx = c.unchecked_transaction()?;
    let o = crate::tools::execute(&tx, "organize_schedule", &json!({}))?;
    tx.commit()?;
    notify_ui(&app, "plan", 0);
    Ok(o.result)
}

#[tauri::command]
pub fn project_estimate(st: St, category_id: Option<i64>, video_seconds: Option<i64>, complexity: Option<String>) -> R<Value> {
    let c = st.conn()?;
    Ok(json!({"estimate": stats::estimate(&c, category_id, video_seconds, complexity.as_deref())?, "history": stats::history(&c)?}))
}

const BRIEF_SYSTEM: &str = "Eres el asistente de producción de un equipo creativo de dos personas. Con los datos JSON (reales, calculados por la app) \
redacta un resumen en español, breve y accionable, en viñetas cortas con estos apartados si tienen contenido: Hoy (qué hacer y quién), Prioridad, Tiempo disponible, \
Atención (problemas y retrasos), Pedir a clientes. No inventes nada que no esté en los datos. Máximo 140 palabras.";
const WEEK_SYSTEM: &str = "Eres el asistente de producción de un equipo creativo. Con los datos JSON reales de la semana redacta en español un resumen breve en viñetas: \
proyectos completados, progreso general, horas trabajadas, ingresos, pagos pendientes, próximas entregas y si hay capacidad para aceptar comisiones nuevas. No inventes datos. Máximo 160 palabras.";

/// Datos del resumen (siempre) y redacción con IA (en caché; solo se regenera si los datos cambian).
#[tauri::command]
pub async fn brief_get(st: St<'_>, kind: String, force: Option<bool>) -> R<Value> {
    let force = force.unwrap_or(false);
    let (data, cache, enabled) = {
        let c = st.conn()?;
        let data = if kind == "weekly" { brief::weekly(&c, schema::today())? } else { brief::daily(&c, schema::today())? };
        let cache = settings::get(&c, "brief_cache").unwrap_or(json!({}));
        let enabled = settings::get(&c, "agent_daily_summary").and_then(|v| v.as_bool()).unwrap_or(true);
        (data, cache, enabled)
    };
    // Sin trabajo, entregas ni problemas no hay nada que redactar: no se gasta una llamada.
    let empty = |k: &str| data[k].as_array().is_none_or(|a| a.is_empty());
    let idle = kind != "weekly" && empty("upcoming") && empty("problems") && data["members"].as_array().is_none_or(|m| m.iter().all(|x| x["tasks_today"].as_array().is_none_or(|t| t.is_empty())));
    if idle {
        return Ok(json!({"data": data, "text": Value::Null, "cached": true}));
    }
    let h = ai::hash(&[&kind, &data.to_string()]);
    let prev = &cache[kind.as_str()];
    if prev["hash"] == h.as_str() || (!force && (!enabled || secrets::get().ok().flatten().is_none())) {
        return Ok(json!({"data": data, "text": if prev["hash"] == h.as_str() { prev["text"].clone() } else { Value::Null }, "cached": true, "at": prev["at"]}));
    }
    // Datos distintos pero resumen reciente del mismo día: se muestra el anterior sin gastar tokens (salvo que se pida).
    // Datos cambiados hace muy poco: se muestra la vista calculada (sin texto viejo) y se redacta en la siguiente visita.
    let recent = prev["at"].as_str().and_then(schema::parse_dt).is_some_and(|t| (chrono::Local::now().naive_local() - t).num_minutes() < 2);
    if recent && !force {
        return Ok(json!({"data": data, "text": Value::Null, "cached": true}));
    }
    let client = ai::Client::new(ai::BASE_URL, &key()?)?;
    let (model, limit) = ai_settings(&*st.conn()?);
    let info = model_info(&st, &client, &model, false).await?;
    let user = format!("<data>{data}</data>");
    let system = if kind == "weekly" { WEEK_SYSTEM } else { BRIEF_SYSTEM };
    let est = ai::estimate_cost(user.len() + system.len(), 500, &info);
    ai::check_budget(&*st.conn()?, limit, est)?;
    let out = client.chat(&ai::text_body(&model, system, &user, 500)).await;
    let c = st.conn()?;
    match out {
        Ok(o) => {
            ai::record(&c, &format!("brief_{kind}"), &model, &h, Some(&o), est, false, None, None)?;
            let mut cache = cache;
            cache[kind.as_str()] = json!({"hash": h, "text": o.content, "at": schema::now(), "date": schema::today().to_string()});
            settings::set_internal(&c, "brief_cache", &cache)?;
            Ok(json!({"data": data, "text": o.content, "cached": false, "at": schema::now()}))
        }
        Err(e) => {
            ai::record(&c, &format!("brief_{kind}"), &model, &h, None, est, false, Some(&e.0), None)?;
            Ok(json!({"data": data, "text": prev["text"], "error": e.0, "cached": true}))
        }
    }
}

// ---------- Discord ----------

#[tauri::command]
pub fn discord_set_token(token: String) -> R<()> {
    secrets::set_named(secrets::DISCORD, &token)
}

#[tauri::command]
pub fn discord_clear_token() -> R<()> {
    secrets::clear_named(secrets::DISCORD)
}

#[tauri::command]
pub fn discord_status(st: St) -> R<Value> {
    let c = st.conn()?;
    Ok(json!({
        "has_token": secrets::get_named(secrets::DISCORD).map(|t| t.is_some()).unwrap_or(false),
        "enabled": settings::get(&c, "discord_enabled").and_then(|v| v.as_bool()).unwrap_or(false),
        "channels": settings::get(&c, "discord_channels").unwrap_or(json!([])),
        "cursor": settings::get(&c, "discord_cursor").unwrap_or(json!({})),
    }))
}

/// Lee los canales configurados una vez y deja lo nuevo en la bandeja.
#[tauri::command]
pub async fn discord_poll(app: AppHandle) -> R<Value> {
    poll_discord(&app, discord::API).await
}

pub async fn poll_discord(app: &AppHandle, base: &str) -> R<Value> {
    let st = app.state::<AppState>();
    let token = secrets::get_named(secrets::DISCORD)?.ok_or("Configura el token del bot de Discord.")?;
    let (channels, mut cursor) = {
        let c = st.conn()?;
        let ch: Vec<String> = settings::get(&c, "discord_channels").and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
        (ch, settings::get(&c, "discord_cursor").unwrap_or(json!({})))
    };
    if channels.is_empty() {
        return err("Añade al menos un ID de canal de Discord.");
    }
    let http = discord::client()?;
    let (mut added, mut errors) = (0, Vec::new());
    for ch in &channels {
        let prev = cursor[ch.as_str()].as_str().and_then(|s| s.parse::<u64>().ok());
        match discord::poll_channel(&http, base, &token, ch, prev).await {
            Ok((msgs, next)) => {
                if let Some(item) = discord::to_inbox(ch, &msgs) {
                    let c = st.conn()?;
                    if !inbox_insert(&c, item.as_object().unwrap())?.1 {
                        added += 1;
                    }
                }
                if let Some(n) = next {
                    cursor[ch.as_str()] = json!(n.to_string());
                }
            }
            Err(e) => errors.push(format!("{ch}: {e}")),
        }
    }
    settings::set_internal(&*st.conn()?, "discord_cursor", &cursor)?;
    if added > 0 {
        spawn_inbox(app.clone());
        notify_ui(app, "inbox", 0);
    }
    Ok(json!({"added": added, "errors": errors}))
}

/// Sondeo ligero (sin IA) cada 3 minutos mientras la app está abierta y Discord está activado.
pub fn spawn_discord(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(180)).await;
            let on = app.state::<AppState>().conn().ok().and_then(|c| settings::get(&c, "discord_enabled")).and_then(|v| v.as_bool()).unwrap_or(false);
            if on {
                if let Err(e) = poll_discord(&app, discord::API).await {
                    eprintln!("discord: {e}");
                }
            }
        }
    });
}
