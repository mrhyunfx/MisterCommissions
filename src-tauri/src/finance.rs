//! Estado financiero (independiente del estado de producción), ingresos y estadísticas.
//! Cada transacción se convierte con SU tipo de cambio histórico; nunca con el actual.
use crate::error::*;
use crate::money::{self, Ccy};
use crate::schema;
use chrono::{Datelike, Duration, NaiveDate};
use rusqlite::{params, Connection};
use rust_decimal::Decimal;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::str::FromStr;

#[derive(Debug, Clone)]
pub struct Pay {
    pub kind: String,
    pub gross: Decimal,
    pub net: Decimal,
    pub ccy: Ccy,
    pub fx: Option<Decimal>,
    pub confirmed: bool,
}

#[derive(Debug, Clone)]
pub struct Refund {
    pub amount: Decimal,
    pub ccy: Ccy,
    pub fx: Option<Decimal>,
}

#[derive(Debug, Serialize, Clone)]
pub struct Summary {
    pub price: Option<Decimal>,
    pub currency: Ccy,
    /// Bruto confirmado, en la moneda de la comisión.
    pub paid: Decimal,
    pub net: Decimal,
    pub fees: Decimal,
    pub refunded: Decimal,
    pub balance: Decimal,
    /// Pagos registrados pero aún no confirmados (estimados).
    pub unconfirmed: Decimal,
    pub status: &'static str,
    pub status_label: &'static str,
    #[serde(skip)]
    pub paid_display_parts: Vec<(Decimal, Ccy, Option<Decimal>)>,
}

pub const FIN_STATUS: &[(&str, &str)] = &[
    ("no_record", "Sin pagos registrados"),
    ("unverified", "Pago sin verificar"),
    ("unpaid", "Sin pagar"),
    ("deposit", "Anticipo recibido"),
    ("partial", "Pago parcial"),
    ("paid", "Pagado completamente"),
    ("partial_refund", "Reembolso parcial"),
    ("refunded", "Reembolsado"),
];

fn label(code: &str) -> &'static str {
    FIN_STATUS.iter().find(|(k, _)| *k == code).map(|x| x.1).unwrap_or("")
}

fn to_ccy(amount: Decimal, from: Ccy, to: Ccy, fx: Option<Decimal>) -> R<Decimal> {
    if from == to {
        return Ok(amount);
    }
    match fx {
        Some(r) => money::convert(amount, from, to, r),
        None => err("Falta el tipo de cambio de una transacción en otra moneda."),
    }
}

pub fn summarize(price: Option<Decimal>, ccy: Ccy, cancelled: bool, pays: &[Pay], refunds: &[Refund]) -> R<Summary> {
    let (mut paid, mut net, mut unconfirmed, mut refunded) = (Decimal::ZERO, Decimal::ZERO, Decimal::ZERO, Decimal::ZERO);
    let mut parts = Vec::new();
    let mut confirmed_kinds = Vec::new();
    for p in pays {
        let g = to_ccy(p.gross, p.ccy, ccy, p.fx)?;
        if p.confirmed {
            paid += g;
            net += to_ccy(p.net, p.ccy, ccy, p.fx)?;
            parts.push((p.gross, p.ccy, p.fx));
            confirmed_kinds.push(p.kind.as_str());
        } else {
            unconfirmed += g;
        }
    }
    for r in refunds {
        refunded += to_ccy(r.amount, r.ccy, ccy, r.fx)?;
        parts.push((-r.amount, r.ccy, r.fx));
    }
    let (paid, net, refunded, unconfirmed) = (money::round2(paid), money::round2(net), money::round2(refunded), money::round2(unconfirmed));
    let price_v = price.unwrap_or(Decimal::ZERO);
    let status = if refunded > Decimal::ZERO && refunded >= paid {
        "refunded"
    } else if refunded > Decimal::ZERO {
        "partial_refund"
    } else if paid > Decimal::ZERO && price_v > Decimal::ZERO && paid >= price_v {
        "paid"
    } else if paid > Decimal::ZERO {
        if confirmed_kinds.iter().all(|k| *k == "deposit") { "deposit" } else { "partial" }
    } else if unconfirmed > Decimal::ZERO {
        // El cliente dice haber pagado, pero nadie lo ha verificado: no es «sin pagar» ni «pagado».
        "unverified"
    } else if pays.is_empty() && refunds.is_empty() {
        // Ausencia de información ≠ impago.
        "no_record"
    } else {
        "unpaid"
    };
    let balance = if cancelled || status == "refunded" { Decimal::ZERO } else { (price_v - (paid - refunded)).max(Decimal::ZERO) };
    Ok(Summary {
        price,
        currency: ccy,
        paid,
        net,
        fees: money::round2(paid - net),
        refunded,
        balance: money::round2(balance),
        unconfirmed,
        status,
        status_label: label(status),
        paid_display_parts: parts,
    })
}

/// Suma partes (cantidad, moneda, tipo histórico) en la moneda de visualización.
pub fn convert_hist(parts: &[(Decimal, Ccy, Option<Decimal>)], to: Ccy, fallback: Option<Decimal>) -> R<Decimal> {
    let mut s = Decimal::ZERO;
    for (a, c, fx) in parts {
        if *c == to {
            s += *a;
        } else if let Some(r) = fx.or(fallback) {
            s += money::convert(*a, *c, to, r)?;
        }
    }
    Ok(money::round2(s))
}

fn opt_dec(s: Option<String>) -> Option<Decimal> {
    s.and_then(|s| Decimal::from_str(&s).ok())
}

pub fn load_pays(conn: &Connection, commission_id: i64) -> R<(Vec<Pay>, Vec<Refund>)> {
    let mut st = conn.prepare("SELECT kind, gross, net, currency, fx_rate, confirmed FROM payments WHERE commission_id = ? AND deleted_at IS NULL")?;
    let pays = st
        .query_map([commission_id], |r| {
            Ok(Pay {
                kind: r.get(0)?,
                gross: money::col(r.get(1)?),
                net: money::col(r.get(2)?),
                ccy: crate::domain::ccy_of(&r.get::<_, String>(3)?),
                fx: opt_dec(r.get(4)?),
                confirmed: r.get::<_, i64>(5)? != 0,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut st = conn.prepare("SELECT amount, currency, fx_rate FROM refunds WHERE commission_id = ? AND deleted_at IS NULL")?;
    let refunds = st
        .query_map([commission_id], |r| Ok(Refund { amount: money::col(r.get(0)?), ccy: crate::domain::ccy_of(&r.get::<_, String>(1)?), fx: opt_dec(r.get(2)?) }))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok((pays, refunds))
}

pub fn commission_summary(conn: &Connection, id: i64) -> R<Summary> {
    let (price, ccy, status): (Option<String>, String, String) =
        conn.query_row("SELECT price, currency, status FROM commissions WHERE id = ?", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    let (pays, refunds) = load_pays(conn, id)?;
    summarize(opt_dec(price), crate::domain::ccy_of(&ccy), status == "cancelled", &pays, &refunds)
}

// ---------- Agregados por periodo ----------

#[derive(Debug, Clone)]
pub struct Tx {
    pub date: NaiveDate,
    pub gross: Decimal,
    pub net: Decimal,
    pub ccy: Ccy,
    pub fx: Option<Decimal>,
    pub method: String,
    pub category: Option<String>,
}

pub fn load_txs(conn: &Connection, from: NaiveDate, to: NaiveDate, confirmed: bool) -> R<Vec<Tx>> {
    let mut st = conn.prepare(
        "SELECT p.date, p.gross, p.net, p.currency, p.fx_rate, p.method, cat.name FROM payments p
         JOIN commissions c ON c.id = p.commission_id LEFT JOIN categories cat ON cat.id = c.category_id
         WHERE p.deleted_at IS NULL AND p.confirmed = ? AND p.date >= ? AND p.date <= ?",
    )?;
    let v = st
        .query_map(params![confirmed as i64, from.to_string(), to.to_string()], |r| {
            Ok(Tx {
                date: schema::parse_date(&r.get::<_, String>(0)?).unwrap_or(from),
                gross: money::col(r.get(1)?),
                net: money::col(r.get(2)?),
                ccy: crate::domain::ccy_of(&r.get::<_, String>(3)?),
                fx: opt_dec(r.get(4)?),
                method: r.get(5)?,
                category: r.get(6)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(v)
}

fn load_simple(conn: &Connection, table: &str, from: NaiveDate, to: NaiveDate) -> R<Vec<(NaiveDate, Decimal, Ccy, Option<Decimal>)>> {
    let mut st = conn.prepare(&format!(
        "SELECT date, amount, currency, fx_rate FROM {table} WHERE deleted_at IS NULL AND date >= ? AND date <= ?"
    ))?;
    let v = st
        .query_map(params![from.to_string(), to.to_string()], |r| {
            Ok((
                schema::parse_date(&r.get::<_, String>(0)?).unwrap_or(from),
                money::col(r.get(1)?),
                crate::domain::ccy_of(&r.get::<_, String>(2)?),
                opt_dec(r.get(3)?),
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(v)
}

fn conv(a: Decimal, c: Ccy, to: Ccy, fx: Option<Decimal>, fallback: Option<Decimal>) -> R<Decimal> {
    if c == to {
        return Ok(a);
    }
    match fx.or(fallback) {
        Some(r) => money::convert(a, c, to, r),
        None => Ok(Decimal::ZERO),
    }
}

pub fn week_start(d: NaiveDate) -> NaiveDate {
    d - Duration::days(d.weekday().num_days_from_monday() as i64)
}

/// Clave de agrupación de una fecha según el periodo.
pub fn bucket(d: NaiveDate, period: &str) -> String {
    match period {
        "day" => d.to_string(),
        "week" => week_start(d).to_string(),
        "year" => d.format("%Y").to_string(),
        _ => d.format("%Y-%m").to_string(),
    }
}

pub fn buckets(today: NaiveDate, period: &str) -> Vec<String> {
    match period {
        "day" => (0..30).rev().map(|i| (today - Duration::days(i)).to_string()).collect(),
        "week" => (0..12).rev().map(|i| week_start(today - Duration::weeks(i)).to_string()).collect(),
        "year" => (0..5).rev().map(|i| (today.year() - i).to_string()).collect(),
        _ => (0..12)
            .rev()
            .map(|i| {
                let m0 = today.year() * 12 + today.month0() as i32 - i;
                format!("{:04}-{:02}", m0.div_euclid(12), m0.rem_euclid(12) + 1)
            })
            .collect(),
    }
}

pub fn period_start(today: NaiveDate, period: &str) -> NaiveDate {
    match period {
        "day" => today - Duration::days(29),
        "week" => week_start(today) - Duration::weeks(11),
        "year" => NaiveDate::from_ymd_opt(today.year() - 4, 1, 1).unwrap(),
        _ => {
            let m0 = today.year() * 12 + today.month0() as i32 - 11;
            NaiveDate::from_ymd_opt(m0.div_euclid(12), (m0.rem_euclid(12) + 1) as u32, 1).unwrap()
        }
    }
}

/// Totales e histograma de ingresos (convertidos con su tipo histórico) en `[from, to]`.
pub fn stats(conn: &Connection, from: NaiveDate, to: NaiveDate, display: Ccy, period: &str) -> R<Value> {
    let fallback = crate::fx::effective(conn)?;
    let txs = load_txs(conn, from, to, true)?;
    let est = load_txs(conn, from, to, false)?;
    let refunds = load_simple(conn, "refunds", from, to)?;
    let expenses = load_simple(conn, "expenses", from, to)?;
    let (mut gross, mut net, mut refunded, mut spent, mut estimated) = (Decimal::ZERO, Decimal::ZERO, Decimal::ZERO, Decimal::ZERO, Decimal::ZERO);
    let mut by_method: BTreeMap<String, Decimal> = BTreeMap::new();
    let mut by_cat: BTreeMap<String, Decimal> = BTreeMap::new();
    let mut series: BTreeMap<String, (Decimal, Decimal)> = BTreeMap::new();
    for t in &txs {
        let g = conv(t.gross, t.ccy, display, t.fx, fallback)?;
        let n = conv(t.net, t.ccy, display, t.fx, fallback)?;
        gross += g;
        net += n;
        *by_method.entry(t.method.clone()).or_default() += n;
        *by_cat.entry(t.category.clone().unwrap_or_else(|| "Sin categoría".into())).or_default() += n;
        let e = series.entry(bucket(t.date, period)).or_default();
        e.0 += g;
        e.1 += n;
    }
    for t in &est {
        estimated += conv(t.gross, t.ccy, display, t.fx, fallback)?;
    }
    for (d, a, c, fx) in &refunds {
        let v = conv(*a, *c, display, *fx, fallback)?;
        refunded += v;
        series.entry(bucket(*d, period)).or_default().1 -= v;
    }
    for (_, a, c, fx) in &expenses {
        spent += conv(*a, *c, display, *fx, fallback)?;
    }
    let s2 = money::s2;
    Ok(json!({
        "currency": display.as_str(),
        "gross": s2(gross), "net": s2(net), "fees": s2(gross - net), "refunds": s2(refunded), "expenses": s2(spent),
        "profit": s2(net - refunded - spent), "estimated_unconfirmed": s2(estimated), "payments": txs.len(),
        "by_method": by_method.into_iter().map(|(k, v)| json!({"key": k, "value": s2(v)})).collect::<Vec<_>>(),
        "by_category": by_cat.into_iter().map(|(k, v)| json!({"key": k, "value": s2(v)})).collect::<Vec<_>>(),
        "series": series.into_iter().map(|(k, (g, n))| json!({"key": k, "gross": s2(g), "net": s2(n)})).collect::<Vec<_>>(),
    }))
}

/// Ingresos netos (menos reembolsos) entre dos fechas, para las tarjetas del dashboard.
fn net_between(conn: &Connection, from: NaiveDate, to: NaiveDate, display: Ccy, fallback: Option<Decimal>) -> R<(Decimal, Decimal)> {
    let mut g = Decimal::ZERO;
    let mut n = Decimal::ZERO;
    for t in load_txs(conn, from, to, true)? {
        g += conv(t.gross, t.ccy, display, t.fx, fallback)?;
        n += conv(t.net, t.ccy, display, t.fx, fallback)?;
    }
    for (_, a, c, fx) in load_simple(conn, "refunds", from, to)? {
        n -= conv(a, c, display, fx, fallback)?;
    }
    Ok((money::round2(g), money::round2(n)))
}

pub fn dashboard(conn: &Connection, display: Ccy, period: &str, today: NaiveDate) -> R<Value> {
    let fallback = crate::fx::effective(conn)?;
    let mut st = conn.prepare(
        "SELECT c.id, c.title, c.status, c.due_date, c.client_id, cl.name, c.price, c.currency, c.progress, c.est_hours
         FROM commissions c LEFT JOIN clients cl ON cl.id = c.client_id WHERE c.deleted_at IS NULL AND c.archived = 0",
    )?;
    type Row = (i64, String, String, Option<String>, Option<i64>, Option<String>, Option<String>, String, i64, Option<String>);
    let rows: Vec<Row> = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?, r.get(9)?)))?
        .collect::<Result<_, _>>()?;
    let is = |s: &str, set: &[&str]| set.contains(&s);
    let mut counts = BTreeMap::<&str, i64>::new();
    let mut upcoming = Vec::new();
    let mut overdue = Vec::new();
    let mut clients = std::collections::HashSet::new();
    let (mut pending_collect, mut projected) = (Decimal::ZERO, Decimal::ZERO);
    for r in &rows {
        let status = r.2.as_str();
        let group = if is(status, schema::ACTIVE_STATUSES) {
            "active"
        } else if is(status, schema::PENDING_STATUSES) {
            "pending"
        } else if is(status, schema::DONE_STATUSES) {
            "finished"
        } else {
            status
        };
        *counts.entry(group).or_default() += 1;
        let open = group == "active" || group == "pending" || status == "paused";
        if open {
            if let Some(c) = r.4 {
                clients.insert(c);
            }
            if let Some(due) = r.3.as_deref().and_then(schema::parse_date) {
                let item = json!({"id": r.0, "title": r.1, "due_date": r.3, "client": r.5, "status": status, "progress": r.8, "days": (due - today).num_days()});
                if due < today {
                    overdue.push(item);
                } else if due <= today + Duration::days(14) {
                    upcoming.push(item);
                }
            }
        }
        if status != "cancelled" {
            let s = commission_summary(conn, r.0)?;
            let ccy = s.currency;
            let bal = s.balance;
            if let Some(rate) = fallback {
                pending_collect += money::convert(bal, ccy, display, rate)?;
                if open {
                    projected += money::convert(s.price.unwrap_or_default(), ccy, display, rate)?;
                }
            } else if ccy == display {
                pending_collect += bal;
                if open {
                    projected += s.price.unwrap_or_default();
                }
            }
        }
    }
    upcoming.sort_by_key(|v| v["days"].as_i64());
    overdue.sort_by_key(|v| v["days"].as_i64());
    let ys = NaiveDate::from_ymd_opt(today.year(), 1, 1).unwrap();
    let ms = NaiveDate::from_ymd_opt(today.year(), today.month(), 1).unwrap();
    let ws = week_start(today);
    let (dg, dn) = net_between(conn, today, today, display, fallback)?;
    let (wg, wn) = net_between(conn, ws, today, display, fallback)?;
    let (mg, mn) = net_between(conn, ms, today, display, fallback)?;
    let (yg, yn) = net_between(conn, ys, today, display, fallback)?;
    let secs = |from: NaiveDate| -> R<i64> {
        Ok(conn.query_row(
            "SELECT COALESCE(SUM(MAX(0, strftime('%s', COALESCE(ended_at, ?2)) - strftime('%s', started_at))), 0) FROM time_entries
             WHERE deleted_at IS NULL AND started_at >= ?1",
            params![format!("{from}T00:00:00"), schema::now()],
            |r| r.get(0),
        )?)
    };
    let chart = stats(conn, period_start(today, period), today, display, period)?;
    let s2 = money::s2;
    Ok(json!({
        "currency": display.as_str(),
        "rate": fallback.map(|r| r.normalize().to_string()),
        "counts": counts,
        "upcoming": upcoming, "overdue": overdue, "active_clients": clients.len(),
        "income": {
            "day": {"gross": s2(dg), "net": s2(dn)}, "week": {"gross": s2(wg), "net": s2(wn)},
            "month": {"gross": s2(mg), "net": s2(mn)}, "year": {"gross": s2(yg), "net": s2(yn)},
        },
        "pending_collect": s2(pending_collect), "projected_open": s2(projected),
        "hours": {"week": secs(ws)? as f64 / 3600.0, "month": secs(ms)? as f64 / 3600.0},
        "chart": { "period": period, "keys": buckets(today, period), "series": chart["series"].clone(), "net": chart["net"].clone(), "fees": chart["fees"].clone() },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }
    fn pay(kind: &str, g: &str, n: &str, ccy: Ccy, fx: Option<&str>, confirmed: bool) -> Pay {
        Pay { kind: kind.into(), gross: d(g), net: d(n), ccy, fx: fx.map(d), confirmed }
    }

    #[test]
    fn statuses_and_balance() {
        let s = summarize(Some(d("200")), Ccy::USD, false, &[], &[]).unwrap();
        assert_eq!((s.status, s.balance), ("no_record", d("200")));

        let s = summarize(Some(d("200")), Ccy::USD, false, &[pay("deposit", "100", "94.49", Ccy::USD, None, true)], &[]).unwrap();
        assert_eq!((s.status, s.balance, s.fees), ("deposit", d("100"), d("5.51")));

        let ps = [pay("deposit", "100", "95", Ccy::USD, None, true), pay("payment", "50", "47", Ccy::USD, None, true)];
        let s = summarize(Some(d("200")), Ccy::USD, false, &ps, &[]).unwrap();
        assert_eq!((s.status, s.balance), ("partial", d("50")));

        let ps = [pay("deposit", "100", "95", Ccy::USD, None, true), pay("final", "100", "95", Ccy::USD, None, true)];
        let s = summarize(Some(d("200")), Ccy::USD, false, &ps, &[]).unwrap();
        assert_eq!((s.status, s.balance), ("paid", d("0")));

        let s = summarize(Some(d("200")), Ccy::USD, false, &ps, &[Refund { amount: d("50"), ccy: Ccy::USD, fx: None }]).unwrap();
        assert_eq!((s.status, s.balance), ("partial_refund", d("50")));

        let s = summarize(Some(d("200")), Ccy::USD, true, &ps, &[Refund { amount: d("200"), ccy: Ccy::USD, fx: None }]).unwrap();
        assert_eq!((s.status, s.balance), ("refunded", d("0")));
    }

    #[test]
    fn unconfirmed_is_not_received() {
        let s = summarize(Some(d("100")), Ccy::USD, false, &[pay("payment", "100", "95", Ccy::USD, None, false)], &[]).unwrap();
        assert_eq!((s.status, s.paid, s.unconfirmed, s.balance), ("unverified", d("0"), d("100"), d("100")));
    }

    #[test]
    fn mixed_currency_uses_historic_rate() {
        // Comisión de 100 USD pagada con 1000 MXN a 20 MXN/USD = 50 USD.
        let s = summarize(Some(d("100")), Ccy::USD, false, &[pay("deposit", "1000", "950", Ccy::MXN, Some("20"), true)], &[]).unwrap();
        assert_eq!((s.paid, s.balance), (d("50"), d("50")));
        // Mostrado en MXN con su tipo histórico, aunque el tipo actual sea otro.
        assert_eq!(convert_hist(&s.paid_display_parts, Ccy::MXN, Some(d("17"))).unwrap(), d("1000"));
        assert_eq!(convert_hist(&s.paid_display_parts, Ccy::USD, Some(d("17"))).unwrap(), d("50"));
        assert!(summarize(Some(d("1")), Ccy::USD, false, &[pay("deposit", "10", "9", Ccy::MXN, None, true)], &[]).is_err());
    }

    #[test]
    fn period_buckets() {
        let t = NaiveDate::from_ymd_opt(2026, 3, 15).unwrap();
        let m = buckets(t, "month");
        assert_eq!((m.len(), m[0].as_str(), m[11].as_str()), (12, "2025-04", "2026-03"));
        assert_eq!(period_start(t, "month"), NaiveDate::from_ymd_opt(2025, 4, 1).unwrap());
        assert_eq!(bucket(NaiveDate::from_ymd_opt(2026, 3, 18).unwrap(), "week"), "2026-03-16");
        assert_eq!(buckets(t, "day").len(), 30);
    }
}
