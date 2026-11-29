//! API REST oficial de Discord con un token de bot (Developer Portal). Nada de self-bots ni tokens personales.
//! Respeta los límites de peticiones (429 → espera `retry_after`) y convierte mensajes (texto, embeds, formularios
//! y adjuntos) a una forma compacta.
use crate::error::*;
use serde_json::{json, Value};
use std::time::Duration;

pub const API: &str = "https://discord.com/api/v10";

/// Permisos que pide la invitación: ver canales, enviar mensajes (aviso de IA y canal administrativo),
/// leer el historial y enviar en hilos. Nada de administrar, expulsar ni leer DMs.
pub const PERMISSIONS: u64 = (1 << 10) | (1 << 11) | (1 << 16) | (1 << 38);
/// Intents del Gateway: GUILDS, GUILD_MESSAGES y MESSAGE_CONTENT (privilegiado: hay que activarlo en el portal).
pub const INTENTS: u64 = (1 << 0) | (1 << 9) | (1 << 15);

pub fn client() -> R<reqwest::Client> {
    Ok(reqwest::Client::builder().timeout(Duration::from_secs(20)).user_agent("DiscordBot (https://github.com/mrhyunfx/MisterCommissions, 2)").build()?)
}

#[derive(Clone)]
pub struct Rest {
    pub http: reqwest::Client,
    pub base: String,
    pub token: String,
}

impl Rest {
    pub fn new(base: &str, token: &str) -> R<Self> {
        Ok(Rest { http: client()?, base: base.into(), token: token.into() })
    }

    /// Petición con reintentos ante 429 (límite de Discord) y errores 5xx temporales.
    pub async fn req(&self, method: reqwest::Method, path: &str, body: Option<&Value>) -> R<Value> {
        for attempt in 0..4 {
            let mut rq = self.http.request(method.clone(), format!("{}{path}", self.base)).header("Authorization", format!("Bot {}", self.token));
            if let Some(b) = body {
                rq = rq.json(b);
            }
            let r = rq.send().await.map_err(|e| AppError(format!("Sin conexión con Discord ({e}).")))?;
            let status = r.status().as_u16();
            let v: Value = r.json().await.unwrap_or(Value::Null);
            match status {
                200..=299 => return Ok(v),
                429 if attempt < 3 => {
                    let wait = v["retry_after"].as_f64().unwrap_or(1.0).clamp(0.05, 60.0);
                    tokio::time::sleep(Duration::from_secs_f64(wait)).await;
                }
                500..=599 if attempt < 2 => tokio::time::sleep(Duration::from_secs(2)).await,
                401 => return err("Discord rechazó el token del bot (401). Copia de nuevo el token desde el Developer Portal."),
                403 => return err(format!("El bot no tiene permiso para {path} (403). Revisa los permisos del rol del bot en esa categoría.")),
                404 => return err(format!("Discord no encontró {path} (404).")),
                s => return err(format!("Discord respondió {s}: {}", v["message"].as_str().unwrap_or(""))),
            }
        }
        err("Discord sigue limitando las peticiones; se reintentará más tarde.")
    }
    pub async fn get(&self, path: &str) -> R<Value> {
        self.req(reqwest::Method::GET, path, None).await
    }
    pub async fn post(&self, path: &str, body: &Value) -> R<Value> {
        self.req(reqwest::Method::POST, path, Some(body)).await
    }

    /// Mensajes posteriores a `after` (0 = desde el principio), en orden cronológico, paginando de 100 en 100.
    pub async fn messages_after(&self, channel: &str, after: u64, max_pages: usize) -> R<Vec<Value>> {
        let mut out: Vec<Value> = Vec::new();
        let mut cursor = after;
        for _ in 0..max_pages {
            let v = self.get(&format!("/channels/{channel}/messages?limit=100&after={cursor}")).await?;
            let mut page: Vec<Value> = v.as_array().cloned().unwrap_or_default();
            page.sort_by_key(|m| id_of(&m["id"]));
            let n = page.len();
            if let Some(last) = page.last() {
                cursor = id_of(&last["id"]);
            }
            out.extend(page);
            if n < 100 {
                break;
            }
        }
        Ok(out)
    }

    /// Envía embeds (presentación limpia) sin mencionar a nadie.
    pub async fn send_embeds(&self, channel: &str, embeds: &[Value]) -> R<Value> {
        self.post(&format!("/channels/{channel}/messages"), &json!({"embeds": embeds, "allowed_mentions": {"parse": []}})).await
    }

    /// Envía un mensaje sin mencionar a nadie (allowed_mentions vacío).
    pub async fn send(&self, channel: &str, content: &str) -> R<Value> {
        self.post(&format!("/channels/{channel}/messages"), &json!({"content": clip(content, 1990), "allowed_mentions": {"parse": []}})).await
    }
}

pub fn id_of(v: &Value) -> u64 {
    v.as_str().and_then(|s| s.parse().ok()).or_else(|| v.as_u64()).unwrap_or(0)
}

pub fn clip(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        return s.to_string();
    }
    s.chars().take(n.saturating_sub(1)).collect::<String>() + "…"
}

/// Mensaje de Discord reducido a lo útil.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Msg {
    pub id: u64,
    pub channel_id: String,
    pub author_id: String,
    pub author: String,
    /// Nombre de usuario (para vincular con el campo «Discord» del cliente).
    pub handle: String,
    pub bot: bool,
    pub roles: Vec<String>,
    /// URL del avatar (CDN de Discord), si tiene.
    pub avatar: Option<String>,
    pub content: String,
    pub attachments: Vec<String>,
    pub at: String,
    pub edited: Option<String>,
}

/// Texto de los embeds (título, descripción, campos de formularios de bots de tickets, pie).
pub fn embeds_text(m: &Value) -> String {
    let mut out = Vec::new();
    for e in m["embeds"].as_array().into_iter().flatten() {
        let mut parts = Vec::new();
        for k in ["title", "description"] {
            if let Some(s) = e[k].as_str().filter(|s| !s.trim().is_empty()) {
                parts.push(s.trim().to_string());
            }
        }
        for f in e["fields"].as_array().into_iter().flatten() {
            parts.push(format!("{}: {}", f["name"].as_str().unwrap_or("").trim(), f["value"].as_str().unwrap_or("").trim()));
        }
        if let Some(s) = e["footer"]["text"].as_str() {
            parts.push(s.to_string());
        }
        if let Some(u) = e["url"].as_str() {
            parts.push(u.to_string());
        }
        if !parts.is_empty() {
            out.push(format!("[embed] {}", parts.join(" | ")));
        }
    }
    out.join("\n")
}

/// Convierte un mensaje (REST o Gateway). Descarta avisos de sistema (unirse, fijar…).
pub fn parse_msg(m: &Value) -> Option<Msg> {
    let t = m["type"].as_i64().unwrap_or(0);
    if ![0, 19, 20, 21, 23].contains(&t) {
        return None;
    }
    let id = id_of(&m["id"]);
    if id == 0 {
        return None;
    }
    let mut content = m["content"].as_str().unwrap_or("").trim().to_string();
    let emb = embeds_text(m);
    if !emb.is_empty() {
        content = if content.is_empty() { emb } else { format!("{content}\n{emb}") };
    }
    let attachments: Vec<String> = m["attachments"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|a| format!("{} ({})", a["filename"].as_str().unwrap_or("archivo"), a["url"].as_str().unwrap_or("")))
        .collect();
    let a = &m["author"];
    Some(Msg {
        id,
        channel_id: m["channel_id"].as_str().unwrap_or("").into(),
        author_id: a["id"].as_str().unwrap_or("").into(),
        author: m["member"]["nick"].as_str().or(a["global_name"].as_str()).or(a["username"].as_str()).unwrap_or("?").into(),
        handle: a["username"].as_str().unwrap_or("").into(),
        bot: a["bot"] == true || m["webhook_id"].is_string(),
        avatar: a["avatar"].as_str().zip(a["id"].as_str()).map(|(h, id)| format!("https://cdn.discordapp.com/avatars/{id}/{h}.png?size=64")),
        roles: m["member"]["roles"].as_array().into_iter().flatten().filter_map(|r| r.as_str().map(String::from)).collect(),
        content,
        attachments,
        at: m["timestamp"].as_str().unwrap_or("").chars().take(19).collect(),
        edited: m["edited_timestamp"].as_str().map(|s| s.chars().take(19).collect()),
    })
}

/// Fecha de creación codificada en un identificador de Discord (snowflake), en UTC.
pub fn snowflake_time(id: u64) -> chrono::NaiveDateTime {
    let ms = (id >> 22) as i64 + 1_420_070_400_000;
    chrono::DateTime::from_timestamp_millis(ms).map(|d| d.naive_utc()).unwrap_or_default()
}

/// Enlace para abrir un canal o hilo en Discord.
pub fn link(guild: &str, channel: &str) -> String {
    format!("https://discord.com/channels/{guild}/{channel}")
}

pub const COLOR: u32 = 0x2f6bff;

/// Embed con los límites de Discord (título 256, descripción 4096, 25 campos de 1024, 6000 en total).
pub fn embed(title: &str, description: &str, fields: &[(String, String)], color: u32) -> Value {
    let mut total = title.len().min(256) + description.len().min(4000);
    let mut fs = Vec::new();
    for (n, v) in fields.iter().filter(|(_, v)| !v.trim().is_empty()).take(25) {
        let (n, v) = (clip(n, 250), clip(v, 1020));
        if total + n.len() + v.len() > 5800 {
            break;
        }
        total += n.len() + v.len();
        fs.push(json!({"name": n, "value": v, "inline": false}));
    }
    let mut e = json!({"title": clip(title, 250), "color": color, "fields": fs, "footer": {"text": "MisterCommissions"}});
    if !description.trim().is_empty() {
        e["description"] = json!(clip(description, 4000));
    }
    e
}

pub fn invite_url(app_id: &str) -> String {
    format!("https://discord.com/oauth2/authorize?client_id={app_id}&scope=bot%20applications.commands&permissions={PERMISSIONS}")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_messages_embeds_and_attachments() {
        let m = json!({"id": "30", "type": 0, "channel_id": "9", "content": "Hola", "timestamp": "2026-11-28T10:02:00.000+00:00",
            "author": {"id": "5", "username": "luna", "global_name": "Luna"}, "member": {"roles": ["77"]},
            "attachments": [{"filename": "ref.png", "url": "https://cdn.discordapp.com/ref.png"}],
            "embeds": [{"title": "Formulario", "fields": [{"name": "Servicio", "value": "Lyric video"}, {"name": "Presupuesto", "value": "80 USD"}]}]});
        let p = parse_msg(&m).unwrap();
        assert_eq!((p.id, p.author.as_str(), p.bot), (30, "Luna", false));
        assert!(p.content.contains("Servicio: Lyric video") && p.content.starts_with("Hola"));
        assert_eq!(p.attachments, vec!["ref.png (https://cdn.discordapp.com/ref.png)"]);
        assert_eq!(p.roles, vec!["77"]);
        assert_eq!(p.at, "2026-11-28T10:02:00");
        assert!(parse_msg(&json!({"id": "1", "type": 7, "author": {}})).is_none());
        assert!(parse_msg(&json!({"id": "2", "type": 0, "content": "x", "author": {"id": "1", "bot": true}})).unwrap().bot);
    }
    #[test]
    fn snowflakes_and_links() {
        // 175928847299117063 es el ejemplo de la documentación de Discord: 2016-04-30 11:18:25.796 UTC.
        assert_eq!(snowflake_time(175928847299117063).format("%Y-%m-%d %H:%M:%S").to_string(), "2016-04-30 11:18:25");
        assert_eq!(link("1", "2"), "https://discord.com/channels/1/2");
        assert!(invite_url("42").contains("permissions=274877975552"));
        assert_eq!(clip("abcdef", 4), "abc…");
    }
}
