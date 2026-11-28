pub mod ai;
pub mod commands;
pub mod db;
pub mod domain;
pub mod error;
pub mod export;
pub mod finance;
pub mod fx;
pub mod money;
pub mod paypal;
pub mod planner;
pub mod quotes;
pub mod relaunch;
pub mod schema;
pub mod secrets;
pub mod settings;
pub mod timer;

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
            let dir = app.path().app_data_dir()?;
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
            });
            spawn_reminders(app.handle().clone());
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
        ])
        .run(tauri::generate_context!())
        .expect("no se pudo iniciar MisterCommissions");
}
