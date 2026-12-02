//! Reglas de negocio que se ejecutan alrededor del guardado genérico: folios, plantillas de tareas, progreso,
//! cálculo de netos, tipos de cambio históricos y datos derivados para la interfaz.
use crate::error::*;
use crate::finance;
use crate::money::{self, Ccy};
use crate::schema::{self, Entity, Fields};
use rusqlite::types::Value as Sql;
use rusqlite::{params, Connection, OptionalExtension};
use rust_decimal::Decimal;
use serde_json::{json, Value};
use std::str::FromStr;

fn text(f: &Fields, old: Option<&Value>, k: &str) -> Option<String> {
    match f.get(k) {
        Some(Sql::Text(s)) => Some(s.clone()),
        Some(Sql::Integer(i)) => Some(i.to_string()),
        Some(_) => None,
        None => old.and_then(|o| o.get(k)).and_then(|v| match v {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        }),
    }
}
fn dec(f: &Fields, old: Option<&Value>, k: &str) -> Decimal {
    text(f, old, k).and_then(|s| Decimal::from_str(&s).ok()).unwrap_or(Decimal::ZERO)
}

pub fn next_code(conn: &Connection, table: &str, prefix: &str) -> R<String> {
    let year = schema::today().format("%Y").to_string();
    let like = format!("{prefix}-{year}-%");
    let last: Option<String> =
        conn.query_row(&format!("SELECT code FROM {table} WHERE code LIKE ? ORDER BY code DESC LIMIT 1"), [&like], |r| r.get(0)).optional()?;
    let n = last.and_then(|c| c.rsplit('-').next().and_then(|n| n.parse::<u32>().ok())).unwrap_or(0) + 1;
    Ok(format!("{prefix}-{year}-{n:04}"))
}

/// Tipo de cambio vigente para registrar una transacción nueva (se guarda con ella y nunca se recalcula).
pub fn rate_for_new_transaction(conn: &Connection) -> R<String> {
    match crate::fx::effective(conn)? {
        Some(r) => Ok(r.normalize().to_string()),
        None => err("No hay ningún tipo de cambio registrado. Escribe el tipo de cambio de esta transacción o regístralo en Calculadoras › Divisas."),
    }
}

pub fn before_save(conn: &Connection, e: &Entity, old: Option<&Value>, f: &mut Fields) -> R<()> {
    let insert = old.is_none();
    match e.name {
        "commissions" => {
            if insert {
                if !f.contains_key("code") || matches!(f.get("code"), Some(Sql::Null)) {
                    f.insert("code", Sql::Text(next_code(conn, "commissions", "MC")?));
                }
                if !f.contains_key("currency") || matches!(f.get("currency"), Some(Sql::Null)) {
                    let c = crate::settings::get_str(conn, "default_currency").unwrap_or_else(|| "USD".into());
                    f.insert("currency", Sql::Text(c));
                }
                if !f.contains_key("requested_at") || matches!(f.get("requested_at"), Some(Sql::Null)) {
                    f.insert("requested_at", Sql::Text(schema::today().format("%Y-%m-%d").to_string()));
                }
            }
            for k in ["currency", "status", "priority", "materials", "awaiting_client"] {
                if matches!(f.get(k), Some(Sql::Null)) {
                    f.remove(k);
                }
            }
            if let Some(Sql::Integer(p)) = f.get("progress") {
                if *p > 100 {
                    return err("El progreso debe estar entre 0 y 100.");
                }
            }
            if let (Some(s), Some(d)) = (text(f, old, "start_date"), text(f, old, "due_date")) {
                if d < s {
                    return err("La fecha de entrega no puede ser anterior a la fecha de inicio.");
                }
            }
            if let (Some(Sql::Integer(inc)), Some(Sql::Integer(used))) = (f.get("revisions_included"), f.get("revisions_used")) {
                if used > inc {
                    // Permitido (revisiones extra), solo se informa en la interfaz.
                    let _ = (inc, used);
                }
            }
        }
        "payments" => {
            if matches!(f.get("kind"), Some(Sql::Null)) {
                f.remove("kind");
            }
            if matches!(f.get("confirmed"), Some(Sql::Null)) {
                f.remove("confirmed");
            }
            for k in ["platform_fee", "tax"] {
                if matches!(f.get(k), Some(Sql::Null)) {
                    f.insert(k, Sql::Text("0.00".into()));
                }
            }
            let gross = dec(f, old, "gross");
            let fee = dec(f, old, "platform_fee") + dec(f, old, "tax");
            if fee > gross {
                return err("Las comisiones e impuestos no pueden superar la cantidad bruta.");
            }
            let net_given = matches!(f.get("net"), Some(Sql::Text(_)));
            let touches = ["gross", "platform_fee", "tax"].iter().any(|k| f.contains_key(k));
            if insert && !net_given || !insert && touches && !net_given {
                f.insert("net", Sql::Text(money::s2(gross - fee)));
            } else if net_given && dec(f, old, "net") > gross {
                return err("La cantidad neta no puede superar la bruta.");
            }
            fill_rate(conn, f, old)?;
        }
        "refunds" | "expenses" => fill_rate(conn, f, old)?,
        "time_entries" => {
            if let (Some(s), Some(en)) = (text(f, old, "started_at"), text(f, old, "ended_at")) {
                if en <= s {
                    return err("El fin de la sesión debe ser posterior al inicio.");
                }
            }
        }
        "calendar_events" => {
            if let (Some(s), Some(en)) = (text(f, old, "start_at"), text(f, old, "end_at")) {
                if en < s {
                    return err("El fin del evento no puede ser anterior al inicio.");
                }
            }
            for k in ["kind", "all_day", "repeat_weekly"] {
                if matches!(f.get(k), Some(Sql::Null)) {
                    f.remove(k);
                }
            }
        }
        "quotes" => {
            if insert {
                f.insert("code", Sql::Text(next_code(conn, "quotes", "Q")?));
            }
            for k in ["lang", "status"] {
                if matches!(f.get(k), Some(Sql::Null)) {
                    f.remove(k);
                }
            }
            if let Some(Sql::Text(s)) = f.get("items") {
                let v: Value = serde_json::from_str(s)?;
                f.insert("items", Sql::Text(crate::quotes::validate_items(&v)?.to_string()));
            }
        }
        "categories" => {
            if let Some(Sql::Text(s)) = f.get("template") {
                let v: Value = serde_json::from_str(s)?;
                f.insert("template", Sql::Text(validate_template(&v)?.to_string()));
            }
        }
        "services" => {
            if let Some(Sql::Text(s)) = f.get("addons") {
                let v: Value = serde_json::from_str(s)?;
                f.insert("addons", Sql::Text(crate::quotes::validate_addons(&v)?.to_string()));
            }
        }
        "members" => {
            if let Some(Sql::Text(s)) = f.get("weekday_hours") {
                let v: Value = serde_json::from_str(s)?;
                let ok = v.as_array().is_some_and(|a| a.len() == 7 && a.iter().all(|h| h.as_f64().is_some_and(|h| (0.0..=24.0).contains(&h))));
                if !ok {
                    return err("Las horas por día deben ser 7 valores entre 0 y 24 (lunes a domingo).");
                }
            }
            if matches!(f.get("is_owner"), Some(Sql::Null)) {
                f.remove("is_owner");
            }
        }
        "availability" => {
            if let (Some(s), Some(e)) = (text(f, old, "start_date"), text(f, old, "end_date")) {
                if e < s {
                    return err("La fecha final de la disponibilidad no puede ser anterior a la inicial.");
                }
            }
            if dec(f, old, "hours_per_day") > Decimal::from(24) {
                return err("No puede haber más de 24 horas por día.");
            }
        }
        "reminders" => {
            for k in ["done", "notified"] {
                if matches!(f.get(k), Some(Sql::Null)) {
                    f.remove(k);
                }
            }
        }
        "inbox" => {
            if let Some(Sql::Text(c)) = f.get("content") {
                let h = crate::ai::hash(&[c.trim()]);
                f.insert("content_hash", Sql::Text(h));
            }
            for k in ["status", "source"] {
                if matches!(f.get(k), Some(Sql::Null)) {
                    f.remove(k);
                }
            }
        }
        "tasks" => {
            if let (Some(Sql::Integer(dep)), Some(o)) = (f.get("depends_on"), old) {
                if Some(*dep) == o["id"].as_i64() {
                    return err("Una tarea no puede depender de sí misma.");
                }
            }
            if matches!(f.get("weight"), Some(Sql::Null)) {
                f.insert("weight", Sql::Text("1".into()));
            }
            if matches!(f.get("done"), Some(Sql::Null)) {
                f.remove("done");
            }
        }
        _ => {}
    }
    Ok(())
}

fn fill_rate(conn: &Connection, f: &mut Fields, old: Option<&Value>) -> R<()> {
    let has = matches!(f.get("fx_rate"), Some(Sql::Text(_))) || (old.is_some() && !f.contains_key("fx_rate"));
    if !has {
        f.insert("fx_rate", Sql::Text(rate_for_new_transaction(conn)?));
    }
    if let Some(Sql::Text(r)) = f.get("fx_rate") {
        if Decimal::from_str(r).map(|d| d <= Decimal::ZERO).unwrap_or(true) {
            return err("El tipo de cambio debe ser mayor que cero.");
        }
    }
    Ok(())
}

pub fn after_save(conn: &Connection, e: &Entity, id: i64, insert: bool) -> R<()> {
    match e.name {
        "commissions" if insert => {
            let (cat, n): (Option<i64>, i64) = conn.query_row(
                "SELECT category_id, (SELECT COUNT(*) FROM tasks WHERE commission_id = c.id) FROM commissions c WHERE id = ?",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            if let (Some(cat), 0) = (cat, n) {
                apply_template(conn, id, cat)?;
            }
        }
        "tasks" => {
            let cid: i64 = conn.query_row("SELECT commission_id FROM tasks WHERE id = ?", [id], |r| r.get(0))?;
            recompute_progress(conn, cid)?;
        }
        _ => {}
    }
    Ok(())
}

pub fn before_purge(conn: &Connection, e: &Entity, row: &Value) -> R<()> {
    if let Some(kind) = match e.name { "commissions" => Some("commission"), "members" => Some("member"), _ => None } {
        conn.execute("DELETE FROM images WHERE kind = ? AND ref_id = ?", rusqlite::params![kind, row["id"].as_i64().unwrap_or(0)])?;
    }
    if e.name == "commissions" {
        let id = row["id"].as_i64().unwrap_or(0);
        let n: i64 = conn.query_row(
            "SELECT (SELECT COUNT(*) FROM payments WHERE commission_id = ?1) + (SELECT COUNT(*) FROM refunds WHERE commission_id = ?1)",
            [id],
            |r| r.get(0),
        )?;
        if n > 0 {
            return err("Esta comisión tiene pagos o reembolsos registrados. Elimínalos definitivamente primero para conservar la integridad financiera.");
        }
        conn.execute("UPDATE quotes SET commission_id = NULL WHERE commission_id = ?", [id])?;
        conn.execute("UPDATE expenses SET commission_id = NULL WHERE commission_id = ?", [id])?;
        let paths: Vec<String> = {
            let mut st = conn.prepare("SELECT path FROM attachments WHERE commission_id = ?")?;
            let v = st.query_map([id], |r| r.get(0))?.collect::<Result<_, _>>()?;
            v
        };
        for p in paths {
            let _ = std::fs::remove_file(p);
        }
    }
    Ok(())
}

pub fn after_delete(conn: &Connection, e: &Entity, row: &Value) -> R<()> {
    match e.name {
        "tasks" => {
            if let Some(cid) = row["commission_id"].as_i64() {
                recompute_progress(conn, cid)?;
            }
        }
        "attachments" => {
            if let Some(p) = row["path"].as_str() {
                let _ = std::fs::remove_file(p);
            }
        }
        _ => {}
    }
    Ok(())
}

pub fn validate_template(v: &Value) -> R<Value> {
    let arr = v.as_array().ok_or("La plantilla debe ser una lista de tareas.")?;
    let mut out = Vec::new();
    for t in arr.iter().take(100) {
        let title = t.get("title").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).ok_or("Cada tarea de la plantilla necesita un título.")?;
        let num = |k: &str| -> R<Value> {
            match money::dec_value(t.get(k).unwrap_or(&Value::Null))? {
                Some(d) if d.is_sign_negative() => err("Las horas y pesos no pueden ser negativos."),
                Some(d) => Ok(json!(d.normalize().to_string())),
                None => Ok(Value::Null),
            }
        };
        let subs: Vec<String> = t
            .get("subtasks")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).take(50).collect())
            .unwrap_or_default();
        out.push(json!({ "title": title, "hours": num("hours")?, "weight": num("weight")?, "subtasks": subs }));
    }
    Ok(Value::Array(out))
}

pub fn apply_template(conn: &Connection, commission_id: i64, category_id: i64) -> R<()> {
    let tpl: Option<String> = conn.query_row("SELECT template FROM categories WHERE id = ?", [category_id], |r| r.get(0)).optional()?;
    let tpl: Value = serde_json::from_str(&tpl.unwrap_or_else(|| "[]".into())).unwrap_or(json!([]));
    let now = schema::now();
    for (i, t) in tpl.as_array().into_iter().flatten().enumerate() {
        let weight = t["weight"].as_str().unwrap_or("1").to_string();
        conn.execute(
            "INSERT INTO tasks (commission_id, title, hours, weight, sort, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
            params![commission_id, t["title"].as_str().unwrap_or("Tarea"), t["hours"].as_str(), weight, i as i64, now, now],
        )?;
        let parent = conn.last_insert_rowid();
        for (j, s) in t["subtasks"].as_array().into_iter().flatten().enumerate() {
            conn.execute(
                "INSERT INTO tasks (commission_id, parent_id, title, weight, sort, created_at, updated_at) VALUES (?, ?, ?, '1', ?, ?, ?)",
                params![commission_id, parent, s.as_str().unwrap_or(""), j as i64, now, now],
            )?;
        }
    }
    recompute_progress(conn, commission_id)
}

/// Progreso ponderado: cada tarea principal aporta su peso; si tiene subtareas, en proporción a las completadas.
pub fn progress_of(tasks: &[(i64, Option<i64>, Decimal, bool)]) -> Option<i64> {
    let tops: Vec<_> = tasks.iter().filter(|t| t.1.is_none()).collect();
    if tops.is_empty() {
        return None;
    }
    let (mut total, mut done) = (Decimal::ZERO, Decimal::ZERO);
    for t in tops {
        let w = if t.2 > Decimal::ZERO { t.2 } else { Decimal::ONE };
        let subs: Vec<_> = tasks.iter().filter(|s| s.1 == Some(t.0)).collect();
        let frac = if t.3 {
            Decimal::ONE
        } else if subs.is_empty() {
            Decimal::ZERO
        } else {
            Decimal::from(subs.iter().filter(|s| s.3).count()) / Decimal::from(subs.len())
        };
        total += w;
        done += w * frac;
    }
    let p = (done / total * Decimal::from(100)).round();
    Some(p.to_string().parse::<i64>().unwrap_or(0).clamp(0, 100))
}

pub fn recompute_progress(conn: &Connection, commission_id: i64) -> R<()> {
    let mut st = conn.prepare("SELECT id, parent_id, weight, done FROM tasks WHERE commission_id = ?")?;
    let tasks: Vec<(i64, Option<i64>, Decimal, bool)> = st
        .query_map([commission_id], |r| Ok((r.get(0)?, r.get(1)?, money::col(r.get(2)?), r.get::<_, i64>(3)? != 0)))?
        .collect::<Result<_, _>>()?;
    if let Some(p) = progress_of(&tasks) {
        conn.execute("UPDATE commissions SET progress = ? WHERE id = ?", params![p, commission_id])?;
    }
    Ok(())
}

pub fn worked_seconds(conn: &Connection, commission_id: i64) -> R<i64> {
    Ok(conn.query_row(
        "SELECT COALESCE(SUM(MAX(0, strftime('%s', COALESCE(ended_at, ?2)) - strftime('%s', started_at))), 0)
         FROM time_entries WHERE commission_id = ?1 AND deleted_at IS NULL",
        params![commission_id, schema::now()],
        |r| r.get(0),
    )?)
}

/// Datos derivados que la interfaz necesita junto a cada fila.
pub fn enrich(conn: &Connection, e: &Entity, rows: &mut [Value]) -> R<()> {
    for row in rows.iter_mut() {
        let id = row["id"].as_i64().unwrap_or(0);
        match e.name {
            "commissions" => {
                let client: Option<String> = match row["client_id"].as_i64() {
                    Some(c) => conn.query_row("SELECT name FROM clients WHERE id = ?", [c], |r| r.get(0)).optional()?,
                    None => None,
                };
                let cat: Option<(String, Option<String>, Option<String>)> = match row["category_id"].as_i64() {
                    Some(c) => conn.query_row("SELECT name, color, icon FROM categories WHERE id = ?", [c], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?,
                    None => None,
                };
                let (tasks_total, tasks_done): (i64, i64) = conn.query_row(
                    "SELECT COUNT(*), COALESCE(SUM(done), 0) FROM tasks WHERE commission_id = ? AND parent_id IS NULL",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )?;
                let fin = finance::commission_summary(conn, id)?;
                // Responsable: el de la comisión o, si no hay, quienes tienen asignadas sus tareas abiertas.
                let member: Option<String> = match row["member_id"].as_i64() {
                    Some(mid) => conn.query_row("SELECT name FROM members WHERE id = ?", [mid], |r| r.get(0)).optional()?,
                    None => conn
                        .query_row(
                            "SELECT GROUP_CONCAT(name, ' · ') FROM (SELECT DISTINCT m.name FROM tasks t JOIN members m ON m.id = t.member_id WHERE t.commission_id = ? AND t.done = 0)",
                            [id],
                            |r| r.get(0),
                        )
                        .optional()?
                        .flatten(),
                };
                let open_hours: f64 = conn.query_row(
                    "SELECT COALESCE(SUM(CAST(hours AS REAL)), 0) FROM tasks WHERE commission_id = ? AND done = 0 AND parent_id IS NULL",
                    [id],
                    |r| r.get(0),
                )?;
                // Estado declarado de producción ≠ avance de tareas: se señala, nunca se «arregla» marcando tareas solas.
                let declared_done = ["finished", "delivered"].contains(&row["status"].as_str().unwrap_or(""));
                let mismatch = declared_done && tasks_total > 0 && tasks_done < tasks_total;
                let m = row.as_object_mut().unwrap();
                m.insert("member_name".into(), json!(member));
                m.insert("open_hours".into(), json!((open_hours * 10.0).round() / 10.0));
                m.insert("progress_mismatch".into(), json!(mismatch));
                m.insert("client_name".into(), json!(client));
                m.insert("category_name".into(), json!(cat.as_ref().map(|c| &c.0)));
                m.insert("category_color".into(), json!(cat.as_ref().and_then(|c| c.1.clone())));
                m.insert("category_icon".into(), json!(cat.as_ref().and_then(|c| c.2.clone())));
                m.insert("worked_seconds".into(), json!(worked_seconds(conn, id)?));
                m.insert("tasks_total".into(), json!(tasks_total));
                m.insert("tasks_done".into(), json!(tasks_done));
                m.insert("fin".into(), serde_json::to_value(fin)?);
            }
            "clients" => {
                let stats = client_stats(conn, id)?;
                row.as_object_mut().unwrap().insert("stats".into(), stats);
            }
            "payments" | "refunds" | "time_entries" | "expenses" | "attachments" | "calendar_events" => {
                if let Some(c) = row["commission_id"].as_i64() {
                    let t: Option<(String, String)> =
                        conn.query_row("SELECT title, code FROM commissions WHERE id = ?", [c], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
                    let m = row.as_object_mut().unwrap();
                    m.insert("commission_title".into(), json!(t.as_ref().map(|t| &t.0)));
                    m.insert("commission_code".into(), json!(t.as_ref().map(|t| &t.1)));
                }
                if e.name == "time_entries" {
                    let secs = match (row["started_at"].as_str().and_then(schema::parse_dt), row["ended_at"].as_str().and_then(schema::parse_dt)) {
                        (Some(s), Some(en)) => (en - s).num_seconds(),
                        (Some(s), None) => (chrono::Local::now().naive_local() - s).num_seconds(),
                        _ => 0,
                    };
                    let task: Option<String> = match row["task_id"].as_i64() {
                        Some(t) => conn.query_row("SELECT title FROM tasks WHERE id = ?", [t], |r| r.get(0)).optional()?,
                        None => None,
                    };
                    let m = row.as_object_mut().unwrap();
                    m.insert("seconds".into(), json!(secs.max(0)));
                    m.insert("task_title".into(), json!(task));
                }
            }
            "quotes" => {
                let client: Option<String> = match row["client_id"].as_i64() {
                    Some(c) => conn.query_row("SELECT name FROM clients WHERE id = ?", [c], |r| r.get(0)).optional()?,
                    None => None,
                };
                let total = crate::quotes::items_total(&row["items"]);
                let m = row.as_object_mut().unwrap();
                m.insert("client_name".into(), json!(client));
                m.insert("total".into(), json!(money::s2(total)));
            }
            _ => {}
        }
    }
    Ok(())
}

pub fn client_stats(conn: &Connection, id: i64) -> R<Value> {
    let mut st = conn.prepare(
        "SELECT id, status, requested_at, currency FROM commissions WHERE client_id = ? AND deleted_at IS NULL ORDER BY requested_at",
    )?;
    let rows: Vec<(i64, String, Option<String>, String)> =
        st.query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<Result<_, _>>()?;
    let display = crate::settings::display_ccy(conn);
    let rate = crate::fx::effective(conn)?;
    let (mut paid, mut balance) = (Decimal::ZERO, Decimal::ZERO);
    let mut active = 0;
    for (cid, status, _, _) in &rows {
        let s = finance::commission_summary(conn, *cid)?;
        paid += finance::convert_hist(&s.paid_display_parts, display, rate)?;
        if let Some(r) = rate {
            balance += money::convert(s.balance, s.currency, display, r)?;
        } else if s.currency == display {
            balance += s.balance;
        }
        if !schema::DONE_STATUSES.contains(&status.as_str()) && status != "cancelled" {
            active += 1;
        }
    }
    let finished = rows.iter().filter(|r| schema::DONE_STATUSES.contains(&r.1.as_str())).count();
    // Última interacción: el mensaje más reciente del cliente en sus tickets de Discord, si los hay.
    let last_contact: Option<String> = conn
        .query_row("SELECT MAX(last_client_at) FROM discord_tickets WHERE client_id = ?", [id], |r| r.get(0))
        .ok()
        .flatten();
    let unverified: i64 = conn.query_row(
        "SELECT COUNT(*) FROM payments p JOIN commissions c ON c.id = p.commission_id WHERE c.client_id = ? AND p.confirmed = 0 AND p.deleted_at IS NULL AND c.deleted_at IS NULL",
        [id],
        |r| r.get(0),
    )?;
    let first = rows.iter().filter_map(|r| r.2.clone()).min();
    let last = rows.iter().filter_map(|r| r.2.clone()).max();
    let today = schema::today();
    let days_since = |d: &Option<String>| d.as_deref().and_then(schema::parse_date).map(|d| (today - d).num_days());
    let recent = rows
        .iter()
        .filter(|r| r.2.as_deref().and_then(schema::parse_date).is_some_and(|d| (today - d).num_days() <= 180))
        .count();
    let n = rows.len();
    let segment = if n == 0 {
        "nuevo"
    } else if days_since(&last).is_some_and(|d| d > 180) && active == 0 {
        "inactivo"
    } else if n >= 4 || recent >= 3 {
        "frecuente"
    } else if n >= 2 {
        "recurrente"
    } else {
        "nuevo"
    };
    Ok(json!({
        "commissions": n, "active": active, "finished": finished, "first_order": first, "last_order": last, "last_contact": last_contact, "unverified_payments": unverified,
        "total_paid": money::s2(paid), "balance": money::s2(balance), "currency": display.as_str(), "segment": segment,
    }))
}

fn norm_handle(s: &str) -> String {
    s.trim().trim_start_matches('@').to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Posibles clientes duplicados por nombre, Discord, correo o VGen normalizados.
pub fn find_duplicates(conn: &Connection, exclude: Option<i64>, name: &str, discord: &str, email: &str, vgen: &str) -> R<Vec<Value>> {
    let mut st = conn.prepare("SELECT id, name, discord, email, vgen FROM clients WHERE deleted_at IS NULL")?;
    let rows: Vec<(i64, String, Option<String>, Option<String>, Option<String>)> =
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?.collect::<Result<_, _>>()?;
    let (n, d, m, v) = (norm_handle(name), norm_handle(discord), email.trim().to_lowercase(), norm_handle(vgen));
    let mut out = Vec::new();
    for (id, cname, cd, cm, cv) in rows {
        if Some(id) == exclude {
            continue;
        }
        let mut why = Vec::new();
        let cn = norm_handle(&cname);
        if !n.is_empty() && (cn == n || cd.as_deref().map(norm_handle).as_deref() == Some(n.as_str())) {
            why.push("nombre");
        }
        if !d.is_empty() && (cd.as_deref().map(norm_handle).as_deref() == Some(d.as_str()) || cn == d) {
            why.push("Discord");
        }
        if !m.is_empty() && m.contains('@') && cm.as_deref().map(|x| x.trim().to_lowercase()).as_deref() == Some(m.as_str()) {
            why.push("correo");
        }
        if !v.is_empty() && cv.as_deref().map(norm_handle).as_deref() == Some(v.as_str()) {
            why.push("VGen");
        }
        if !why.is_empty() {
            out.push(json!({ "id": id, "name": cname, "reasons": why }));
        }
    }
    Ok(out)
}

/// Duplica una comisión con sus tareas (sin pagos, tiempo ni adjuntos).
pub fn duplicate_commission(conn: &Connection, id: i64) -> R<i64> {
    let e = schema::entity("commissions")?;
    let row = schema::get(conn, e, id)?.ok_or("La comisión no existe.")?;
    let mut data = serde_json::Map::new();
    for c in e.cols.iter().filter(|c| !matches!(c.name, "code" | "archived" | "progress" | "revisions_used" | "sort")) {
        data.insert(c.name.into(), row[c.name].clone());
    }
    data.insert("title".into(), json!(format!("{} (copia)", row["title"].as_str().unwrap_or(""))));
    data.insert("status".into(), json!("received"));
    data.insert("requested_at".into(), json!(schema::today().format("%Y-%m-%d").to_string()));
    let tx = conn.unchecked_transaction()?;
    // Evita que el guardado aplique la plantilla: se copian las tareas reales.
    let cat = data.remove("category_id");
    let new_id = schema::save(&tx, e, &data)?;
    if let Some(cat) = cat.filter(|c| !c.is_null()) {
        tx.execute("UPDATE commissions SET category_id = ? WHERE id = ?", params![cat.as_i64(), new_id])?;
    }
    let now = schema::now();
    let mut st = tx.prepare("SELECT id, parent_id, title, hours, weight, due_date, sort FROM tasks WHERE commission_id = ? ORDER BY parent_id IS NOT NULL, sort")?;
    let tasks: Vec<(i64, Option<i64>, String, Option<String>, String, Option<String>, i64)> =
        st.query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)))?.collect::<Result<_, _>>()?;
    drop(st);
    let mut map = std::collections::HashMap::new();
    for (tid, parent, title, hours, weight, due, sort) in tasks {
        let np = parent.and_then(|p| map.get(&p).copied());
        tx.execute(
            "INSERT INTO tasks (commission_id, parent_id, title, hours, weight, due_date, sort, created_at, updated_at) VALUES (?,?,?,?,?,?,?,?,?)",
            params![new_id, np, title, hours, weight, due, sort, now, now],
        )?;
        map.insert(tid, tx.last_insert_rowid());
    }
    recompute_progress(&tx, new_id)?;
    tx.commit()?;
    Ok(new_id)
}

pub fn ccy_of(s: &str) -> Ccy {
    Ccy::parse(s).unwrap_or(Ccy::USD)
}

// ---------- Datos iniciales ----------

fn tpl(tasks: &[&str]) -> Value {
    Value::Array(tasks.iter().map(|t| json!({ "title": t, "hours": null, "weight": "1", "subtasks": [] })).collect())
}

pub fn seed(conn: &Connection) -> R<()> {
    let n: i64 = conn.query_row("SELECT COUNT(*) FROM categories", [], |r| r.get(0))?;
    if n == 0 {
        let cats: &[(&str, &str, &str, &[&str])] = &[
            ("Lyric Video básico", "#3b82f6", "music", &["Recepción de materiales", "Análisis de audio y sincronía", "Diseño tipográfico", "Animación de letras", "Fondo y composición", "Render", "Revisiones", "Entrega final"]),
            ("Lyric Video avanzado", "#2563eb", "music", &["Recepción de materiales", "Análisis de audio", "Storyboard", "Preparación de ilustraciones", "Animación de letras", "Animación de cámara", "Efectos y partículas", "Composición", "Corrección de color", "Render", "Revisiones", "Entrega final"]),
            ("Music Video", "#f97316", "film", &["Recepción de materiales", "Análisis de audio", "Storyboard", "Preparación de ilustraciones", "Animación de personajes", "Animación de cámara", "Animación de letras", "Composición", "Corrección de color", "Render", "Revisiones", "Entrega final"]),
            ("Animación para VTubers", "#a855f7", "user", &["Recepción del modelo o ilustración", "Separación y preparación de capas", "Rigging", "Expresiones y físicas", "Animaciones", "Pruebas en software de VTubing", "Revisiones", "Entrega final"]),
            ("Animación de ilustraciones", "#ec4899", "layers", &["Recepción de materiales", "Separación de capas", "Planificación del movimiento", "Animación", "Efectos", "Render", "Revisiones", "Entrega final"]),
            ("Animación 2D", "#f59e0b", "pen", &["Brief y guion", "Storyboard", "Animatic", "Diseño de personajes y fondos", "Animación clave", "Intermedios y limpieza", "Color", "Composición", "Sonido", "Render", "Revisiones", "Entrega final"]),
            ("Animación 3D", "#06b6d4", "cube", &["Brief", "Storyboard", "Modelado de assets", "Rigging", "Layout de cámara", "Animación", "Iluminación y materiales", "Render", "Composición", "Revisiones", "Entrega final"]),
            ("Motion Graphics", "#0ea5e9", "sparkles", &["Brief", "Guion visual", "Styleframes", "Animación", "Sonido", "Render", "Revisiones", "Entrega final"]),
            ("Minecraft In-Game Animation", "#22c55e", "grid", &["Brief", "Preparación del mundo", "Skins y modelos", "Animación de personajes", "Cámaras", "Grabación o render", "Edición", "Revisiones", "Entrega final"]),
            ("Minecraft Cinematic", "#16a34a", "grid", &["Brief", "Storyboard", "Construcción del escenario", "Rig de personajes", "Animación", "Cámaras", "Iluminación y render", "Composición y color", "Sonido", "Revisiones", "Entrega final"]),
            ("Minecraft Trailer", "#15803d", "grid", &["Brief", "Guion y storyboard", "Escenarios", "Animación", "Cámaras", "Render", "Edición y ritmo", "Títulos y logotipos", "Sonido", "Revisiones", "Entrega final"]),
            ("Modelado 3D", "#14b8a6", "cube", &["Referencias", "Blockout", "Modelado", "Retopología", "UVs", "Texturizado", "Revisiones", "Exportación y entrega"]),
            ("Rigging", "#64748b", "bone", &["Revisión del modelo", "Esqueleto", "Pesos", "Controles", "Pruebas de deformación", "Revisiones", "Entrega final"]),
            ("FancyMenu Animation", "#eab308", "menu", &["Brief", "Diseño de la pantalla", "Preparación de assets", "Animación de fondo y elementos", "Exportación de frames", "Configuración en FancyMenu", "Pruebas en el juego", "Revisiones", "Entrega final"]),
            ("Edición de video", "#ef4444", "scissors", &["Recepción de material", "Selección y orden", "Corte", "Ritmo y transiciones", "Color", "Audio", "Títulos", "Render", "Revisiones", "Entrega final"]),
            ("Diseño gráfico", "#8b5cf6", "pen", &["Brief", "Bocetos", "Diseño", "Revisiones", "Exportación", "Entrega final"]),
            ("Otros", "#71717a", "dot", &["Recepción de materiales", "Producción", "Revisiones", "Entrega final"]),
        ];
        let now = schema::now();
        for (i, (name, color, icon, tasks)) in cats.iter().enumerate() {
            conn.execute(
                "INSERT INTO categories (name, color, icon, template, builtin, sort, created_at, updated_at) VALUES (?, ?, ?, ?, 1, ?, ?, ?)",
                params![name, color, icon, tpl(tasks).to_string(), i as i64, now, now],
            )?;
        }
    }
    let n: i64 = conn.query_row("SELECT COUNT(*) FROM fee_profiles", [], |r| r.get(0))?;
    if n == 0 {
        let now = schema::now();
        conn.execute(
            "INSERT INTO fee_profiles (name, method, pct, fixed_mxn, fixed_usd, intl_pct, fx_pct, vat_pct, source_url, source_date, notes, created_at, updated_at)
             VALUES ('PayPal México · estándar', 'paypal', '3.95', '4.00', '0.30', '0.50', '3.50', '16', 'https://www.paypal.com/mx/webapps/mpp/fees-merchant', '2026-10-13',
             'Comisión estándar por recibir transacciones comerciales nacionales: 3.95% + comisión fija según la divisa recibida. Internacional: +0.50%. Conversión de pagos recibidos en otra divisa: 3.50% sobre el tipo base. Todas las comisiones están sujetas a IVA (16%). Ajusta estos valores si tu cuenta tiene la comisión de negocio.', ?, ?)",
            params![now, now],
        )?;
    }
    for (k, v) in crate::settings::DEFAULTS {
        conn.execute("INSERT OR IGNORE INTO settings (key, value) VALUES (?, ?)", params![k, v])?;
    }
    seed_members(conn)?;
    seed_skills(conn)?;
    defaults_v6(conn)?;
    defaults_v7(conn)
}

/// Una sola vez: añade la regla ⬜ → Pausado al mapa de emojis de Discord de las instalaciones existentes.
fn defaults_v7(conn: &Connection) -> R<()> {
    use crate::settings;
    if settings::get(conn, "defaults_v7").is_some() {
        return Ok(());
    }
    if let Some(mut map) = settings::get(conn, "discord_status_map") {
        let mut rules = map["rules"].as_array().cloned().unwrap_or_default();
        if rules.len() < 12 && !rules.iter().any(|r| r["emoji"] == "⬜") {
            rules.push(json!({"emoji": "⬜", "status": "paused"}));
            map["rules"] = json!(rules);
            settings::set_internal(conn, "discord_status_map", &map)?;
        }
    }
    settings::set_internal(conn, "defaults_v7", &json!(true))
}

/// Una sola vez: límites iniciales de la cuota gratuita (5/min, 50/día), agrupación de Discord de 1 minuto y
/// exclusión de canales que no son tickets (paneles, reglas, logs). Solo cambia lo que seguía en el valor anterior.
fn defaults_v6(conn: &Connection) -> R<()> {
    use crate::settings;
    if settings::get(conn, "defaults_v6").is_some() {
        return Ok(());
    }
    let num = |k: &str| settings::get(conn, k).and_then(|v| v.as_f64());
    if num("ai_rpm") == Some(10.0) {
        settings::set_internal(conn, "ai_rpm", &json!(5))?;
    }
    if num("ai_rpd") == Some(200.0) {
        settings::set_internal(conn, "ai_rpd", &json!(50))?;
    }
    if num("discord_debounce_min") == Some(10.0) {
        settings::set_internal(conn, "discord_debounce_min", &json!(1))?;
    }
    if let Some(mut rules) = settings::get(conn, "discord_rules") {
        let mut ex: Vec<String> = rules["exclude"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
        for p in ["*abrir*", "*open-ticket*", "*crear-ticket*", "*create-ticket*", "*panel*", "*reglas*", "*rules*", "*logs*", "transcript*"] {
            if !ex.iter().any(|e| e == p) {
                ex.push(p.into());
            }
        }
        rules["exclude"] = json!(ex);
        settings::set_internal(conn, "discord_rules", &rules)?;
    }
    settings::set_internal(conn, "defaults_v6", &json!(true))
}

/// Especialidades iniciales del equipo de dos (una sola vez; después se editan en Configuración › Equipo).
pub const SKILLS_1: &[&str] = &["lyric video", "after effects", "motion graphics", "minecraft in-game", "fancymenu", "composición", "edición", "tráiler", "cinemática", "colaborativo"];
pub const SKILLS_2: &[&str] = &["blender", "modelado 3d", "animación 3d", "3d", "rigging", "escenarios", "assets", "tráiler", "cinemática", "colaborativo"];

fn seed_skills(conn: &Connection) -> R<()> {
    if crate::settings::get(conn, "team_skills_seeded").is_some() {
        return Ok(());
    }
    let mut st = conn.prepare("SELECT id FROM members WHERE deleted_at IS NULL ORDER BY is_owner DESC, id LIMIT 2")?;
    let ids: Vec<i64> = st.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
    for (id, skills) in ids.iter().zip([SKILLS_1, SKILLS_2]) {
        conn.execute("UPDATE members SET skills = ? WHERE id = ? AND skills = '[]'", params![json!(skills).to_string(), id])?;
    }
    crate::settings::set_internal(conn, "team_skills_seeded", &json!(true))
}

/// Equipo inicial a partir de los ajustes previos (v1): titular + integrantes; somos un equipo de dos por defecto.
fn seed_members(conn: &Connection) -> R<()> {
    let n: i64 = conn.query_row("SELECT COUNT(*) FROM members", [], |r| r.get(0))?;
    if n > 0 {
        return Ok(());
    }
    let s = |k: &str| crate::settings::get(conn, k);
    let owner = s("owner_name").and_then(|v| v.as_str().map(String::from)).filter(|x| !x.trim().is_empty()).unwrap_or_else(|| "Yo".into());
    let hours = s("work_hours").filter(|v| v.as_array().is_some_and(|a| a.len() == 7)).unwrap_or(json!([4, 4, 4, 4, 4, 0, 0]));
    let max = s("max_week_hours").and_then(|v| v.as_f64()).map(|h| h.to_string());
    let mut team: Vec<String> = s("team").and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
    if team.is_empty() {
        team.push("Compañero".into());
    }
    let now = schema::now();
    conn.execute(
        "INSERT INTO members (name, weekday_hours, max_week_hours, color, is_owner, created_at, updated_at) VALUES (?, ?, ?, '#2f6bff', 1, ?, ?)",
        params![owner, hours.to_string(), max, now, now],
    )?;
    for (i, t) in team.iter().enumerate() {
        conn.execute(
            "INSERT INTO members (name, weekday_hours, max_week_hours, color, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?)",
            params![t, hours.to_string(), max, ["#ff7a1a", "#2fbf71", "#9b7bff"][i % 3], now, now],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }
    #[test]
    fn weighted_progress() {
        assert_eq!(progress_of(&[]), None);
        // Dos tareas peso 1 y 3; la de peso 3 hecha → 75%.
        assert_eq!(progress_of(&[(1, None, d("1"), false), (2, None, d("3"), true)]), Some(75));
        // Tarea con 2 subtareas, una hecha → 50%.
        assert_eq!(progress_of(&[(1, None, d("1"), false), (2, Some(1), d("1"), true), (3, Some(1), d("1"), false)]), Some(50));
    }
}
