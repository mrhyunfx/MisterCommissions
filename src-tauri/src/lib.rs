pub mod agent;
pub mod agent_cmds;
pub mod ai;
pub mod brief;
pub mod commands;
pub mod db;
pub mod discord;
pub mod domain;
pub mod error;
pub mod export;
pub mod finance;
pub mod fx;
pub mod money;
pub mod paypal;
pub mod planner;
pub mod production;
pub mod quotes;
pub mod relaunch;
pub mod schema;
pub mod secrets;
pub mod settings;
pub mod stats;
pub mod timer;
pub mod tools;

use agent_cmds::*;
use commands::*;
use std::sync::Mutex;
use tauri::Manager;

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
                Some(d) => std::path::PathBuf::from(d),
                None => app.path().app_data_dir()?,
            };
            std::fs::create_dir_all(&dir)?;
            let dbp = dir.join("mistercommissions.db");
            let (conn, init_error) = match db::open(&dbp, &dir.join("backups")) {
                Ok(c) => {
                    if let Err(e) = db::auto_backup(&c, &dir.join("backups")) {
                        eprintln!("copia automática: {e}");
                    }
                    (Some(c), None)
                }
                Err(e) => (None, Some(e.0)),
            };
            app.manage(AppState {
                db: Mutex::new(conn),
                dir,
                init_error: Mutex::new(init_error),
                model: Mutex::new(None),
                agent_busy: Default::default(),
                inbox_busy: Default::default(),
            });
            spawn_reminders(app.handle().clone());
            spawn_discord(app.handle().clone());
            spawn_inbox(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_info,
            schema_get,
            entity_list,
            entity_get,
            entity_save,
            entity_delete,
            entity_restore,
            entity_purge,
            search,
            commission_duplicate,
            commission_apply_template,
            commission_finance,
            client_duplicates,
            dashboard,
            finance_stats,
            paypal_calc,
            fx_status,
            fx_refresh,
            fx_set,
            fx_convert,
            planner_overview,
            planner_accept,
            calendar,
            ics_export,
            timer_running,
            timer_start,
            timer_stop,
            time_overlaps,
            time_report,
            quote_view,
            quote_convert,
            settings_get,
            settings_set,
            backup_now,
            backup_list,
            backup_restore,
            export_csv,
            export_json,
            attachment_add,
            receipt_add,
            open_path,
            open_url,
            open_data_dir,
            ai_status,
            ai_set_key,
            ai_clear_key,
            ai_check,
            ai_extract,
            ai_import_commit,
            ai_assist,
            releases_history,
            prepare_update_relaunch,
            agent_chat,
            agent_status,
            agent_run,
            agent_approve,
            agent_reject,
            agent_undo,
            inbox_add,
            inbox_retry,
            read_text_file,
            production_overview,
            production_apply,
            project_estimate,
            brief_get,
            discord_set_token,
            discord_clear_token,
            discord_status,
            discord_poll,
        ])
        .run(tauri::generate_context!())
        .expect("no se pudo iniciar MisterCommissions");
}
