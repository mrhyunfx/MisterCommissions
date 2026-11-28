//! Configuración clave/valor (JSON) con lista blanca y validación por clave.
use crate::error::*;
use crate::money::Ccy;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{Map, Value};

pub const DEFAULTS: &[(&str, &str)] = &[
    ("display_currency", "\"MXN\""),
    ("default_currency", "\"USD\""),
    ("theme", "\"dark\""),
    ("work_hours", "[4,4,4,4,4,0,0]"),
    ("max_week_hours", "25"),
    ("team", "[]"),
    ("owner_name", "\"\""),
    ("ai_model", "\"z-ai/glm-5.3-flash\""),
    ("ai_limit_usd", "\"2.00\""),
    ("notify", "true"),
    ("reminder_hours", "24"),
    ("update_auto_check", "true"),
    ("update_auto_download", "false"),
    ("commissions_view", "\"table\""),
    ("quote_footer", "\"\""),
    ("autonomy", "\"automatic\""),
    ("buffer_pct", "20"),
    ("agent_daily_summary", "true"),
    ("discord_enabled", "false"),
    ("discord_channels", "[]"),
];

/// Claves que solo escribe la app (no la interfaz).
const INTERNAL: &[&str] = &["notified", "discord_cursor", "brief_cache"];

fn validate(key: &str, v: &Value) -> R<()> {
    let ok = match key {
        "display_currency" | "default_currency" => v.as_str().is_some_and(|s| Ccy::parse(s).is_ok()),
        "theme" => v.as_str().is_some_and(|s| ["dark", "light", "system"].contains(&s)),
        "work_hours" => v.as_array().is_some_and(|a| a.len() == 7 && a.iter().all(|x| x.as_f64().is_some_and(|h| (0.0..=24.0).contains(&h)))),
        "max_week_hours" => v.as_f64().is_some_and(|h| (0.0..=168.0).contains(&h)),
        "reminder_hours" => v.as_f64().is_some_and(|h| (1.0..=336.0).contains(&h)),
        "team" => v.as_array().is_some_and(|a| a.len() <= 50 && a.iter().all(|x| x.as_str().is_some_and(|s| !s.trim().is_empty() && s.len() <= 80))),
        "owner_name" | "quote_footer" => v.as_str().is_some_and(|s| s.len() <= 2000),
        "ai_model" => v.as_str().is_some_and(|s| {
            s.len() <= 120 && s.contains('/') && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_./:".contains(c))
        }),
        "ai_limit_usd" => v.as_str().is_some_and(|s| crate::money::parse_dec(s).is_ok_and(|d| !d.is_sign_negative())),
        "notify" | "update_auto_check" | "update_auto_download" => v.is_boolean(),
        "last_update_check" => v.as_str().is_some_and(|s| s.len() <= 40),
        "autonomy" => v.as_str().is_some_and(|s| ["automatic", "assisted", "supervised"].contains(&s)),
        "buffer_pct" => v.as_f64().is_some_and(|h| (0.0..=200.0).contains(&h)),
        "agent_daily_summary" | "discord_enabled" => v.is_boolean(),
        "discord_channels" => v.as_array().is_some_and(|a| {
            a.len() <= 20 && a.iter().all(|x| x.as_str().is_some_and(|s| (15..=22).contains(&s.len()) && s.chars().all(|c| c.is_ascii_digit())))
        }),
        "commissions_view" => v.as_str().is_some_and(|s| ["table", "cards", "kanban"].contains(&s)),
        _ => return err(format!("Ajuste desconocido: {key}")),
    };
    if ok { Ok(()) } else { err(format!("Valor inválido para «{key}».")) }
}

pub fn all(conn: &Connection) -> R<Map<String, Value>> {
    let mut st = conn.prepare("SELECT key, value FROM settings")?;
    let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    let mut m = Map::new();
    for row in rows {
        let (k, v) = row?;
        if k != "notified" {
            m.insert(k, serde_json::from_str(&v).unwrap_or(Value::Null));
        }
    }
    Ok(m)
}

pub fn get(conn: &Connection, key: &str) -> Option<Value> {
    conn.query_row("SELECT value FROM settings WHERE key = ?", [key], |r| r.get::<_, String>(0))
        .optional()
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok())
}
pub fn get_str(conn: &Connection, key: &str) -> Option<String> {
    get(conn, key).and_then(|v| v.as_str().map(String::from))
}
pub fn display_ccy(conn: &Connection) -> Ccy {
    get_str(conn, "display_currency").and_then(|s| Ccy::parse(&s).ok()).unwrap_or(Ccy::MXN)
}

pub fn set(conn: &Connection, key: &str, v: &Value) -> R<()> {
    validate(key, v)?;
    set_internal(conn, key, v)
}

pub fn set_internal(conn: &Connection, key: &str, v: &Value) -> R<()> {
    if !INTERNAL.contains(&key) && validate(key, v).is_err() {
        validate(key, v)?;
    }
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, v.to_string()],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn validates_keys() {
        assert!(validate("work_hours", &json!([4, 4, 4, 4, 4, 0, 0])).is_ok());
        assert!(validate("work_hours", &json!([4, 4])).is_err());
        assert!(validate("display_currency", &json!("EUR")).is_err());
        assert!(validate("ai_model", &json!("z-ai/glm-5.3-flash")).is_ok());
        assert!(validate("ai_model", &json!("bad model")).is_err());
        assert!(validate("api_key", &json!("x")).is_err());
    }
}
