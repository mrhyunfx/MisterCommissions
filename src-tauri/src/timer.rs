//! Control de tiempo: temporizador persistente (una sesión abierta sobrevive a un cierre inesperado),
//! sesiones manuales, solapamientos e informes. Sin capturas ni vigilancia: solo lo que registras.
use crate::error::*;
use crate::money::{self, Ccy};
use crate::schema;
use chrono::NaiveDateTime;
use rusqlite::{params, Connection};
use rust_decimal::Decimal;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

pub fn running(conn: &Connection) -> R<Vec<Value>> {
    let e = schema::entity("time_entries")?;
    let mut q = schema::ListQuery::default();
    q.filters.insert("ended_at".into(), Value::Null);
    let (mut rows, _) = schema::list(conn, e, &q)?;
    crate::domain::enrich(conn, e, &mut rows)?;
    Ok(rows)
}

fn member_key(m: Option<&str>) -> String {
    m.map(str::trim).filter(|s| !s.is_empty()).unwrap_or("").to_string()
}

pub fn start(conn: &Connection, commission_id: i64, task_id: Option<i64>, member: Option<String>) -> R<i64> {
    let key = member_key(member.as_deref());
    for r in running(conn)? {
        if member_key(r["member"].as_str()) == key {
            return err(format!("Ya hay un temporizador activo en «{}». Detenlo antes de iniciar otro.", r["commission_title"].as_str().unwrap_or("otra comisión")));
        }
    }
    let mut m = Map::new();
    m.insert("commission_id".into(), json!(commission_id));
    m.insert("task_id".into(), json!(task_id));
    m.insert("member".into(), json!(member));
    m.insert("started_at".into(), json!(schema::now()));
    schema::save(conn, schema::entity("time_entries")?, &m)
}

pub fn stop(conn: &Connection, id: i64, at: Option<String>) -> R<()> {
    let end = at.unwrap_or_else(schema::now);
    let mut m = Map::new();
    m.insert("id".into(), json!(id));
    m.insert("ended_at".into(), json!(end));
    schema::save(conn, schema::entity("time_entries")?, &m)?;
    Ok(())
}

pub fn overlaps_between(a: (NaiveDateTime, NaiveDateTime), b: (NaiveDateTime, NaiveDateTime)) -> bool {
    a.0 < b.1 && b.0 < a.1
}

/// Sesiones del mismo integrante que se solapan con [start, end).
pub fn overlaps(conn: &Connection, member: Option<&str>, start: &str, end: Option<&str>, exclude: Option<i64>) -> R<Vec<Value>> {
    let s = schema::parse_dt(start).ok_or("Inicio inválido")?;
    let now = chrono::Local::now().naive_local();
    let e = end.and_then(schema::parse_dt).unwrap_or(now);
    let key = member_key(member);
    let mut st = conn.prepare(
        "SELECT t.id, t.member, t.started_at, t.ended_at, c.title FROM time_entries t JOIN commissions c ON c.id = t.commission_id
         WHERE t.deleted_at IS NULL AND t.started_at < ?",
    )?;
    let rows: Vec<(i64, Option<String>, String, Option<String>, String)> =
        st.query_map([schema::fmt_dt(e)], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?.collect::<Result<_, _>>()?;
    Ok(rows
        .into_iter()
        .filter(|r| Some(r.0) != exclude && member_key(r.1.as_deref()) == key)
        .filter_map(|r| {
            let rs = schema::parse_dt(&r.2)?;
            let re = r.3.as_deref().and_then(schema::parse_dt).unwrap_or(now);
            overlaps_between((s, e), (rs, re)).then(|| json!({"id": r.0, "commission": r.4, "started_at": r.2, "ended_at": r.3}))
        })
        .collect())
}

/// Informe de horas por comisión e integrante, estimado vs. real y ganancia efectiva por hora.
pub fn report(conn: &Connection, from: &str, to: &str, display: Ccy) -> R<Value> {
    let rate = crate::fx::effective(conn)?;
    let now = schema::now();
    let mut st = conn.prepare(
        "SELECT t.commission_id, COALESCE(NULLIF(TRIM(t.member), ''), ?3) AS m,
                SUM(MAX(0, strftime('%s', COALESCE(t.ended_at, ?4)) - strftime('%s', t.started_at)))
         FROM time_entries t WHERE t.deleted_at IS NULL AND t.started_at >= ?1 AND t.started_at <= ?2
         GROUP BY t.commission_id, m",
    )?;
    let owner = crate::settings::get_str(conn, "owner_name").filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "Yo".into());
    let rows: Vec<(i64, String, i64)> = st
        .query_map(params![format!("{from}T00:00:00"), format!("{to}T23:59:59"), owner, now], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<_, _>>()?;
    let mut by_c: BTreeMap<i64, Vec<(String, i64)>> = BTreeMap::new();
    for (c, m, s) in rows {
        by_c.entry(c).or_default().push((m, s));
    }
    let mut members: BTreeMap<String, (i64, Decimal)> = BTreeMap::new();
    let mut out = Vec::new();
    for (cid, parts) in by_c {
        let (title, est): (String, Option<String>) = conn.query_row("SELECT title, est_hours FROM commissions WHERE id = ?", [cid], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let total_all = crate::domain::worked_seconds(conn, cid)?;
        let s = crate::finance::commission_summary(conn, cid)?;
        let net_display = match rate {
            Some(r) => money::convert(s.net - s.refunded, s.currency, display, r)?,
            None if s.currency == display => s.net - s.refunded,
            None => Decimal::ZERO,
        };
        let range_secs: i64 = parts.iter().map(|p| p.1).sum();
        let hourly = if total_all > 0 { money::s2(net_display * Decimal::from(3600) / Decimal::from(total_all)) } else { "0.00".into() };
        let mut split = Vec::new();
        for (m, secs) in &parts {
            // Reparto de lo cobrado proporcional a las horas totales de cada integrante en la comisión.
            let share = if total_all > 0 { net_display * Decimal::from(*secs) / Decimal::from(total_all) } else { Decimal::ZERO };
            let e = members.entry(m.clone()).or_default();
            e.0 += secs;
            e.1 += share;
            split.push(json!({"member": m, "seconds": secs, "share": money::s2(share)}));
        }
        out.push(json!({
            "commission_id": cid, "title": title, "seconds": range_secs, "total_seconds": total_all,
            "est_hours": est, "net": money::s2(net_display), "hourly": hourly, "members": split,
        }));
    }
    let total: i64 = members.values().map(|m| m.0).sum();
    Ok(json!({
        "currency": display.as_str(), "total_seconds": total, "commissions": out,
        "members": members.into_iter().map(|(k, (s, sh))| json!({"member": k, "seconds": s, "share": money::s2(sh)})).collect::<Vec<_>>(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn overlap_rules() {
        let t = |s: &str| schema::parse_dt(s).unwrap();
        assert!(overlaps_between((t("2026-01-01T10:00"), t("2026-01-01T12:00")), (t("2026-01-01T11:00"), t("2026-01-01T13:00"))));
        // Contiguas no se solapan.
        assert!(!overlaps_between((t("2026-01-01T10:00"), t("2026-01-01T12:00")), (t("2026-01-01T12:00"), t("2026-01-01T13:00"))));
    }
}
