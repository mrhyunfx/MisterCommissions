//! MisterCommissions en modo servidor: bot de Discord + agente + API para los escritorios del equipo.
//! Variables: MC_DATA_DIR (/data), MC_BIND (0.0.0.0:8787), MC_API_TOKENS, MC_SECRET_DISCORD_BOT_TOKEN,
//! MC_SECRET_OPENROUTER_API_KEY. Ver docs/DISCORD.md.
use mister_commissions_lib::{agent_cmds, bot, db, server, state::AppState};
use std::sync::Arc;

#[tokio::main]
async fn main() {
    let dir = std::path::PathBuf::from(std::env::var("MC_DATA_DIR").unwrap_or_else(|_| "/data".into()));
    std::fs::create_dir_all(&dir).expect("no se pudo crear MC_DATA_DIR");
    let tokens = server::parse_tokens(&std::env::var("MC_API_TOKENS").unwrap_or_default()).unwrap_or_else(|e| panic!("{e}"));
    let conn = db::open(&dir.join("mistercommissions.db"), &dir.join("backups")).unwrap_or_else(|e| panic!("{e}"));
    let st = Arc::new(AppState::new(Some(conn), dir.clone(), None));
    bot::spawn(st.clone());
    agent_cmds::spawn_inbox(st.clone());
    // Copia automática diaria (se conservan 30).
    let b = st.clone();
    tokio::spawn(async move {
        loop {
            if let Ok(c) = b.conn() {
                if let Err(e) = db::auto_backup(&c, &b.backups()) {
                    eprintln!("copia automática: {e}");
                }
            }
            tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
        }
    });
    let bind = std::env::var("MC_BIND").unwrap_or_else(|_| "0.0.0.0:8787".into());
    let l = tokio::net::TcpListener::bind(&bind).await.expect("no se pudo abrir el puerto");
    eprintln!("MisterCommissions servidor escuchando en {bind}");
    axum::serve(l, server::router(server::Srv { st, tokens: Arc::new(tokens) }))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
        .expect("servidor");
}
