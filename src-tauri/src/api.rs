//! Despachador único de comandos por nombre. Lo usan el escritorio (comando Tauri `call`) y el servidor
//! (POST /api/call), así ambos ejecutan exactamente la misma lógica sobre una sola base de datos.
use crate::agent_cmds as a;
use crate::commands as c;
use crate::error::*;
use crate::state::AppState;
use crate::{bot, export, planner};
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::sync::Arc;

/// Comandos que dependen de archivos o del almacén de credenciales de la máquina local: nunca se ejecutan en el
/// servidor (el escritorio los resuelve localmente o los rechaza en modo servidor).
pub const LOCAL_ONLY: &[&str] = &[
    "backup_restore", "attachment_add", "receipt_add", "read_text_file", "ics_export", "export_csv", "export_json", "ai_set_key", "ai_clear_key",
    "discord_set_token", "discord_clear_token",
];

fn camel(s: &str) -> String {
    let mut o = String::new();
    let mut up = false;
    for ch in s.chars() {
        if ch == '_' {
            up = true;
        } else if up {
            o.extend(ch.to_uppercase());
            up = false;
        } else {
            o.push(ch);
        }
    }
    o
}

/// Argumento por nombre: la interfaz envía camelCase (como Tauri); también se acepta snake_case.
fn arg<T: DeserializeOwned>(args: &Value, k: &str) -> R<T> {
    let v = args.get(camel(k)).or_else(|| args.get(k)).cloned().unwrap_or(Value::Null);
    serde_json::from_value(v).map_err(|e| AppError(format!("Parámetro «{k}» inválido: {e}")))
}

/// Consultas sin efectos: no cuentan como cambio para los escritorios conectados al servidor.
const READS: &[&str] = &[
    "schema_get", "entity_list", "entity_get", "search", "client_duplicates", "dashboard", "finance_stats", "commission_finance", "paypal_calc",
    "fx_status", "fx_convert", "planner_overview", "calendar", "ics_text", "timer_running", "time_overlaps", "time_report", "quote_view", "settings_get",
    "backup_list", "export_csv_text", "export_json_text", "ai_status", "releases_history", "agent_status", "agent_run", "read_text_file",
    "production_overview", "project_estimate", "image_get", "commission_chat", "discord_status", "discord_check", "discord_layout", "discord_tickets", "planner_accept", "ai_quota", "workspace", "attention", "summary",
];

pub async fn call(st: &Arc<AppState>, cmd: &str, args: &Value) -> R<Value> {
    let r = dispatch(st, cmd, args).await;
    if r.is_ok() && !READS.contains(&cmd) {
        st.changes.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
    r
}

async fn dispatch(st: &Arc<AppState>, cmd: &str, args: &Value) -> R<Value> {
    macro_rules! p {
        ($k:literal) => {
            arg(args, $k)?
        };
    }
    macro_rules! j {
        ($e:expr) => {
            Ok(serde_json::to_value($e?)?)
        };
    }
    let s: &AppState = st;
    match cmd {
        "schema_get" => Ok(c::schema_get()),
        "entity_list" => j!(c::entity_list(s, p!("entity"), p!("query"))),
        "entity_get" => j!(c::entity_get(s, p!("entity"), p!("id"))),
        "entity_save" => j!(c::entity_save(s, p!("entity"), p!("data"))),
        "entity_delete" => j!(c::entity_delete(s, p!("entity"), p!("id"))),
        "entity_restore" => j!(c::entity_restore(s, p!("entity"), p!("id"))),
        "entity_purge" => j!(c::entity_purge(s, p!("entity"), p!("id"))),
        "search" => j!(c::search(s, p!("q"))),
        "commission_duplicate" => j!(c::commission_duplicate(s, p!("id"))),
        "commission_confirm_tasks" => j!(c::commission_confirm_tasks(s, p!("id"))),
        "commission_apply_template" => j!(c::commission_apply_template(s, p!("id"))),
        "client_duplicates" => j!(c::client_duplicates(s, p!("id"), p!("name"), p!("discord"), p!("email"), p!("vgen"))),
        "dashboard" => j!(c::dashboard(s, p!("period"))),
        "finance_stats" => j!(c::finance_stats(s, p!("from"), p!("to"), p!("period"))),
        "commission_finance" => j!(c::commission_finance(s, p!("id"))),
        "paypal_calc" => j!(c::paypal_calc(s, p!("req"))),
        "fx_status" => j!(c::fx_status(s)),
        "fx_refresh" => j!(c::fx_refresh(s).await),
        "fx_set" => j!(c::fx_set(s, p!("rate"), p!("kind"), p!("date"))),
        "fx_convert" => j!(c::fx_convert(s, p!("amount"), p!("from"), p!("rate"))),
        "planner_overview" => j!(c::planner_overview(s)),
        "planner_accept" => j!(c::planner_accept(s, p!("hours"), p!("due"), p!("priority"))),
        "calendar" => j!(c::calendar(s, p!("from"), p!("to"))),
        "ics_export" => j!(c::ics_export(s, p!("path"))),
        "ics_text" => j!(planner::ics(&*s.conn()?)),
        "timer_running" => j!(c::timer_running(s)),
        "timer_start" => j!(c::timer_start(s, p!("commission_id"), p!("task_id"), p!("member"))),
        "timer_stop" => j!(c::timer_stop(s, p!("id"), p!("at"))),
        "time_overlaps" => j!(c::time_overlaps(s, p!("member"), p!("start"), p!("end"), p!("exclude"))),
        "time_report" => j!(c::time_report(s, p!("from"), p!("to"))),
        "quote_view" => j!(c::quote_view(s, p!("id"))),
        "quote_convert" => j!(c::quote_convert(s, p!("id"))),
        "settings_get" => j!(c::settings_get(s)),
        "settings_set" => {
            let key: String = p!("key");
            c::settings_set(s, key.clone(), p!("value"))?;
            if key.starts_with("discord_") {
                s.bot_restart.notify_one();
            }
            Ok(Value::Null)
        }
        "backup_now" => j!(c::backup_now(s)),
        "backup_list" => j!(c::backup_list(s)),
        "backup_restore" => j!(c::backup_restore(s, p!("path"))),
        "export_csv" => j!(c::export_csv(s, p!("entity"), p!("path"))),
        "export_csv_text" => j!(export::csv(&*s.conn()?, &arg::<String>(args, "entity")?)),
        "export_json" => j!(c::export_json(s, p!("path"))),
        "export_json_text" => j!(export::json_all(&*s.conn()?).and_then(|v| Ok(serde_json::to_string_pretty(&v)?))),
        "attachment_add" => j!(c::attachment_add(s, p!("commission_id"), p!("path"))),
        "receipt_add" => j!(c::receipt_add(s, p!("payment_id"), p!("path"))),
        "ai_status" => j!(c::ai_status(s)),
        "ai_set_key" => j!(c::ai_set_key(p!("key"), p!("provider"))),
        "ai_clear_key" => j!(c::ai_clear_key(p!("provider"))),
        "ai_check" => j!(c::ai_check(s).await),
        "ai_extract" => j!(c::ai_extract(s, p!("text"), p!("image")).await),
        "ai_import_commit" => j!(c::ai_import_commit(s, p!("payload"))),
        "ai_assist" => j!(c::ai_assist(s, p!("action"), p!("commission_id"), p!("text"), p!("lang")).await),
        "releases_history" => j!(c::releases_history().await),
        "agent_chat" => j!(a::agent_chat(s, p!("text"), p!("image")).await),
        "agent_status" => j!(a::agent_status(s)),
        "agent_run" => j!(a::agent_run(s, p!("id"))),
        "agent_approve" => j!(a::agent_approve(s, p!("ids"))),
        "agent_reject" => j!(a::agent_reject(s, p!("ids"))),
        "agent_undo" => j!(a::agent_undo(s, p!("ids"))),
        "inbox_add" => j!(a::inbox_add(st, p!("content"), p!("source"), p!("sender"), p!("image"))),
        "inbox_retry" => j!(a::inbox_retry(st, p!("id"))),
        "read_text_file" => j!(a::read_text_file(p!("path"))),
        "production_overview" => j!(a::production_overview(s)),
        "production_apply" => j!(a::production_apply(s)),
        "project_estimate" => j!(a::project_estimate(s, p!("category_id"), p!("video_seconds"), p!("complexity"))),
        "brief_get" => j!(a::brief_get(s, p!("kind"), p!("force")).await),
        "discord_set_token" => j!(bot::set_token(s, p!("token"))),
        "discord_clear_token" => j!(bot::clear_token(s)),
        "discord_status" => j!(bot::status(s)),
        "discord_check" => j!(bot::check(s).await),
        "discord_layout" => j!(bot::layout(s, p!("guild")).await),
        "discord_tickets" => j!(bot::tickets(s)),
        "discord_import" => j!(bot::request(s, bot::Job::Import)),
        "discord_sync" => j!(bot::sync_now(s, p!("ticket_id"))),
        "discord_ticket_action" => j!(crate::pipeline::action(st, p!("ticket_id"), &arg::<String>(args, "action")?)),
        "ai_quota" => j!(c::ai_quota(s)),
        "workspace" => j!(crate::brief::workspace(&*s.conn()?, crate::schema::today())),
        "attention" => j!(crate::brief::attention(&*s.conn()?)),
        "summary" => j!(crate::summary::summary(&*s.conn()?, crate::schema::today(), arg::<Option<String>>(args, "since")?.as_deref())),
        "image_get" => j!(crate::studio::image_get(&*s.conn()?, &arg::<String>(args, "kind")?, p!("id"))),
        "image_set" => j!(crate::studio::image_set(&*s.conn()?, &arg::<String>(args, "kind")?, p!("id"), p!("data"))),
        "commission_chat" => j!(crate::studio::commission_chat(&*s.conn()?, p!("id"))),
        "calendar_move" => j!(crate::studio::calendar_move(&*s.conn()?, &arg::<String>(args, "kind")?, p!("id"), &arg::<String>(args, "from")?, &arg::<String>(args, "to")?)),
        _ => err(format!("Comando desconocido: {cmd}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn args_accept_camel_and_snake() {
        assert_eq!(camel("commission_id"), "commissionId");
        let v = json!({"commissionId": 4, "task_id": 2});
        assert_eq!(arg::<i64>(&v, "commission_id").unwrap(), 4);
        assert_eq!(arg::<Option<i64>>(&v, "task_id").unwrap(), Some(2));
        assert_eq!(arg::<Option<String>>(&v, "member").unwrap(), None);
        assert!(arg::<String>(&v, "entity").is_err());
    }

    #[tokio::test]
    async fn dispatches_by_name() {
        let st = Arc::new(AppState::new(Some(crate::db::open_memory().unwrap()), std::env::temp_dir(), None));
        let r = call(&st, "entity_save", &json!({"entity": "clients", "data": {"name": "Kai"}})).await.unwrap();
        assert_eq!(r["name"], "Kai");
        let p = call(&st, "entity_list", &json!({"entity": "clients"})).await.unwrap();
        assert_eq!(p["total"], 1);
        assert!(call(&st, "nope", &json!({})).await.unwrap_err().0.contains("desconocido"));
        assert!(st.changes.load(std::sync::atomic::Ordering::SeqCst) >= 1);
    }
}
