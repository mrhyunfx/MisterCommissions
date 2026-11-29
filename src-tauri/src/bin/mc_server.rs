//! MisterCommissions en modo servidor (un solo servicio): API para los escritorios + bot de Discord + agente GLM.
//! Variables: PORT, DATABASE_URL, JWT_SECRET, DISCORD_BOT_TOKEN, DISCORD_GUILD_ID, DISCORD_TICKET_CATEGORY_IDS,
//! OPENROUTER_API_KEY (opcional MC_DATA_DIR). Ver DEPLOY_NORTHFLANK.md.
use mister_commissions_lib::{agent_cmds, bot, db, server, state::AppState, store::Store};
use std::sync::Arc;
use std::time::Duration;

fn fail(msg: impl std::fmt::Display) -> ! {
    eprintln!("ERROR: {msg}");
    std::process::exit(1)
}

async fn shutdown() {
    #[cfg(unix)]
    {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).unwrap_or_else(|e| fail(e));
        tokio::select! { _ = term.recv() => {}, _ = tokio::signal::ctrl_c() => {} }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
}

#[tokio::main]
async fn main() {
    let jwt = std::env::var("JWT_SECRET").unwrap_or_default();
    if jwt.len() < 32 {
        fail("JWT_SECRET debe tener al menos 32 caracteres (genera uno con: openssl rand -hex 32).");
    }
    let store = match std::env::var("DATABASE_URL").ok().filter(|u| !u.trim().is_empty()) {
        Some(url) => Store::postgres(url.trim()).unwrap_or_else(|e| fail(e)),
        None => {
            eprintln!("AVISO: sin DATABASE_URL los datos solo viven en memoria y se pierden al reiniciar.");
            Store::memory()
        }
    };
    // PostgreSQL puede tardar en estar listo tras un despliegue: reintenta durante ~2 minutos.
    let mut tries = 0;
    while let Err(e) = store.init().await {
        tries += 1;
        if tries > 24 {
            fail(e);
        }
        eprintln!("esperando a PostgreSQL ({e})");
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
    let dir = std::path::PathBuf::from(std::env::var("MC_DATA_DIR").unwrap_or_else(|_| "/data".into()));
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| fail(format!("MC_DATA_DIR: {e}")));
    let dbp = dir.join("mistercommissions.db");
    // PostgreSQL es la fuente de verdad: se restaura su última instantánea sobre la copia de trabajo.
    match store.latest().await {
        Ok(Some(bytes)) => {
            for ext in ["db-wal", "db-shm"] {
                let _ = std::fs::remove_file(dbp.with_extension(ext));
            }
            std::fs::write(&dbp, bytes).unwrap_or_else(|e| fail(e));
            eprintln!("datos restaurados desde {}", store.kind());
        }
        Ok(None) => eprintln!("almacén vacío: se crea una base nueva"),
        Err(e) => fail(e),
    }
    let conn = db::open(&dbp, &dir.join("backups")).unwrap_or_else(|e| fail(e));
    server::apply_env(&conn).unwrap_or_else(|e| fail(e));
    let st = Arc::new(AppState::new(Some(conn), dir, None));
    let srv = server::Srv::new(st.clone(), Arc::new(store), jwt);
    if let Err(e) = srv.persist().await {
        fail(e);
    }
    bot::spawn(st.clone());
    agent_cmds::spawn_inbox(st.clone());
    agent_cmds::spawn_inbox_ticker(st.clone());
    let p = srv.clone();
    tokio::spawn(async move {
        // Instancia pequeña (0.1 vCPU): solo se serializa la base si hubo cambios, y como mínimo cada 5 minutos
        // (cubre escrituras internas que no avisan, como los avisos del canal administrativo).
        let mut last = u64::MAX;
        let mut idle = 0u32;
        loop {
            tokio::time::sleep(Duration::from_secs(15)).await;
            let now = p.st.changes.load(std::sync::atomic::Ordering::SeqCst);
            idle += 1;
            if now == last && idle < 20 {
                continue;
            }
            let t = std::time::Instant::now();
            match p.persist().await {
                Ok(wrote) => {
                    last = now;
                    idle = 0;
                    if wrote && t.elapsed() > Duration::from_secs(2) {
                        eprintln!("guardado lento en {}: {:?}", p.store.kind(), t.elapsed());
                    }
                }
                Err(e) => eprintln!("guardar en {}: {e}", p.store.kind()),
            }
        }
    });
    let bind = std::env::var("MC_BIND").unwrap_or_else(|_| format!("0.0.0.0:{}", std::env::var("PORT").unwrap_or_else(|_| "8080".into())));
    let l = tokio::net::TcpListener::bind(&bind).await.unwrap_or_else(|e| fail(format!("{bind}: {e}")));
    eprintln!("MisterCommissions servidor escuchando en {bind}");
    axum::serve(l, server::router(srv.clone())).with_graceful_shutdown(shutdown()).await.unwrap_or_else(|e| fail(e));
    // Al apagar (redeploy): último guardado para no perder nada.
    match srv.persist().await {
        Ok(_) => eprintln!("datos guardados; apagando"),
        Err(e) => eprintln!("no se pudo guardar al apagar: {e}"),
    }
}
