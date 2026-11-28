//! Conector de Discord con un bot oficial (token de bot del Developer Portal), limitado a los canales elegidos.
//! Nada de self-bots ni tokens personales. Lee solo mensajes nuevos por la API REST cuando la app está abierta y los
//! deja en la bandeja de entrada como datos no confiables. Requiere el intent «Message Content» activado en el bot.
use crate::error::*;
use serde_json::{json, Value};
use std::time::Duration;

pub const API: &str = "https://discord.com/api/v10";

#[derive(Debug, Clone, PartialEq)]
pub struct Msg {
    pub id: u64,
    pub author: String,
    pub content: String,
    pub at: String,
}

pub fn client() -> R<reqwest::Client> {
    Ok(reqwest::Client::builder().timeout(Duration::from_secs(15)).user_agent("MisterCommissions (https://github.com/mrhyunfx/MisterCommissions, 1)").build()?)
}

/// Mensajes humanos posteriores a `after`, en orden cronológico.
pub fn parse(v: &Value) -> R<Vec<Msg>> {
    let arr = v.as_array().ok_or("Discord devolvió una respuesta inesperada.")?;
    let mut out: Vec<Msg> = arr
        .iter()
        .filter(|m| m["author"]["bot"] != true && m["type"].as_i64().is_none_or(|t| t == 0 || t == 19))
        .filter_map(|m| {
            let id: u64 = m["id"].as_str()?.parse().ok()?;
            let mut content = m["content"].as_str().unwrap_or("").to_string();
            for a in m["attachments"].as_array().into_iter().flatten() {
                if let Some(u) = a["url"].as_str() {
                    content += &format!("\n[adjunto: {u}]");
                }
            }
            if content.trim().is_empty() {
                return None;
            }
            let author = m["author"]["global_name"].as_str().or(m["author"]["username"].as_str()).unwrap_or("?").to_string();
            Some(Msg { id, author, content, at: m["timestamp"].as_str().unwrap_or("").chars().take(16).collect() })
        })
        .collect();
    out.sort_by_key(|m| m.id);
    Ok(out)
}

async fn get(http: &reqwest::Client, base: &str, token: &str, path: &str) -> R<Value> {
    let r = http.get(format!("{base}{path}")).header("Authorization", format!("Bot {token}")).send().await.map_err(|e| AppError(format!("Sin conexión con Discord ({e}).")))?;
    let status = r.status();
    let v: Value = r.json().await.unwrap_or(Value::Null);
    match status.as_u16() {
        200 => Ok(v),
        401 => err("Discord rechazó el token del bot (401)."),
        403 => err("El bot no tiene acceso a ese canal (403). Invítalo y dale permiso de leer el historial."),
        404 => err("Canal no encontrado (404)."),
        429 => err("Discord pidió esperar (límite de peticiones)."),
        s => err(format!("Discord respondió {s}: {}", v["message"].as_str().unwrap_or(""))),
    }
}

/// Lee los mensajes nuevos de un canal. Sin cursor previo solo fija el punto de partida (no importa historial antiguo).
/// Devuelve (mensajes nuevos, nuevo cursor).
pub async fn poll_channel(http: &reqwest::Client, base: &str, token: &str, channel: &str, cursor: Option<u64>) -> R<(Vec<Msg>, Option<u64>)> {
    match cursor {
        None => {
            let v = get(http, base, token, &format!("/channels/{channel}/messages?limit=1")).await?;
            let last = v.as_array().and_then(|a| a.first()).and_then(|m| m["id"].as_str()).and_then(|s| s.parse().ok());
            Ok((vec![], last.or(Some(0))))
        }
        Some(after) => {
            let v = get(http, base, token, &format!("/channels/{channel}/messages?limit=50&after={after}")).await?;
            let ids: Vec<u64> = v.as_array().into_iter().flatten().filter_map(|m| m["id"].as_str()?.parse().ok()).collect();
            let next = ids.iter().max().copied().unwrap_or(after).max(after);
            Ok((parse(&v)?, Some(next)))
        }
    }
}

/// Agrupa los mensajes de un canal en un solo elemento de bandeja.
pub fn to_inbox(channel: &str, msgs: &[Msg]) -> Option<Value> {
    if msgs.is_empty() {
        return None;
    }
    let mut authors: Vec<String> = msgs.iter().map(|m| m.author.clone()).collect();
    authors.dedup();
    let body = msgs.iter().map(|m| format!("[{}] {}: {}", m.at.replace('T', " "), m.author, m.content)).collect::<Vec<_>>().join("\n");
    Some(json!({
        "source": "discord", "sender": authors.join(", "), "content": format!("Discord · canal {channel}\n{body}"),
        "external_id": format!("discord:{channel}:{}", msgs.last().unwrap().id),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_human_messages_in_order() {
        let v = json!([
            {"id": "30", "type": 0, "content": "¿Puedes hacerme un lyric video?", "timestamp": "2026-11-28T10:02:00", "author": {"username": "luna", "global_name": "Luna"}},
            {"id": "31", "type": 0, "content": "beep", "timestamp": "2026-11-28T10:03:00", "author": {"username": "bot", "bot": true}},
            {"id": "29", "type": 0, "content": "", "attachments": [{"url": "https://cdn.discordapp.com/x.png"}], "timestamp": "2026-11-28T10:01:00", "author": {"username": "luna"}},
            {"id": "28", "type": 7, "content": "joined", "author": {"username": "x"}}
        ]);
        let m = parse(&v).unwrap();
        assert_eq!(m.iter().map(|x| x.id).collect::<Vec<_>>(), vec![29, 30]);
        assert!(m[0].content.contains("[adjunto: https://cdn.discordapp.com/x.png]"));
        let item = to_inbox("123", &m).unwrap();
        assert_eq!(item["external_id"], "discord:123:30");
        assert!(item["content"].as_str().unwrap().contains("Luna: ¿Puedes"));
        assert!(to_inbox("1", &[]).is_none());
    }
}
