//! Lógica determinista de los tickets de Discord (sin red ni IA): qué canal es un ticket, quién habla (cliente,
//! equipo o bot), qué mensajes merecen la IA, limpieza de datos personales, lotes con debounce y la vista.
//! GLM solo recibe los mensajes nuevos de cada ticket más un resumen acumulado.
use crate::discord::{self, Msg};
use crate::error::*;
use crate::{schema, settings};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::collections::HashMap;

#[derive(Debug, Clone, Default)]
pub struct Cfg {
    pub enabled: bool,
    pub guild: String,
    pub categories: Vec<String>,
    pub channels: Vec<String>,
    pub team_roles: Vec<String>,
    pub team_ids: Vec<String>,
    pub admin_channel: String,
    pub include: Vec<String>,
    pub exclude: Vec<String>,
    pub closed: Vec<String>,
    pub ticket_bots: Vec<String>,
    pub debounce_min: i64,
    /// Espera máxima: una conversación muy activa no pospone su procesamiento indefinidamente.
    pub max_wait_min: i64,
    pub max_runs_day: i64,
    pub notice: bool,
    pub notice_text: String,
    pub daily_hour: u32,
    pub unanswered_hours: f64,
    /// Emoji del nombre del canal → estado de la comisión (en orden); `status_default` si no hay ninguno.
    pub status_rules: Vec<(String, String)>,
    pub status_default: String,
    /// Momento en que se activó la integración: los canales creados después son tickets nuevos (se lee su historial).
    pub since: String,
}

fn list(v: Option<Value>) -> Vec<String> {
    v.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
}

impl Cfg {
    pub fn load(c: &Connection) -> Cfg {
        let g = |k: &str| settings::get(c, k);
        let rules = g("discord_rules").unwrap_or(json!({}));
        let smap = g("discord_status_map").unwrap_or(json!({}));
        let mut team_ids = Vec::new();
        if let Ok(mut st) = c.prepare("SELECT discord_id FROM members WHERE deleted_at IS NULL AND discord_id IS NOT NULL AND discord_id != ''") {
            team_ids = st.query_map([], |r| r.get::<_, String>(0)).map(|r| r.filter_map(|x| x.ok()).collect()).unwrap_or_default();
        }
        Cfg {
            enabled: g("discord_enabled").and_then(|v| v.as_bool()).unwrap_or(false),
            guild: settings::get_str(c, "discord_guild").unwrap_or_default(),
            categories: list(g("discord_categories")),
            channels: list(g("discord_channels")),
            team_roles: list(g("discord_team_roles")),
            team_ids,
            admin_channel: settings::get_str(c, "discord_admin_channel").unwrap_or_default(),
            include: list(rules.get("include").cloned()),
            exclude: list(rules.get("exclude").cloned()),
            closed: list(rules.get("closed").cloned()),
            ticket_bots: list(rules.get("bots").cloned()),
            debounce_min: g("discord_debounce_min").and_then(|v| v.as_f64()).unwrap_or(1.0) as i64,
            max_wait_min: g("discord_max_wait_min").and_then(|v| v.as_f64()).unwrap_or(10.0) as i64,
            max_runs_day: g("discord_max_runs_day").and_then(|v| v.as_f64()).unwrap_or(40.0) as i64,
            notice: g("discord_ai_notice").and_then(|v| v.as_bool()).unwrap_or(true),
            notice_text: settings::get_str(c, "discord_notice_text").unwrap_or_default(),
            daily_hour: g("discord_daily_hour").and_then(|v| v.as_f64()).unwrap_or(9.0) as u32,
            unanswered_hours: g("discord_unanswered_hours").and_then(|v| v.as_f64()).unwrap_or(12.0),
            since: settings::get_str(c, "discord_since").unwrap_or_default(),
            status_rules: smap["rules"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|r| Some((r["emoji"].as_str()?.trim().to_string(), r["status"].as_str()?.to_string())))
                .filter(|(e, _)| !e.is_empty())
                .collect(),
            status_default: smap["default"].as_str().unwrap_or("").to_string(),
        }
    }
}

/// Canal o hilo tal como lo describe Discord.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Chan {
    pub id: String,
    pub name: String,
    pub kind: i64,
    pub parent: Option<String>,
    pub last_message: u64,
    pub archived: bool,
}

impl Chan {
    pub fn from(v: &Value) -> Option<Chan> {
        Some(Chan {
            id: v["id"].as_str()?.to_string(),
            name: v["name"].as_str().unwrap_or("").to_string(),
            kind: v["type"].as_i64().unwrap_or(0),
            parent: v["parent_id"].as_str().map(String::from),
            last_message: discord::id_of(&v["last_message_id"]),
            archived: v["thread_metadata"]["archived"] == true || v["thread_metadata"]["locked"] == true,
        })
    }
    pub fn is_thread(&self) -> bool {
        [10, 11, 12].contains(&self.kind)
    }
}

/// Estado indicado por el nombre del canal: el primer emoji configurado que aparezca; si no hay, el de por defecto.
pub fn emoji_status(cfg: &Cfg, name: &str) -> Option<String> {
    cfg.status_rules
        .iter()
        .find(|(e, _)| name.contains(e.as_str()))
        .map(|r| r.1.clone())
        .or_else(|| (!cfg.status_default.is_empty()).then(|| cfg.status_default.clone()))
}

/// Nombre sin los emojis de estado ni separadores iniciales («✅┃ticket-12» → «ticket-12»), para las reglas de nombre.
pub fn clean_name(cfg: &Cfg, name: &str) -> String {
    let mut n = name.to_string();
    for (e, _) in &cfg.status_rules {
        n = n.replace(e.as_str(), "");
    }
    n.trim_start_matches(|c: char| !c.is_alphanumeric()).to_string()
}

/// Grupo de un estado: los subestados (p. ej. «En revisión» dentro de «En proceso») no se pisan.
pub fn group(status: &str) -> u8 {
    match status {
        "in_progress" | "in_review" | "changes_requested" => 1,
        "paused" => 4, // grupo propio: ⬜ debe poder pausar una comisión en proceso y 🟧 reanudarla
        "finished" | "delivered" => 2,
        "cancelled" => 3,
        _ => 0,
    }
}

pub fn is_done(status: Option<&str>) -> bool {
    status.is_some_and(|s| group(s) == 2)
}

/// Aplica a la comisión vinculada el estado que indica el canal, sin duplicar nada y sin pisar subestados
/// ni comisiones canceladas. Devuelve el estado nuevo si cambió.
pub fn apply_status(c: &Connection, ticket: i64) -> R<Option<String>> {
    let (cid, target): (Option<i64>, Option<String>) =
        c.query_row("SELECT commission_id, channel_status FROM discord_tickets WHERE id = ?", [ticket], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let (Some(cid), Some(target)) = (cid, target) else { return Ok(None) };
    let cur: Option<String> = c.query_row("SELECT status FROM commissions WHERE id = ? AND deleted_at IS NULL", [cid], |r| r.get(0)).optional()?;
    let Some(cur) = cur else { return Ok(None) };
    if group(&cur) == group(&target) || group(&cur) == 3 {
        return Ok(None);
    }
    let mut m = serde_json::Map::new();
    m.insert("id".into(), json!(cid));
    m.insert("status".into(), json!(target));
    schema::save(c, schema::entity("commissions")?, &m)?;
    let label = schema::STATUS.iter().find(|s| s.0 == target).map(|s| s.1).unwrap_or(&target);
    push_change(c, ticket, &format!("Comisión marcada como «{label}» por el nombre del canal"))?;
    Ok(Some(target))
}

/// Comodín `*`, sin distinguir mayúsculas.
pub fn glob(pat: &str, s: &str) -> bool {
    let (p, s) = (pat.to_lowercase(), s.to_lowercase());
    let parts: Vec<&str> = p.split('*').collect();
    if parts.len() == 1 {
        return p == s;
    }
    let mut rest = s.as_str();
    for (i, part) in parts.iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        if i == 0 {
            match rest.strip_prefix(part) {
                Some(r) => rest = r,
                None => return false,
            }
        } else if i == parts.len() - 1 {
            return rest.ends_with(part);
        } else {
            match rest.find(part) {
                Some(k) => rest = &rest[k + part.len()..],
                None => return false,
            }
        }
    }
    true
}
fn any(pats: &[String], s: &str) -> bool {
    pats.iter().any(|p| glob(p, s))
}

/// Dentro de las categorías o canales elegidos (los hilos heredan de su canal y de la categoría del canal).
pub fn in_scope(cfg: &Cfg, chans: &HashMap<String, Chan>, ch: &Chan) -> bool {
    if ch.id == cfg.admin_channel || ch.kind == 4 {
        return false;
    }
    let sel = |id: &str| cfg.channels.iter().any(|c| c == id) || cfg.categories.iter().any(|c| c == id);
    if cfg.channels.contains(&ch.id) {
        return true;
    }
    let Some(p) = &ch.parent else { return false };
    sel(p) || (ch.is_thread() && chans.get(p).and_then(|pc| pc.parent.as_deref()).is_some_and(|gp| cfg.categories.iter().any(|c| c == gp)))
}

/// ¿Es un ticket? Canal de texto o hilo en el ámbito, no excluido por nombre y, si hay patrones de inclusión,
/// que coincida con alguno o se haya elegido explícitamente. Los mensajes de bots de tickets lo confirman aparte.
pub fn is_ticket(cfg: &Cfg, chans: &HashMap<String, Chan>, ch: &Chan) -> bool {
    [0, 5, 10, 11, 12].contains(&ch.kind)
        && in_scope(cfg, chans, ch)
        && !any(&cfg.exclude, &clean_name(cfg, &ch.name))
        && (cfg.include.is_empty() || any(&cfg.include, &clean_name(cfg, &ch.name)) || cfg.channels.contains(&ch.id))
}

pub fn closed_by_name(cfg: &Cfg, name: &str) -> bool {
    any(&cfg.closed, &clean_name(cfg, name))
}

const CLOSE_WORDS: &[&str] = &["ticket closed", "ticket cerrado", "closed the ticket", "cerró el ticket", "ticket has been closed", "se cerró el ticket"];

pub fn role_of(cfg: &Cfg, me: &str, m: &Msg) -> &'static str {
    if !me.is_empty() && m.author_id == me {
        "self"
    } else if m.bot {
        "bot"
    } else if cfg.team_ids.contains(&m.author_id) || m.roles.iter().any(|r| cfg.team_roles.contains(r)) {
        "team"
    } else {
        "client"
    }
}

fn is_ticket_bot(cfg: &Cfg, m: &Msg) -> bool {
    m.bot && (cfg.ticket_bots.is_empty() || cfg.ticket_bots.contains(&m.author_id))
}

const TRIVIAL: &[&str] = &[
    "ok", "oki", "okay", "okey", "vale", "va", "gracias", "muchas gracias", "mil gracias", "thanks", "thank you", "thx", "ty", "jaja", "jajaja", "jajajaja",
    "xd", "lol", "perfecto", "genial", "nice", "cool", "bien", "dale", "listo", "de nada", "np",
];

/// Filtro barato antes de gastar tokens: agradecimientos, risas o emojis sueltos no disparan la IA
/// (aunque se incluyen como contexto cuando llega algo relevante).
pub fn relevant(cfg: &Cfg, role: &str, m: &Msg) -> bool {
    match role {
        "self" => false,
        "bot" => is_ticket_bot(cfg, m) && m.content.contains("[embed]") && m.content.chars().count() > 24,
        _ => {
            if !m.attachments.is_empty() {
                return true;
            }
            let norm: String = m.content.to_lowercase().chars().filter(|c| c.is_alphanumeric() || c.is_whitespace()).collect();
            let norm = norm.split_whitespace().collect::<Vec<_>>().join(" ");
            !norm.is_empty() && !TRIVIAL.contains(&norm.as_str())
        }
    }
}

/// Quita datos personales innecesarios antes de enviar texto a la IA: correos, teléfonos o números largos
/// (tarjetas, cuentas) y menciones con identificadores. Los enlaces se conservan.
pub fn scrub(s: &str) -> String {
    let mut urls = Vec::new();
    let words: Vec<String> = s
        .split(' ')
        .map(|w| {
            if w.starts_with("http://") || w.starts_with("https://") {
                urls.push(w.to_string());
                format!("\u{1}{}\u{1}", urls.len() - 1)
            } else if w.contains('@') && w.contains('.') && !w.starts_with("<@") {
                "[correo]".to_string()
            } else {
                w.to_string()
            }
        })
        .collect();
    let chars: Vec<char> = words.join(" ").chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        // Menciones <@123>, <@!123>, <@&123>, <#123>
        if ch == '<' && i + 2 < chars.len() && (chars[i + 1] == '@' || chars[i + 1] == '#') {
            if let Some(end) = chars[i..].iter().position(|&c| c == '>') {
                let inner: String = chars[i + 2..i + end].iter().collect();
                let inner = inner.trim_start_matches(['!', '&']);
                if !inner.is_empty() && inner.chars().all(|c| c.is_ascii_digit()) {
                    out.push_str(match (chars[i + 1], chars[i + 2]) {
                        ('#', _) => "#canal",
                        (_, '&') => "@rol",
                        _ => "@mención",
                    });
                    i += end + 1;
                    continue;
                }
            }
        }
        if ch.is_ascii_digit() || (ch == '+' && chars.get(i + 1).is_some_and(|c| c.is_ascii_digit())) {
            let (mut j, mut digits, mut last) = (i, 0, i);
            while j < chars.len() && (chars[j].is_ascii_digit() || " -.()+".contains(chars[j])) {
                if chars[j].is_ascii_digit() {
                    digits += 1;
                    last = j;
                }
                j += 1;
            }
            let run: String = chars[i..=last].iter().collect();
            // Fechas (2026-12-20) y horas no son teléfonos.
            let date_like = run.split(|c: char| !c.is_ascii_digit()).any(|g| g.len() == 4) && (run.contains('-') || run.contains('/'));
            if digits >= 9 && !date_like {
                out.push_str("[número]");
            } else {
                out.push_str(&run);
            }
            i = last + 1;
            continue;
        }
        out.push(ch);
        i += 1;
    }
    for (k, u) in urls.iter().enumerate() {
        out = out.replace(&format!("\u{1}{k}\u{1}"), u);
    }
    out
}

fn utc_to_local(s: &str) -> String {
    chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S")
        .map(|t| t.and_utc().with_timezone(&chrono::Local).format("%Y-%m-%dT%H:%M:%S").to_string())
        .unwrap_or_else(|_| schema::now())
}

fn after_minutes(min: i64) -> String {
    (chrono::Local::now().naive_local() + chrono::Duration::minutes(min)).format("%Y-%m-%dT%H:%M:%S").to_string()
}

/// Agrupación: cada mensaje relevante aplaza el lote `debounce_min`, pero nunca más allá de `max_wait_min` desde
/// el primer mensaje pendiente.
pub fn schedule_batch(c: &Connection, cfg: &Cfg, ticket: i64) -> R<()> {
    let now = schema::now();
    c.execute("UPDATE discord_tickets SET first_pending_at = COALESCE(first_pending_at, ?) WHERE id = ?", params![now, ticket])?;
    let first: String = c.query_row("SELECT first_pending_at FROM discord_tickets WHERE id = ?", [ticket], |r| r.get(0))?;
    let cap = schema::parse_dt(&first).map(|t| (t + chrono::Duration::minutes(cfg.max_wait_min)).format("%Y-%m-%dT%H:%M:%S").to_string()).unwrap_or_else(|| now.clone());
    let due = after_minutes(cfg.debounce_min).min(cap);
    c.execute(
        "UPDATE discord_tickets SET pending = pending + 1, due_at = ?, updated_at = ?,
         proc_state = CASE WHEN proc_state IN ('processed','partial','intervention','waiting_client') THEN 'pending' ELSE proc_state END WHERE id = ?",
        params![due, now, ticket],
    )?;
    Ok(())
}

pub fn push_change(c: &Connection, ticket: i64, text: &str) -> R<()> {
    let cur: String = c.query_row("SELECT changes FROM discord_tickets WHERE id = ?", [ticket], |r| r.get(0))?;
    let mut v: Vec<Value> = serde_json::from_str(&cur).unwrap_or_default();
    v.insert(0, json!({"at": schema::now(), "text": discord::clip(text, 160)}));
    v.truncate(10);
    c.execute("UPDATE discord_tickets SET changes = ?, updated_at = ? WHERE id = ?", params![Value::Array(v).to_string(), schema::now(), ticket])?;
    Ok(())
}

pub fn ticket_id(c: &Connection, channel: &str) -> Option<i64> {
    c.query_row("SELECT id FROM discord_tickets WHERE channel_id = ?", [channel], |r| r.get(0)).optional().ok().flatten()
}

/// Crea o actualiza un ticket. Devuelve (id, nuevo).
pub fn upsert(c: &Connection, cfg: &Cfg, ch: &Chan) -> R<(i64, bool)> {
    let status = if ch.archived || closed_by_name(cfg, &ch.name) { "closed" } else { "open" };
    let kind = if ch.is_thread() { "thread" } else { "channel" };
    let now = schema::now();
    let cs = emoji_status(cfg, &ch.name);
    if let Some(id) = ticket_id(c, &ch.id) {
        let (old_name, old_status, old_cs): (String, String, Option<String>) =
            c.query_row("SELECT name, status, channel_status FROM discord_tickets WHERE id = ?", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        c.execute("UPDATE discord_tickets SET name = ?, parent_id = ?, status = ?, channel_status = ?, updated_at = ? WHERE id = ?", params![ch.name, ch.parent, status, cs, now, id])?;
        if old_cs != cs {
            // Cambio de nombre en tiempo real (p. ej. el equipo añadió ✅): estado de la comisión sin pasar por la IA.
            c.execute("UPDATE discord_tickets SET status_changed_at = ? WHERE id = ?", params![now, id])?;
            if apply_status(c, id)?.is_none() {
                push_change(c, id, &format!("Canal renombrado a #{}", ch.name))?;
            }
        } else if old_status != status {
            push_change(c, id, if status == "closed" { "Ticket cerrado o archivado" } else { "Ticket reabierto" })?;
        } else if old_name != ch.name {
            push_change(c, id, &format!("Canal renombrado a #{}", ch.name))?;
        }
        return Ok((id, false));
    }
    c.execute(
        "INSERT INTO discord_tickets (channel_id, guild_id, parent_id, name, kind, status, channel_status, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        params![ch.id, cfg.guild, ch.parent, ch.name, kind, status, cs, now, now],
    )?;
    let id = c.last_insert_rowid();
    push_change(c, id, "Ticket detectado")?;
    Ok((id, true))
}

pub fn set_status(c: &Connection, channel: &str, status: &str) -> R<Option<i64>> {
    let Some(id) = ticket_id(c, channel) else { return Ok(None) };
    let n = c.execute("UPDATE discord_tickets SET status = ?, updated_at = ? WHERE id = ? AND status != ?", params![status, schema::now(), id, status])?;
    if n > 0 {
        push_change(c, id, match status {
            "deleted" => "Canal eliminado en Discord",
            "closed" => "Ticket cerrado",
            _ => "Ticket reabierto",
        })?;
    }
    Ok(Some(id))
}

/// Guarda un mensaje nuevo en la caché y actualiza el ticket (cursor, actividad, lote pendiente con debounce).
/// Devuelve true si es nuevo y relevante.
pub fn store(c: &Connection, cfg: &Cfg, me: &str, ticket: i64, m: &Msg) -> R<bool> {
    let role = role_of(cfg, me, m);
    let rel = relevant(cfg, role, m);
    let at = utc_to_local(&m.at);
    let n = c.execute(
        "INSERT OR IGNORE INTO discord_messages (id, channel_id, author_id, author_name, role, content, attachments, created_at, edited_at, relevant)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        params![m.id as i64, m.channel_id, m.author_id, m.author, role, m.content, json!(m.attachments).to_string(), at, m.edited, rel],
    )?;
    c.execute("UPDATE discord_tickets SET last_message_id = MAX(COALESCE(last_message_id, 0), ?) WHERE id = ?", params![m.id as i64, ticket])?;
    if n == 0 {
        return Ok(false);
    }
    match role {
        "client" => {
            c.execute("UPDATE discord_tickets SET last_client_at = MAX(COALESCE(last_client_at, ''), ?) WHERE id = ?", params![at, ticket])?;
            c.execute(
                "UPDATE discord_tickets SET opener_id = ?, opener_name = ?, opener_handle = ? WHERE id = ? AND opener_id IS NULL",
                params![m.author_id, m.author, m.handle, ticket],
            )?;
            if let Some(av) = &m.avatar {
                c.execute("UPDATE discord_tickets SET opener_avatar = ? WHERE id = ? AND opener_id = ?", params![av, ticket, m.author_id])?;
            }
        }
        "team" => {
            c.execute("UPDATE discord_tickets SET last_team_at = MAX(COALESCE(last_team_at, ''), ?) WHERE id = ?", params![at, ticket])?;
        }
        "bot" if CLOSE_WORDS.iter().any(|w| m.content.to_lowercase().contains(w)) => {
            c.execute("UPDATE discord_tickets SET status = 'closed' WHERE id = ? AND status = 'open'", [ticket])?;
            push_change(c, ticket, "El bot de tickets indicó que se cerró")?;
        }
        _ => {}
    }
    if rel {
        schedule_batch(c, cfg, ticket)?;
    }
    Ok(rel)
}

/// Mensaje editado: se actualiza la caché y, si sigue siendo relevante, vuelve a la cola.
pub fn edit(c: &Connection, cfg: &Cfg, d: &Value) -> R<Option<i64>> {
    let id = discord::id_of(&d["id"]) as i64;
    let Some((channel, role, old)): Option<(String, String, String)> =
        c.query_row("SELECT channel_id, role, content FROM discord_messages WHERE id = ?", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?
    else {
        return Ok(None);
    };
    let Some(content) = (d.get("content").is_some() || d.get("embeds").is_some()).then(|| {
        let mut s = d["content"].as_str().unwrap_or("").trim().to_string();
        let e = discord::embeds_text(d);
        if !e.is_empty() {
            s = if s.is_empty() { e } else { format!("{s}\n{e}") };
        }
        s
    }) else {
        return Ok(None);
    };
    if content == old {
        return Ok(None);
    }
    let m = Msg { content: content.clone(), bot: role == "bot", author_id: d["author"]["id"].as_str().unwrap_or("").into(), ..Default::default() };
    let rel = relevant(cfg, &role, &m);
    c.execute("UPDATE discord_messages SET content = ?, edited_at = ?, relevant = ?, processed = 0 WHERE id = ?", params![content, schema::now(), rel, id])?;
    let Some(t) = ticket_id(c, &channel) else { return Ok(None) };
    push_change(c, t, &format!("Mensaje editado: {}", discord::clip(&content, 80)))?;
    if rel {
        schedule_batch(c, cfg, t)?;
    }
    Ok(Some(t))
}

pub fn delete(c: &Connection, ids: &[u64]) -> R<Option<i64>> {
    let mut ticket = None;
    for id in ids {
        let ch: Option<String> = c.query_row("SELECT channel_id FROM discord_messages WHERE id = ? AND deleted = 0", [*id as i64], |r| r.get(0)).optional()?;
        if let Some(ch) = ch {
            c.execute("UPDATE discord_messages SET deleted = 1 WHERE id = ?", [*id as i64])?;
            ticket = ticket_id(c, &ch);
        }
    }
    if let Some(t) = ticket {
        push_change(c, t, &format!("{} mensaje(s) eliminado(s) en Discord", ids.len()))?;
    }
    Ok(ticket)
}

/// Vincula el ticket con un cliente existente por su usuario de Discord (determinista, sin IA).
fn auto_link_client(c: &Connection, ticket: i64) -> R<()> {
    let (cl, handle, name): (Option<i64>, Option<String>, Option<String>) =
        c.query_row("SELECT client_id, opener_handle, opener_name FROM discord_tickets WHERE id = ?", [ticket], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    if cl.is_some() {
        return Ok(());
    }
    for h in [handle, name].into_iter().flatten().filter(|h| h.len() >= 2) {
        let found: Option<i64> = c
            .query_row(
                "SELECT id FROM clients WHERE deleted_at IS NULL AND lower(trim(replace(discord, '@', ''))) = lower(trim(replace(?, '@', ''))) LIMIT 1",
                [&h],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = found {
            c.execute("UPDATE discord_tickets SET client_id = ? WHERE id = ?", params![id, ticket])?;
            return Ok(());
        }
    }
    Ok(())
}

/// Texto (no confiable) con los mensajes nuevos y contexto (de confianza) con el estado actual.
/// Devuelve None si no hay nada nuevo.
pub fn batch(c: &Connection, ticket: i64) -> R<Option<(String, String, Vec<i64>)>> {
    auto_link_client(c, ticket)?;
    let t = c.query_row(
        "SELECT channel_id, name, status, client_id, commission_id, opener_name, opener_handle, COALESCE(summary, ''), channel_status FROM discord_tickets WHERE id = ?",
        [ticket],
        |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<i64>>(3)?,
                r.get::<_, Option<i64>>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, Option<String>>(6)?,
                r.get::<_, String>(7)?,
                r.get::<_, Option<String>>(8)?,
            ))
        },
    )?;
    let (channel, name, status, client, commission, opener, handle, summary, cstatus) = t;
    let mut st = c.prepare("SELECT id, author_name, role, content, attachments, created_at, edited_at, deleted FROM discord_messages WHERE channel_id = ? AND processed = 0 AND role != 'self' ORDER BY id")?;
    type Row = (i64, Option<String>, String, String, String, String, Option<String>, bool);
    let rows: Vec<Row> = st.query_map([&channel], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?)))?.collect::<Result<_, _>>()?;
    if rows.is_empty() {
        return Ok(None);
    }
    let ids: Vec<i64> = rows.iter().map(|r| r.0).collect();
    let line = |r: &Row| {
        let who = match r.2.as_str() {
            "client" => "cliente",
            "team" => "equipo",
            _ => "bot",
        };
        let mut s = format!("[{}] {} ({who}){}: {}", r.5.replace('T', " ").chars().take(16).collect::<String>(), r.1.as_deref().unwrap_or("?"), if r.7 { " [eliminado]" } else if r.6.is_some() { " [editado]" } else { "" }, scrub(&r.3));
        let att: Vec<String> = serde_json::from_str(&r.4).unwrap_or_default();
        if !att.is_empty() {
            s += &format!("\n  adjuntos: {}", att.join("; "));
        }
        s
    };
    // Lotes grandes (importación): el inicio (formulario) y lo más reciente.
    let lines: Vec<String> = rows.iter().map(line).collect();
    let budget = 14_000;
    let text = if lines.iter().map(|l| l.len() + 1).sum::<usize>() <= budget {
        lines.join("\n")
    } else {
        let head: Vec<String> = lines.iter().take(8).cloned().collect();
        let mut tail = Vec::new();
        let mut used: usize = head.iter().map(|l| l.len() + 1).sum();
        for l in lines.iter().skip(8).rev() {
            if used + l.len() > budget {
                break;
            }
            used += l.len() + 1;
            tail.push(l.clone());
        }
        tail.reverse();
        format!("{}\n(… {} mensajes intermedios omitidos …)\n{}", head.join("\n"), lines.len() - head.len() - tail.len(), tail.join("\n"))
    };
    let content = format!("Ticket de Discord #{name} ({})\n{text}", if status == "open" { "abierto" } else { "cerrado" });
    let mut ctx = format!("Ticket de Discord: ticket_id={ticket}, canal «{name}», estado {status}. Autor del ticket: «{}» (usuario de Discord «{}»).\n", opener.as_deref().unwrap_or("desconocido"), handle.as_deref().unwrap_or("?"));
    match client {
        Some(id) => {
            let n: String = c.query_row("SELECT name FROM clients WHERE id = ?", [id], |r| r.get(0)).unwrap_or_default();
            ctx += &format!("Cliente vinculado: id {id} «{n}» (no lo vuelvas a crear).\n");
        }
        None => ctx += "Sin cliente vinculado: busca con find_client por nombre o usuario de Discord antes de crear (discord = usuario de Discord).\n",
    }
    if let Some(id) = commission {
        let r = c
            .query_row(
                "SELECT code, title, status, COALESCE(due_date, '-'), COALESCE(price, '-'), currency, materials, pending_info, progress FROM commissions WHERE id = ?",
                [id],
                |r| Ok(format!("id {id} {} «{}» estado {}, entrega {}, precio {} {}, materiales {}, pendiente {}, progreso {}%", r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?, r.get::<_, String>(5)?, r.get::<_, String>(6)?, r.get::<_, String>(7)?, r.get::<_, i64>(8)?)),
            )
            .unwrap_or_default();
        let mut q = c.prepare("SELECT id, title FROM tasks WHERE commission_id = ? AND done = 0 ORDER BY sort, id LIMIT 20")?;
        let tasks: Vec<String> = q.query_map([id], |r| Ok(format!("{}:{}", r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?.filter_map(|x| x.ok()).collect();
        ctx += &format!("Comisión vinculada: {r}. Tareas abiertas (id:título): {}.\n", if tasks.is_empty() { "ninguna".into() } else { tasks.join(", ") });
    }
    if !summary.is_empty() {
        ctx += &format!("Resumen acumulado de lo ya procesado: {summary}\n");
    }
    if let Some(cs) = cstatus.as_deref() {
        let label = schema::STATUS.iter().find(|s| s.0 == cs).map(|s| s.1).unwrap_or(cs);
        ctx += &format!("Estado indicado por el nombre del canal (lo marca el equipo y tiene prioridad): {cs} («{label}»).\n");
        ctx += if is_done(Some(cs)) {
            "Comisión FINALIZADA: regístrala como historial (create_commission con status=\"finished\", precio, fechas, categoría y horas si constan) y marca sus tareas como completadas. No crees tareas pendientes, recordatorios ni planificación, y no la reportes como pendiente.\n"
        } else {
            "Comisión ACTIVA: analiza toda la conversación y extrae precio, moneda, fechas de entrega, instrucciones, referencias (enlaces y adjuntos) y requisitos técnicos (duración, resolución, formato). Guárdalos en la comisión (description, pending_info, materials y record_change_request con new_references). Genera las tareas pendientes que falten, asígnalas al integrante con la habilidad adecuada (skill + assign_team_member) y ejecuta organize_schedule.\n"
        };
    }
    ctx += &format!(
        "Instrucciones para tickets: compara los mensajes nuevos con el estado actual y actualiza solo lo que cambió, sin duplicar clientes, comisiones, tareas ni pagos. \
Solicitud nueva sin comisión vinculada → find_commission y, si no existe, create_commission (+ create_client). Materiales o ilustraciones recibidos → update_commission materials; \
referencias → record_change_request con new_references; cambios o una escena nueva → record_change_request (extra_work=true si sale del alcance); pago que el cliente dice haber hecho → register_payment_claim; \
avance inequívoco de un integrante → complete_task. Asigna tareas según las habilidades del equipo (skill + assign_team_member) y usa organize_schedule si creaste tareas. \
Nunca confirmes pagos ni cambies precio o fecha acordados sin aprobación. No respondas al cliente. \
Al terminar llama SIEMPRE link_discord_ticket con ticket_id={ticket}, client_id y commission_id, un resumen acumulado (≤ 600 caracteres, en español), missing_info, problems y waiting_on."
    );
    Ok(Some((content, ctx, ids)))
}

pub fn runs_today(c: &Connection) -> R<i64> {
    Ok(c.query_row("SELECT COUNT(*) FROM inbox WHERE source = 'discord' AND created_at >= ?", [format!("{}T00:00:00", schema::today())], |r| r.get(0))?)
}

/// Tickets cuyo lote ya cumplió el debounce y no tienen otro en curso.
pub fn due(c: &Connection) -> R<Vec<i64>> {
    let mut st = c.prepare(
        "SELECT t.id FROM discord_tickets t LEFT JOIN inbox i ON i.id = t.inbox_id
         WHERE t.pending > 0 AND t.status != 'deleted' AND COALESCE(t.due_at, '') <= ? AND (i.id IS NULL OR i.status NOT IN ('pending', 'processing'))
         ORDER BY COALESCE(t.channel_status IN ('finished', 'delivered'), 0), t.due_at LIMIT 10",
    )?;
    let v = st.query_map([schema::now()], |r| r.get(0))?.collect::<Result<_, _>>()?;
    Ok(v)
}

/// Pone el lote del ticket en la bandeja (cola del agente). Devuelve el id del elemento creado.
pub fn enqueue(c: &Connection, ticket: i64) -> R<Option<i64>> {
    let Some((content, ctx, ids)) = batch(c, ticket)? else {
        c.execute("UPDATE discord_tickets SET pending = 0 WHERE id = ?", [ticket])?;
        return Ok(None);
    };
    let (channel, name, opener): (String, String, Option<String>) = c.query_row("SELECT channel_id, name, opener_name FROM discord_tickets WHERE id = ?", [ticket], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    let mut m = serde_json::Map::new();
    m.insert("source".into(), json!("discord"));
    m.insert("sender".into(), json!(opener.unwrap_or_else(|| format!("#{name}"))));
    m.insert("content".into(), json!(content));
    m.insert("external_id".into(), json!(format!("discord:{channel}:{}", ids.last().unwrap_or(&0))));
    let (iid, dup) = crate::agent_cmds::inbox_insert(c, &m)?;
    c.execute("UPDATE inbox SET context = ?, client_id = COALESCE(client_id, (SELECT client_id FROM discord_tickets WHERE id = ?)) WHERE id = ?", params![ctx, ticket, iid])?;
    let marks = ids.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(",");
    c.execute(&format!("UPDATE discord_messages SET processed = 1 WHERE id IN ({marks})"), [])?;
    c.execute("UPDATE discord_tickets SET pending = 0, inbox_id = ?, retries = 0, updated_at = ? WHERE id = ?", params![iid, schema::now(), ticket])?;
    Ok((!dup).then_some(iid))
}

/// Resultado del agente (herramienta link_discord_ticket).
pub fn link(c: &Connection, a: &Value) -> R<Value> {
    let id = a["ticket_id"].as_i64().ok_or("Falta ticket_id.")?;
    if ticket_id_exists(c, id)? == 0 {
        return err("Ticket inexistente.");
    }
    for (k, table) in [("client_id", "clients"), ("commission_id", "commissions")] {
        if let Some(v) = a[k].as_i64() {
            let ok: i64 = c.query_row(&format!("SELECT COUNT(*) FROM {table} WHERE id = ? AND deleted_at IS NULL"), [v], |r| r.get(0))?;
            if ok == 0 {
                return err(format!("{k} {v} no existe."));
            }
        }
    }
    let arr = |k: &str| Value::Array(a[k].as_array().cloned().unwrap_or_default().into_iter().filter(|x| x.is_string()).take(15).collect()).to_string();
    let prev: Option<i64> = c.query_row("SELECT commission_id FROM discord_tickets WHERE id = ?", [id], |r| r.get(0))?;
    c.execute(
        "UPDATE discord_tickets SET client_id = COALESCE(?, client_id), commission_id = COALESCE(?, commission_id), summary = COALESCE(?, summary),
         missing = ?, problems = ?, waiting_on = ?, updated_at = ? WHERE id = ?",
        params![
            a["client_id"].as_i64(),
            a["commission_id"].as_i64(),
            a["summary"].as_str().map(|s| discord::clip(s, 900)),
            arr("missing_info"),
            arr("problems"),
            a["waiting_on"].as_str().filter(|w| ["client", "team", "none"].contains(w)),
            schema::now(),
            id
        ],
    )?;
    if prev.is_none() && a["commission_id"].as_i64().is_some() {
        push_change(c, id, "Comisión vinculada")?;
    }
    apply_status(c, id)?;
    Ok(json!({"ok": true, "ticket_id": id}))
}

fn ticket_id_exists(c: &Connection, id: i64) -> R<i64> {
    Ok(c.query_row("SELECT COUNT(*) FROM discord_tickets WHERE id = ?", [id], |r| r.get(0))?)
}

/// Vista de la bandeja de tickets.
pub fn view(c: &Connection, unanswered_hours: f64) -> R<Vec<Value>> {
    let limit = (chrono::Local::now().naive_local() - chrono::Duration::minutes((unanswered_hours * 60.0) as i64)).format("%Y-%m-%dT%H:%M:%S").to_string();
    let mut st = c.prepare(
        "SELECT t.id, t.channel_id, t.guild_id, t.name, t.kind, t.status, t.client_id, cl.name, t.commission_id, cm.code, cm.title, cm.status,
                t.opener_name, t.summary, t.missing, t.problems, t.changes, t.waiting_on, t.last_client_at, t.last_team_at,
                t.pending, t.due_at, t.proc_state, t.proc_run_id, t.updated_at, t.proc_retry_at, t.channel_status,
                (SELECT COUNT(*) FROM discord_messages m WHERE m.channel_id = t.channel_id AND m.deleted = 0),
                t.proc_error, t.analysis IS NOT NULL, t.opener_avatar, cl.avatar,
                cm.price, cm.currency, cm.due_date, cat.name, mem.name, cm.priority, cm.materials, cm.progress,
                (SELECT COUNT(*) FROM tasks k WHERE k.commission_id = cm.id AND k.done = 0), t.opener_id
         FROM discord_tickets t LEFT JOIN clients cl ON cl.id = t.client_id LEFT JOIN commissions cm ON cm.id = t.commission_id
         LEFT JOIN categories cat ON cat.id = cm.category_id LEFT JOIN members mem ON mem.id = cm.member_id
         WHERE t.status NOT IN ('deleted') OR t.updated_at >= date('now', '-7 day')
         ORDER BY COALESCE(t.last_client_at, t.updated_at) DESC LIMIT 400",
    )?;
    let rows = st.query_map([], |r| {
        let js = |i: usize| -> rusqlite::Result<Value> { Ok(serde_json::from_str(&r.get::<_, String>(i)?).unwrap_or(json!([]))) };
        let last_client: Option<String> = r.get(18)?;
        let last_team: Option<String> = r.get(19)?;
        let status: String = r.get(5)?;
        let channel_status: Option<String> = r.get(26)?;
        let finished = is_done(channel_status.as_deref());
        let unanswered = status == "open" && !finished && last_client.as_ref().is_some_and(|lc| last_team.as_ref().is_none_or(|lt| lc > lt));
        let state: String = r.get(22)?;
        Ok(json!({
            "id": r.get::<_, i64>(0)?, "channel_id": r.get::<_, String>(1)?, "guild_id": r.get::<_, String>(2)?, "name": r.get::<_, String>(3)?,
            "kind": r.get::<_, String>(4)?, "status": status, "client_id": r.get::<_, Option<i64>>(6)?, "client": r.get::<_, Option<String>>(7)?,
            "commission_id": r.get::<_, Option<i64>>(8)?, "commission_code": r.get::<_, Option<String>>(9)?, "commission_title": r.get::<_, Option<String>>(10)?,
            "commission_status": r.get::<_, Option<String>>(11)?, "opener": r.get::<_, Option<String>>(12)?, "summary": r.get::<_, Option<String>>(13)?,
            "missing": js(14)?, "problems": js(15)?, "changes": js(16)?, "waiting_on": r.get::<_, Option<String>>(17)?,
            "last_client_at": last_client, "last_team_at": last_team, "pending": r.get::<_, i64>(20)?, "due_at": r.get::<_, Option<String>>(21)?,
            "state": state, "state_label": crate::pipeline::label(&state), "run_id": r.get::<_, Option<i64>>(23)?, "updated_at": r.get::<_, String>(24)?,
            "retry_at": r.get::<_, Option<String>>(25)?, "channel_status": channel_status, "finished": finished, "messages": r.get::<_, i64>(27)?,
            "proc_error": r.get::<_, Option<String>>(28)?, "has_analysis": r.get::<_, bool>(29)?,
            "avatar": r.get::<_, Option<String>>(30)?.or(r.get::<_, Option<String>>(31)?),
            "price": r.get::<_, Option<String>>(32)?, "currency": r.get::<_, Option<String>>(33)?, "commission_due": r.get::<_, Option<String>>(34)?,
            "category": r.get::<_, Option<String>>(35)?, "member": r.get::<_, Option<String>>(36)?, "priority": r.get::<_, Option<String>>(37)?,
            "materials": r.get::<_, Option<String>>(38)?, "progress": r.get::<_, Option<i64>>(39)?, "open_tasks": r.get::<_, i64>(40)?,
            "opener_id": r.get::<_, Option<String>>(41)?,
            "unanswered": unanswered, "unanswered_long": unanswered && last_client.as_deref().is_some_and(|lc| lc < limit.as_str()),
            "url": discord::link(&r.get::<_, String>(2)?, &r.get::<_, String>(1)?),
        }))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> Cfg {
        Cfg {
            guild: "1".into(),
            categories: vec!["100".into()],
            channels: vec!["200".into()],
            team_roles: vec!["9".into()],
            team_ids: vec!["42".into()],
            admin_channel: "300".into(),
            exclude: vec!["transcript*".into()],
            closed: vec!["closed-*".into()],
            debounce_min: 0,
            ..Default::default()
        }
    }
    fn ch(id: &str, name: &str, kind: i64, parent: Option<&str>) -> Chan {
        Chan { id: id.into(), name: name.into(), kind, parent: parent.map(String::from), ..Default::default() }
    }
    fn msg(id: u64, author: &str, content: &str) -> Msg {
        Msg { id, channel_id: "500".into(), author_id: author.into(), author: format!("u{author}"), handle: format!("h{author}"), content: content.into(), at: "2026-11-28T10:00:00".into(), ..Default::default() }
    }

    #[test]
    fn detects_tickets_by_category_channel_thread_and_rules() {
        let c = cfg();
        let mut map = HashMap::new();
        let ticket = ch("500", "ticket-0042", 0, Some("100"));
        let general = ch("600", "general", 0, Some("999"));
        let forum = ch("200", "pedidos", 0, Some("999"));
        map.insert("500".to_string(), ticket.clone());
        map.insert("200".to_string(), forum.clone());
        assert!(is_ticket(&c, &map, &ticket));
        assert!(!is_ticket(&c, &map, &general));
        assert!(is_ticket(&c, &map, &forum), "canal elegido explícitamente");
        assert!(is_ticket(&c, &map, &ch("700", "pedido de luna", 11, Some("200"))), "hilo dentro de un canal elegido");
        assert!(is_ticket(&c, &map, &ch("701", "hilo privado", 12, Some("500"))), "hilo de un canal de la categoría");
        assert!(!is_ticket(&c, &map, &ch("702", "transcript-0042", 0, Some("100"))), "excluido por nombre");
        assert!(!is_ticket(&c, &map, &ch("300", "commission-management", 0, Some("100"))), "canal administrativo");
        assert!(!is_ticket(&c, &map, &ch("100", "Tickets", 4, None)), "categoría");
        let mut c2 = c.clone();
        c2.include = vec!["ticket-*".into()];
        assert!(is_ticket(&c2, &map, &ticket));
        assert!(!is_ticket(&c2, &map, &ch("703", "soporte", 0, Some("100"))));
        assert!(closed_by_name(&c, "closed-0042"));
        assert!(glob("*-closed", "Ticket-CLOSED") && glob("a*b*c", "axxbyyc") && !glob("a*b", "ac"));
    }

    #[test]
    fn roles_relevance_and_scrub() {
        let c = cfg();
        let mut m = msg(1, "7", "Quiero un lyric video de 3 minutos");
        assert_eq!(role_of(&c, "99", &m), "client");
        assert!(relevant(&c, "client", &m));
        m.content = "¡Gracias!".into();
        assert!(!relevant(&c, "client", &m));
        m.content = "👍".into();
        assert!(!relevant(&c, "client", &m));
        m.content = "sí".into();
        assert!(relevant(&c, "client", &m), "una confirmación corta sí importa");
        m.attachments = vec!["a.png (u)".into()];
        m.content = "".into();
        assert!(relevant(&c, "client", &m));
        assert_eq!(role_of(&c, "99", &msg(2, "42", "x")), "team");
        let mut r = msg(3, "8", "x");
        r.roles = vec!["9".into()];
        assert_eq!(role_of(&c, "99", &r), "team");
        assert_eq!(role_of(&c, "99", &msg(4, "99", "x")), "self");
        let mut b = msg(5, "77", "[embed] Formulario | Servicio: Lyric video | Presupuesto: 80");
        b.bot = true;
        assert!(relevant(&c, "bot", &b));
        b.content = "[embed] hola".into();
        assert!(!relevant(&c, "bot", &b));
        let s = scrub("Escríbeme a luna@mail.com o al +52 55 1234 5678, entrega 2026-12-20 15:00 por 1500 MXN <@123456789012345678> https://cdn.discordapp.com/a/123456789012345678/x.png tarjeta 4111 1111 1111 1111");
        assert!(s.contains("[correo]") && !s.contains("luna@"));
        assert!(s.contains("al [número]"), "{s}");
        assert!(s.contains("2026-12-20 15:00") && s.contains("1500 MXN"), "{s}");
        assert!(s.contains("@mención") && s.contains("https://cdn.discordapp.com/a/123456789012345678/x.png"), "{s}");
        assert!(s.contains("tarjeta [número]"), "{s}");
    }

    #[test]
    fn incremental_batches_edits_deletes_and_link() {
        let conn = crate::db::open_memory().unwrap();
        let c = cfg();
        let (t, new) = upsert(&conn, &c, &ch("500", "ticket-0042", 0, Some("100"))).unwrap();
        assert!(new);
        assert!(!upsert(&conn, &c, &ch("500", "ticket-0042", 0, Some("100"))).unwrap().1);
        assert!(store(&conn, &c, "99", t, &msg(10, "7", "Hola, quiero un lyric video para el 20 de diciembre")).unwrap());
        assert!(!store(&conn, &c, "99", t, &msg(10, "7", "Hola, quiero un lyric video para el 20 de diciembre")).unwrap(), "sin duplicados");
        assert!(!store(&conn, &c, "99", t, &msg(11, "7", "gracias")).unwrap());
        let (content, ctx, ids) = batch(&conn, t).unwrap().unwrap();
        assert_eq!(ids, vec![10, 11]);
        assert!(content.contains("u7 (cliente)") && content.contains("lyric video"));
        assert!(ctx.contains("ticket_id=") && ctx.contains("Sin cliente vinculado"));
        assert_eq!(due(&conn).unwrap(), vec![t]);
        let iid = enqueue(&conn, t).unwrap().unwrap();
        assert!(due(&conn).unwrap().is_empty(), "nada pendiente tras encolar");
        let ictx: String = conn.query_row("SELECT context FROM inbox WHERE id = ?", [iid], |r| r.get(0)).unwrap();
        assert!(ictx.contains("link_discord_ticket"));
        // Mensaje nuevo mientras el anterior está en cola: espera a que termine (no se lanza otra ejecución).
        store(&conn, &c, "99", t, &msg(12, "42", "Ya terminé el storyboard")).unwrap();
        assert!(due(&conn).unwrap().is_empty());
        conn.execute("UPDATE inbox SET status = 'processed' WHERE id = ?", [iid]).unwrap();
        assert_eq!(due(&conn).unwrap(), vec![t]);
        let (content, _, ids) = batch(&conn, t).unwrap().unwrap();
        assert_eq!(ids, vec![12], "solo lo nuevo");
        assert!(content.contains("(equipo)"));
        // Edición y borrado.
        assert_eq!(edit(&conn, &c, &json!({"id": "10", "channel_id": "500", "content": "Mejor para el 22 de diciembre"})).unwrap(), Some(t));
        let p: i64 = conn.query_row("SELECT processed FROM discord_messages WHERE id = 10", [], |r| r.get(0)).unwrap();
        assert_eq!(p, 0);
        assert_eq!(delete(&conn, &[11]).unwrap(), Some(t));
        // Vínculo del agente.
        let cl = crate::schema::save(&conn, crate::schema::entity("clients").unwrap(), json!({"name": "Luna"}).as_object().unwrap()).unwrap();
        link(&conn, &json!({"ticket_id": t, "client_id": cl, "summary": "Lyric video para Luna", "missing_info": ["letra"], "waiting_on": "client"})).unwrap();
        assert!(link(&conn, &json!({"ticket_id": t, "client_id": 999})).is_err());
        let v = view(&conn, 12.0).unwrap();
        assert_eq!(v[0]["client"], "Luna");
        assert_eq!(v[0]["missing"][0], "letra");
        assert!(v[0]["changes"].as_array().unwrap().len() >= 3);
        assert_eq!(v[0]["unanswered"], false, "el equipo respondió después");
        assert_eq!(set_status(&conn, "500", "closed").unwrap(), Some(t));
    }

    #[test]
    fn emoji_status_follows_channel_renames_without_duplicates() {
        let conn = crate::db::open_memory().unwrap();
        let mut c = cfg();
        // Valores por defecto de la app: ✅ finalizada, 🟧 en proceso, sin emoji pendiente (en cola).
        let d = Cfg::load(&conn);
        assert_eq!(
            d.status_rules,
            vec![("✅".to_string(), "finished".to_string()), ("🟧".to_string(), "in_progress".to_string()), ("⬜".to_string(), "paused".to_string())]
        );
        c.status_rules = d.status_rules.clone();
        c.status_default = d.status_default.clone();
        c.include = vec!["ticket-*".into()];
        assert_eq!(emoji_status(&c, "✅┃ticket-12").as_deref(), Some("finished"));
        assert_eq!(emoji_status(&c, "🟧ticket-12").as_deref(), Some("in_progress"));
        assert_eq!(emoji_status(&c, "ticket-12").as_deref(), Some("queued"));
        assert_eq!(emoji_status(&c, "⬜ticket-12").as_deref(), Some("paused"));
        assert_eq!(clean_name(&c, "✅┃ticket-12"), "ticket-12");
        let map = HashMap::new();
        assert!(is_ticket(&c, &map, &ch("500", "✅-ticket-12", 0, Some("100"))), "los patrones de nombre ignoran el emoji");
        let (t, _) = upsert(&conn, &c, &ch("500", "ticket-12", 0, Some("100"))).unwrap();
        let o = crate::tools::execute(&conn, "create_commission", &json!({"title": "Lyric Nova"})).unwrap();
        let cid = o.result["commission_id"].as_i64().unwrap();
        link(&conn, &json!({"ticket_id": t, "commission_id": cid, "summary": "x"})).unwrap();
        let st = |conn: &Connection| conn.query_row("SELECT status FROM commissions WHERE id = ?", [cid], |r| r.get::<_, String>(0)).unwrap();
        let before = st(&conn);
        // En tiempo real: el equipo añade 🟧 y luego ✅ al nombre del canal.
        upsert(&conn, &c, &ch("500", "🟧ticket-12", 0, Some("100"))).unwrap();
        assert_eq!(st(&conn), "in_progress");
        conn.execute("UPDATE commissions SET status = 'in_review' WHERE id = ?", [cid]).unwrap();
        upsert(&conn, &c, &ch("500", "🟧┃ticket-12", 0, Some("100"))).unwrap();
        assert_eq!(st(&conn), "in_review", "los subestados no se pisan");
        upsert(&conn, &c, &ch("500", "✅ticket-12", 0, Some("100"))).unwrap();
        assert_eq!(st(&conn), "finished");
        let n: i64 = conn.query_row("SELECT COUNT(*) FROM commissions", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1, "sin duplicados");
        let _ = before;
        // Finalizada: sin alertas de falta de respuesta y contexto de historial para el agente.
        store(&conn, &c, "99", t, &msg(10, "7", "¿Ya está mi video?")).unwrap();
        let v = view(&conn, 0.0).unwrap();
        assert_eq!((v[0]["finished"].as_bool(), v[0]["unanswered"].as_bool()), (Some(true), Some(false)));
        let (_, ctx, _) = batch(&conn, t).unwrap().unwrap();
        assert!(ctx.contains("FINALIZADA") && ctx.contains("historial"));
        // Cancelada: el nombre del canal no la reabre.
        conn.execute("UPDATE commissions SET status = 'cancelled' WHERE id = ?", [cid]).unwrap();
        upsert(&conn, &c, &ch("500", "🟧ticket-12", 0, Some("100"))).unwrap();
        assert_eq!(st(&conn), "cancelled");
        // Activa: instrucciones para extraer datos y generar tareas.
        let (t2, _) = upsert(&conn, &c, &ch("600", "🟧ticket-13", 0, Some("100"))).unwrap();
        let mut m2 = msg(20, "8", "Quiero un lyric video de 3 min para el 20 de diciembre, 80 USD");
        m2.channel_id = "600".into();
        store(&conn, &c, "99", t2, &m2).unwrap();
        let (_, ctx, _) = batch(&conn, t2).unwrap().unwrap();
        assert!(ctx.contains("ACTIVA") && ctx.contains("assign_team_member"));
    }

    #[test]
    fn links_existing_client_by_discord_handle() {
        let conn = crate::db::open_memory().unwrap();
        let c = cfg();
        let cl = crate::schema::save(&conn, crate::schema::entity("clients").unwrap(), json!({"name": "Kai", "discord": "@h7"}).as_object().unwrap()).unwrap();
        let (t, _) = upsert(&conn, &c, &ch("500", "ticket-1", 0, Some("100"))).unwrap();
        store(&conn, &c, "99", t, &msg(10, "7", "Hola de nuevo")).unwrap();
        let (_, ctx, _) = batch(&conn, t).unwrap().unwrap();
        assert!(ctx.contains(&format!("Cliente vinculado: id {cl}")), "{ctx}");
    }
}
