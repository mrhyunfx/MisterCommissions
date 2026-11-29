//! Backend del equipo para el modo servidor (VPS/Docker). Expone la misma API de comandos que usa la app de
//! escritorio, protegida con un token por integrante. SQLite nunca se expone: solo esta API (detrás de HTTPS).
use crate::api;
use crate::error::*;
use crate::state::AppState;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::atomic::Ordering;
use std::sync::Arc;

#[derive(Clone)]
pub struct Srv {
    pub st: Arc<AppState>,
    /// (integrante, sha256 del token)
    pub tokens: Arc<Vec<(String, [u8; 32])>>,
}

fn digest(s: &str) -> [u8; 32] {
    Sha256::digest(s.as_bytes()).into()
}

/// MC_API_TOKENS="obed:token-largo,companero:otro-token" (mínimo 24 caracteres por token).
pub fn parse_tokens(s: &str) -> R<Vec<(String, [u8; 32])>> {
    let mut out = Vec::new();
    for part in s.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let (name, tok) = part.split_once(':').ok_or("Formato de MC_API_TOKENS: nombre:token,nombre2:token2")?;
        if tok.len() < 24 {
            return err(format!("El token de «{name}» es demasiado corto (mínimo 24 caracteres)."));
        }
        out.push((name.trim().to_string(), digest(tok.trim())));
    }
    if out.is_empty() {
        return err("Define MC_API_TOKENS con al menos un token.");
    }
    Ok(out)
}

fn who(srv: &Srv, h: &HeaderMap) -> Option<String> {
    let tok = h.get("authorization")?.to_str().ok()?.strip_prefix("Bearer ")?;
    let d = digest(tok.trim());
    // Se comparan hashes de longitud fija: sin atajos que filtren cuántos caracteres coinciden.
    srv.tokens.iter().find(|(_, t)| t.iter().zip(d.iter()).fold(0u8, |a, (x, y)| a | (x ^ y)) == 0).map(|(n, _)| n.clone())
}

async fn call(State(srv): State<Srv>, h: HeaderMap, Json(body): Json<Value>) -> (StatusCode, Json<Value>) {
    let Some(user) = who(&srv, &h) else { return (StatusCode::UNAUTHORIZED, Json(json!({"error": "Token inválido."}))) };
    let cmd = body["cmd"].as_str().unwrap_or("");
    if api::LOCAL_ONLY.contains(&cmd) {
        return (StatusCode::BAD_REQUEST, Json(json!({"error": "Este comando no está disponible en el servidor."})));
    }
    match api::call(&srv.st, cmd, &body["args"]).await {
        Ok(v) => (StatusCode::OK, Json(json!({"result": v}))),
        Err(e) => {
            eprintln!("{user} · {cmd}: {e}");
            (StatusCode::BAD_REQUEST, Json(json!({"error": e.0})))
        }
    }
}

async fn changes(State(srv): State<Srv>, h: HeaderMap) -> (StatusCode, Json<Value>) {
    if who(&srv, &h).is_none() {
        return (StatusCode::UNAUTHORIZED, Json(json!({"error": "Token inválido."})));
    }
    (StatusCode::OK, Json(json!({"changes": srv.st.changes.load(Ordering::SeqCst)})))
}

pub fn router(srv: Srv) -> Router {
    Router::new()
        .route("/health", get(|| async { "ok" }))
        .route("/api/changes", get(changes))
        .route("/api/call", post(call))
        .layer(axum::extract::DefaultBodyLimit::max(12 * 1024 * 1024))
        .with_state(srv)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn requires_token_and_dispatches() {
        assert!(parse_tokens("a:corto").is_err());
        let tokens = parse_tokens("obed:aaaaaaaaaaaaaaaaaaaaaaaaaaaa, socio:bbbbbbbbbbbbbbbbbbbbbbbbbbbb").unwrap();
        let st = Arc::new(AppState::new(Some(crate::db::open_memory().unwrap()), std::env::temp_dir(), None));
        let app = router(Srv { st, tokens: Arc::new(tokens) });
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let http = reqwest::Client::new();
        let url = format!("http://{addr}/api/call");
        let r = http.post(&url).json(&json!({"cmd": "settings_get", "args": {}})).send().await.unwrap();
        assert_eq!(r.status(), 401);
        let r = http.post(&url).bearer_auth("bbbbbbbbbbbbbbbbbbbbbbbbbbbb").json(&json!({"cmd": "entity_save", "args": {"entity": "clients", "data": {"name": "Kai"}}})).send().await.unwrap();
        assert_eq!(r.status(), 200);
        let v: Value = r.json().await.unwrap();
        assert_eq!(v["result"]["name"], "Kai");
        let r = http.post(&url).bearer_auth("bbbbbbbbbbbbbbbbbbbbbbbbbbbb").json(&json!({"cmd": "backup_restore", "args": {"path": "/etc/passwd"}})).send().await.unwrap();
        assert_eq!(r.status(), 400);
        let v: Value = http.get(format!("http://{addr}/api/changes")).bearer_auth("aaaaaaaaaaaaaaaaaaaaaaaaaaaa").send().await.unwrap().json().await.unwrap();
        assert!(v["changes"].as_u64().unwrap() >= 1);
    }
}
