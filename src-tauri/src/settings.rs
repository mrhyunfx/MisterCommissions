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
    ("ai_provider", "\"gemini\""),
    ("gemini_model", "\"auto\""),
    ("ai_free_only", "true"),
    ("ai_privacy_ack", "false"),
    ("ai_rpm", "5"),
    ("ai_rpd", "50"),
    ("ai_reserve_pct", "30"),
    ("discord_max_wait_min", "10"),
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
    ("discord_guild", "\"\""),
    ("discord_categories", "[]"),
    ("discord_team_roles", "[]"),
    ("discord_admin_channel", "\"\""),
    ("discord_rules", r#"{"include":[],"exclude":["transcript*","*-logs","ticket-logs"],"closed":["closed-*","cerrado-*","*-closed"],"bots":[]}"#),
    ("discord_status_map", r#"{"rules":[{"emoji":"✅","status":"finished"},{"emoji":"🟧","status":"in_progress"},{"emoji":"⬜","status":"paused"}],"default":"queued"}"#),
    ("discord_debounce_min", "1"),
    ("discord_max_runs_day", "40"),
    ("discord_ai_notice", "true"),
    ("discord_notice_text", "\"ℹ️ Para organizar tu pedido, los mensajes relevantes de este ticket pueden procesarse con inteligencia artificial (sin usarse para entrenar modelos). Un integrante del equipo te responderá personalmente.\""),
    ("discord_daily_hour", "9"),
    ("discord_unanswered_hours", "12"),
];

/// Claves que solo escribe la app (no la interfaz).
const INTERNAL: &[&str] = &["notified", "discord_cursor", "brief_cache", "discord_since", "team_skills_seeded", "env_applied", "defaults_v6", "defaults_v7"];

fn snowflake(v: &Value) -> bool {
    v.as_str().is_some_and(|s| (15..=22).contains(&s.len()) && s.chars().all(|c| c.is_ascii_digit()))
}
fn snowflakes(v: &Value, max: usize) -> bool {
    v.as_array().is_some_and(|a| a.len() <= max && a.iter().all(snowflake))
}
fn patterns(v: &Value) -> bool {
    v.as_array().is_some_and(|a| a.len() <= 30 && a.iter().all(|x| x.as_str().is_some_and(|s| !s.trim().is_empty() && s.len() <= 100)))
}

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
        "notify" | "update_auto_check" | "update_auto_download" | "ai_free_only" | "ai_privacy_ack" => v.is_boolean(),
        "ai_provider" => v.as_str().is_some_and(|s| ["gemini", "openrouter"].contains(&s)),
        "gemini_model" => v.as_str().is_some_and(|s| s == "auto" || (s.starts_with("gemini-") && s.len() <= 80 && s.chars().all(|c| c.is_ascii_alphanumeric() || "-.".contains(c)))),
        "ai_rpm" => v.as_f64().is_some_and(|h| (1.0..=60.0).contains(&h)),
        "ai_rpd" => v.as_f64().is_some_and(|h| (1.0..=10000.0).contains(&h)),
        "ai_reserve_pct" => v.as_f64().is_some_and(|h| (0.0..=90.0).contains(&h)),
        "discord_max_wait_min" => v.as_f64().is_some_and(|h| (1.0..=1440.0).contains(&h)),
        "last_update_check" => v.as_str().is_some_and(|s| s.len() <= 40),
        "autonomy" => v.as_str().is_some_and(|s| ["automatic", "assisted", "supervised"].contains(&s)),
        "buffer_pct" => v.as_f64().is_some_and(|h| (0.0..=200.0).contains(&h)),
        "agent_daily_summary" | "discord_enabled" | "discord_ai_notice" => v.is_boolean(),
        "discord_channels" | "discord_categories" | "discord_team_roles" => snowflakes(v, 50),
        "discord_guild" | "discord_admin_channel" => v.as_str() == Some("") || snowflake(v),
        "discord_rules" => v.as_object().is_some_and(|o| {
            o.keys().all(|k| ["include", "exclude", "closed", "bots"].contains(&k.as_str()))
                && ["include", "exclude", "closed"].iter().all(|k| o.get(*k).is_none_or(patterns))
                && o.get("bots").is_none_or(|b| snowflakes(b, 20))
        }),
        "discord_status_map" => v.as_object().is_some_and(|o| {
            let st = |s: &Value| s.as_str().is_some_and(|s| crate::schema::STATUS.iter().any(|x| x.0 == s));
            o.keys().all(|k| k == "rules" || k == "default")
                && o.get("default").is_none_or(|d| d.as_str() == Some("") || st(d))
                && o.get("rules").is_none_or(|r| {
                    r.as_array().is_some_and(|a| {
                        a.len() <= 12 && a.iter().all(|x| x["emoji"].as_str().is_some_and(|e| !e.trim().is_empty() && e.chars().count() <= 8) && st(&x["status"]))
                    })
                })
        }),
        "discord_debounce_min" => v.as_f64().is_some_and(|h| (0.0..=1440.0).contains(&h)),
        "discord_max_runs_day" => v.as_f64().is_some_and(|h| (0.0..=1000.0).contains(&h)),
        "discord_notice_text" => v.as_str().is_some_and(|s| s.len() <= 1500),
        "discord_daily_hour" => v.as_f64().is_some_and(|h| (0.0..=23.0).contains(&h) && h.fract() == 0.0),
        "discord_unanswered_hours" => v.as_f64().is_some_and(|h| (1.0..=720.0).contains(&h)),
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
        assert!(validate("discord_status_map", &json!({"rules": [{"emoji": "✅", "status": "finished"}], "default": "queued"})).is_ok());
        assert!(validate("discord_status_map", &json!({"rules": [{"emoji": "✅", "status": "hecho"}]})).is_err());
        assert!(validate("discord_status_map", &json!({"rules": [{"emoji": "", "status": "finished"}]})).is_err());
    }
}
