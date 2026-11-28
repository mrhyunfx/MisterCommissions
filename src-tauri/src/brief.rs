//! Datos del resumen diario y semanal, calculados en Rust a partir del planificador y la base de datos.
//! GLM solo los redacta; si no hay IA, la interfaz los muestra tal cual.
use crate::error::*;
use crate::{finance, production, schema, settings, tools};
use chrono::{Duration, NaiveDate};
use rusqlite::{params, Connection};
use serde_json::{json, Value};

fn label(code: &str) -> &'static str {
    schema::STATUS.iter().find(|s| s.0 == code).map(|s| s.1).unwrap_or("")
}

/// Problemas que requieren atención (pagos, materiales, respuestas, retrasos, datos faltantes).
pub fn problems(conn: &Connection, plan: &production::Plan, today: NaiveDate) -> R<Vec<Value>> {
    let mut out = Vec::new();
    let mut st = conn.prepare(
        "SELECT c.id, c.title, c.status, c.due_date, c.materials, c.awaiting_client, c.pending_info, c.deposit, c.est_hours, cl.name
         FROM commissions c LEFT JOIN clients cl ON cl.id = c.client_id
         WHERE c.deleted_at IS NULL AND c.archived = 0 AND c.status NOT IN ('finished','delivered','cancelled')",
    )?;
    type Row = (i64, String, String, Option<String>, String, i64, String, Option<String>, Option<String>, Option<String>);
    let rows: Vec<Row> = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?, r.get(9)?)))?
        .collect::<Result<_, _>>()?;
    for (id, title, status, due, materials, awaiting, pending, deposit, est, client) in rows {
        let p = |kind: &str, sev: &str, msg: String| json!({"kind": kind, "severity": sev, "commission_id": id, "title": title, "message": msg});
        if let Some(d) = due.as_deref().and_then(schema::parse_date) {
            if d < today {
                out.push(p("overdue", "high", format!("«{title}» debía entregarse el {d}.")));
            }
        }
        if let Some(c) = plan.commissions.iter().find(|c| c.id == id) {
            if c.late && due.as_deref().and_then(schema::parse_date).is_some_and(|d| d >= today) {
                out.push(p("late_risk", "high", format!("«{title}» no llega con la carga actual (proyección {}).", c.projected_finish.map(|d| d.to_string()).unwrap_or_else(|| "sin capacidad".into()))));
            }
        }
        if materials == "missing" || materials == "partial" {
            out.push(p("materials", "medium", format!("Faltan materiales del cliente para «{title}».")));
        }
        if awaiting != 0 {
            out.push(p("awaiting_client", "medium", format!("Esperando respuesta de {} sobre «{title}».", client.clone().unwrap_or_else(|| "el cliente".into()))));
        }
        let fin = finance::commission_summary(conn, id)?;
        let started = ["queued", "in_progress", "in_review", "changes_requested"].contains(&status.as_str());
        if deposit.is_some() && fin.paid.is_zero() && started {
            out.push(p("unpaid_deposit", "high", format!("«{title}» está en producción sin anticipo cobrado.")));
        }
        if !fin.unconfirmed.is_zero() {
            out.push(p("unverified_payment", "medium", format!("Verifica el pago declarado de {} {} en «{title}».", crate::money::s2(fin.unconfirmed), fin.currency.as_str())));
        }
        if est.is_none() && !plan.tasks.iter().any(|t| t.commission_id == id && t.hours > 0.0) {
            out.push(p("no_estimate", "low", format!("«{title}» no tiene horas estimadas; la planificación es incompleta.")));
        }
        let pend: Vec<String> = serde_json::from_str(&pending).unwrap_or_default();
        if !pend.is_empty() {
            out.push(p("pending_info", "low", format!("Pedir a {}: {}.", client.unwrap_or_else(|| "el cliente".into()), pend.join(", "))));
        }
        if due.is_none() && status != "paused" {
            out.push(p("no_due_date", "low", format!("«{title}» no tiene fecha de entrega.")));
        }
    }
    let sev = |v: &Value| match v["severity"].as_str() {
        Some("high") => 0,
        Some("medium") => 1,
        _ => 2,
    };
    out.sort_by_key(sev);
    Ok(out)
}

fn reminders_due(conn: &Connection, until: &str) -> R<Vec<Value>> {
    let mut st = conn.prepare("SELECT id, title, due_at, commission_id FROM reminders WHERE deleted_at IS NULL AND done = 0 AND due_at <= ? ORDER BY due_at LIMIT 20")?;
    let v = st
        .query_map([until], |r| Ok(json!({"id": r.get::<_, i64>(0)?, "title": r.get::<_, String>(1)?, "due_at": r.get::<_, String>(2)?, "commission_id": r.get::<_, Option<i64>>(3)?})))?
        .collect::<Result<_, _>>()?;
    Ok(v)
}

pub fn daily(conn: &Connection, today: NaiveDate) -> R<Value> {
    let (plan, _) = production::plan(conn, today)?;
    let dash = finance::dashboard(conn, settings::display_ccy(conn), "month", today)?;
    let probs = problems(conn, &plan, today)?;
    let members: Vec<Value> = plan
        .members
        .iter()
        .map(|m| {
            json!({"id": m.id, "name": m.name, "available_hours_today": m.today_capacity, "tasks_today": m.today,
                "next_action": m.today.first().map(|t| format!("{} · {}", t.commission, t.title))})
        })
        .collect();
    let upcoming: Vec<Value> = plan
        .commissions
        .iter()
        .filter(|c| c.due.is_some_and(|d| d <= today + Duration::days(10)))
        .map(|c| json!({"id": c.id, "title": c.title, "due": c.due, "remaining_hours": c.remaining_hours, "projected_finish": c.projected_finish, "late": c.late}))
        .collect();
    let ask: Vec<Value> = probs.iter().filter(|p| p["kind"] == "pending_info").map(|p| json!({"commission_id": p["commission_id"], "message": p["message"]})).collect();
    let pend = tools::pending_payments(conn)?;
    let top = plan.members.iter().flat_map(|m| m.today.iter().map(move |t| (m.name.clone(), t))).next();
    let next = match (probs.first().filter(|p| p["severity"] == "high"), top) {
        (Some(p), _) => p["message"].as_str().map(String::from),
        (None, Some((who, t))) => Some(format!("{who}: {} — {} ({} h)", t.commission, t.title, t.hours)),
        _ => None,
    };
    Ok(json!({
        "date": today, "members": members, "next_action": next, "upcoming": upcoming,
        "problems": probs, "ask_clients": ask,
        "reminders": reminders_due(conn, &format!("{}T23:59:59", today))?,
        "finance": {"currency": dash["currency"], "month_net": dash["income"]["month"]["net"], "year_net": dash["income"]["year"]["net"],
            "to_collect": pend["total_to_collect"], "unverified": pend["of_which_client_says_paid_unverified"]},
        "counts": dash["counts"],
    }))
}

pub fn weekly(conn: &Connection, today: NaiveDate) -> R<Value> {
    let ws = finance::week_start(today);
    let (plan, _) = production::plan(conn, today)?;
    let mut st = conn.prepare(
        "SELECT DISTINCT c.id, c.title FROM commissions c JOIN activity_log a ON a.entity = 'commissions' AND a.entity_id = c.id
         WHERE a.at >= ?1 AND c.status IN ('finished','delivered') AND c.deleted_at IS NULL",
    )?;
    let done: Vec<Value> = st.query_map([format!("{ws}T00:00:00")], |r| Ok(json!({"id": r.get::<_, i64>(0)?, "title": r.get::<_, String>(1)?})))?.collect::<Result<_, _>>()?;
    let mut st = conn.prepare(
        "SELECT COALESCE(NULLIF(TRIM(member), ''), '—'), SUM(MAX(0, strftime('%s', COALESCE(ended_at, ?2)) - strftime('%s', started_at)))
         FROM time_entries WHERE deleted_at IS NULL AND started_at >= ?1 GROUP BY 1",
    )?;
    let hours: Vec<Value> = st
        .query_map(params![format!("{ws}T00:00:00"), schema::now()], |r| Ok(json!({"member": r.get::<_, String>(0)?, "hours": (r.get::<_, i64>(1)? as f64 / 360.0).round() / 10.0})))?
        .collect::<Result<_, _>>()?;
    let stats = finance::stats(conn, ws, today, settings::display_ccy(conn), "day")?;
    let open: Vec<&production::CommissionPlan> = plan.commissions.iter().collect();
    let avg_progress: f64 = {
        let mut st = conn.prepare("SELECT AVG(progress) FROM commissions WHERE deleted_at IS NULL AND archived = 0 AND status NOT IN ('finished','delivered','cancelled')")?;
        st.query_row([], |r| r.get::<_, Option<f64>>(0))?.unwrap_or(0.0)
    };
    let free_2w: f64 = plan.members.iter().map(|m| m.weeks.iter().take(2).map(|(p, c)| (c - p).max(0.0)).sum::<f64>()).sum();
    Ok(json!({
        "week_start": ws, "completed": done, "open_projects": open.len(), "avg_progress": avg_progress.round(),
        "late": open.iter().filter(|c| c.late).map(|c| &c.title).collect::<Vec<_>>(),
        "hours_by_member": hours, "income": {"currency": stats["currency"], "gross": stats["gross"], "net": stats["net"]},
        "pending_payments": tools::pending_payments(conn)?,
        "upcoming": plan.commissions.iter().filter(|c| c.due.is_some_and(|d| d <= today + Duration::days(14))).map(|c| json!({"title": c.title, "due": c.due, "late": c.late})).collect::<Vec<_>>(),
        "capacity_free_hours_next_2_weeks": (free_2w * 10.0).round() / 10.0,
        "status_labels": open.iter().filter_map(|c| conn.query_row("SELECT status FROM commissions WHERE id = ?", [c.id], |r| r.get::<_, String>(0)).ok().map(|s| json!({"title": c.title, "status": label(&s)}))).collect::<Vec<_>>(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn daily_and_weekly_on_real_data() {
        let c = crate::db::open_memory().unwrap();
        crate::fx::record(&c, rust_decimal::Decimal::from(20), "manual", None, "2026-11-01").unwrap();
        let today = schema::today();
        let due = (today + Duration::days(2)).to_string();
        let o = tools::execute(&c, "create_commission", &json!({"title": "Urgente", "due_date": due, "est_hours": 40, "deposit": "50", "status": "in_progress", "pending_info": ["letra"], "materials": "missing"})).unwrap();
        let id = o.result["commission_id"].as_i64().unwrap();
        let d = daily(&c, today).unwrap();
        let kinds: Vec<&str> = d["problems"].as_array().unwrap().iter().filter(|p| p["commission_id"] == id).filter_map(|p| p["kind"].as_str()).collect();
        for k in ["late_risk", "materials", "unpaid_deposit", "pending_info"] {
            assert!(kinds.contains(&k), "falta {k} en {kinds:?}");
        }
        assert!(d["next_action"].is_string());
        assert_eq!(d["members"].as_array().unwrap().len(), 2, "equipo de dos por defecto");
        let w = weekly(&c, today).unwrap();
        assert_eq!(w["open_projects"], 1);
    }
}
