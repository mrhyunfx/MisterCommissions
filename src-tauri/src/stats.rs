//! Aprendizaje local: estadísticas del historial real (horas por categoría, por minuto de video, renders, revisiones,
//! duración inicio→entrega, rentabilidad, desvío estimado/real) para estimar proyectos nuevos. Sin modelo propio:
//! estos números se calculan en Rust y solo los relevantes se pasan a GLM como contexto.
use crate::error::*;
use crate::money::{self, Ccy};
use rusqlite::{params, Connection};
use rust_decimal::prelude::ToPrimitive;
use serde::Serialize;
use serde_json::{json, Value};

#[derive(Debug, Clone)]
pub struct Sample {
    pub category: Option<i64>,
    pub hours: f64,
    pub est: Option<f64>,
    pub video_seconds: Option<i64>,
    pub complexity: Option<String>,
    pub revisions: i64,
    pub render_hours: f64,
    pub days: Option<i64>,
    pub net_per_hour: Option<f64>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Estimate {
    pub hours: Option<f64>,
    pub low: Option<f64>,
    pub high: Option<f64>,
    pub samples: usize,
    pub provisional: bool,
    pub basis: String,
    pub render_hours: Option<f64>,
    pub avg_revisions: Option<f64>,
    pub avg_days: Option<f64>,
    /// Mediana real/estimado: >1 significa que se suele subestimar.
    pub overrun: Option<f64>,
}

fn pct(v: &mut [f64], p: f64) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    let i = ((v.len() - 1) as f64 * p).round() as usize;
    Some(v[i])
}
fn mean(v: &[f64]) -> Option<f64> {
    (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
}
fn r1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

const MIN_SAMPLES: usize = 3;

fn cx_factor(c: Option<&str>) -> f64 {
    match c {
        Some("low") => 0.8,
        Some("high") => 1.3,
        _ => 1.0,
    }
}

pub fn estimate_from(samples: &[Sample], category: Option<i64>, video_seconds: Option<i64>, complexity: Option<&str>, category_default: Option<f64>) -> Estimate {
    let same: Vec<&Sample> = samples.iter().filter(|s| category.is_some() && s.category == category).collect();
    let (pool, scope) = if same.len() >= MIN_SAMPLES { (same, "misma categoría") } else { (samples.iter().collect::<Vec<_>>(), "todo el historial") };
    let fx = cx_factor(complexity);
    let per_min: Vec<f64> = pool.iter().filter_map(|s| s.video_seconds.filter(|v| *v > 0).map(|v| s.hours / (v as f64 / 60.0))).collect();
    let mut hours: Vec<f64> = pool.iter().map(|s| s.hours / cx_factor(s.complexity.as_deref())).collect();
    let overrun = pct(&mut pool.iter().filter_map(|s| s.est.filter(|e| *e > 0.0).map(|e| s.hours / e)).collect::<Vec<_>>(), 0.5);
    let render = mean(&pool.iter().map(|s| s.render_hours).filter(|h| *h > 0.0).collect::<Vec<_>>());
    let revisions = mean(&pool.iter().map(|s| s.revisions as f64).collect::<Vec<_>>());
    let days = mean(&pool.iter().filter_map(|s| s.days.map(|d| d as f64)).collect::<Vec<_>>());
    let enough = pool.len() >= MIN_SAMPLES && (scope == "misma categoría" || category.is_none());
    let (h, lo, hi, basis) = match video_seconds {
        Some(v) if v > 0 && per_min.len() >= MIN_SAMPLES => {
            let mut pm = per_min.clone();
            let mins = v as f64 / 60.0;
            (pct(&mut pm, 0.5).map(|x| x * mins * fx), pct(&mut pm, 0.25).map(|x| x * mins * fx), pct(&mut pm, 0.75).map(|x| x * mins * fx),
                format!("{} proyectos ({scope}), horas por minuto de video", per_min.len()))
        }
        _ if !hours.is_empty() && pool.len() >= MIN_SAMPLES => (
            pct(&mut hours, 0.5).map(|x| x * fx),
            pct(&mut hours, 0.25).map(|x| x * fx),
            pct(&mut hours, 0.75).map(|x| x * fx),
            format!("{} proyectos ({scope})", pool.len()),
        ),
        _ => match category_default {
            Some(d) => (Some(d * fx), None, None, "horas estimadas de la categoría (sin historial suficiente)".into()),
            None => (None, None, None, "sin historial suficiente".into()),
        },
    };
    Estimate {
        hours: h.map(r1),
        low: lo.map(r1),
        high: hi.map(r1),
        samples: pool.len(),
        provisional: !enough || h.is_none(),
        basis,
        render_hours: render.map(r1),
        avg_revisions: revisions.map(r1),
        avg_days: days.map(r1),
        overrun: overrun.map(|o| (o * 100.0).round() / 100.0),
    }
}

/// Comisiones terminadas con tiempo registrado.
pub fn samples(conn: &Connection) -> R<Vec<Sample>> {
    let mut st = conn.prepare(
        "SELECT c.id, c.category_id, c.est_hours, c.video_seconds, c.complexity, c.revisions_used,
                CAST(julianday(COALESCE(c.updated_at, c.due_date)) - julianday(COALESCE(c.start_date, c.requested_at)) AS INTEGER),
                (SELECT COALESCE(SUM(strftime('%s', e.ended_at) - strftime('%s', e.started_at)), 0) FROM time_entries e
                   WHERE e.commission_id = c.id AND e.ended_at IS NOT NULL AND e.deleted_at IS NULL),
                (SELECT COALESCE(SUM(strftime('%s', e.ended_at) - strftime('%s', e.started_at)), 0) FROM time_entries e JOIN tasks t ON t.id = e.task_id
                   WHERE e.commission_id = c.id AND e.ended_at IS NOT NULL AND e.deleted_at IS NULL AND lower(t.title) LIKE '%render%')
         FROM commissions c WHERE c.deleted_at IS NULL AND c.status IN ('finished', 'delivered')",
    )?;
    type Row = (i64, Option<i64>, Option<String>, Option<i64>, Option<String>, i64, Option<i64>, i64, i64);
    let rows: Vec<Row> = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?)))?
        .collect::<Result<_, _>>()?;
    let rate = crate::fx::effective(conn)?;
    let mut out = Vec::new();
    for (id, cat, est, video, cx, rev, days, secs, render) in rows {
        if secs <= 0 {
            continue;
        }
        let hours = secs as f64 / 3600.0;
        let s = crate::finance::commission_summary(conn, id)?;
        let net = match rate {
            Some(r) => money::convert(s.net - s.refunded, s.currency, Ccy::MXN, r).ok(),
            None => (s.currency == Ccy::MXN).then_some(s.net - s.refunded),
        };
        out.push(Sample {
            category: cat,
            hours,
            est: est.and_then(|e| e.parse().ok()),
            video_seconds: video,
            complexity: cx,
            revisions: rev,
            render_hours: render as f64 / 3600.0,
            days: days.filter(|d| *d >= 0),
            net_per_hour: net.and_then(|n| n.to_f64()).map(|n| n / hours),
        });
    }
    Ok(out)
}

pub fn estimate(conn: &Connection, category: Option<i64>, video_seconds: Option<i64>, complexity: Option<&str>) -> R<Estimate> {
    let cat_default: Option<f64> = match category {
        Some(c) => conn
            .query_row("SELECT est_hours FROM categories WHERE id = ?", params![c], |r| r.get::<_, Option<String>>(0))
            .ok()
            .flatten()
            .and_then(|s| s.parse().ok()),
        None => None,
    };
    Ok(estimate_from(&samples(conn)?, category, video_seconds, complexity, cat_default))
}

/// Resumen del historial por categoría (para el agente y el panel).
pub fn history(conn: &Connection) -> R<Value> {
    let s = samples(conn)?;
    let mut cats: Vec<(i64, String)> = {
        let mut st = conn.prepare("SELECT id, name FROM categories WHERE deleted_at IS NULL")?;
        let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
        v
    };
    cats.retain(|(id, _)| s.iter().any(|x| x.category == Some(*id)));
    let per: Vec<Value> = cats
        .iter()
        .map(|(id, name)| {
            let v: Vec<&Sample> = s.iter().filter(|x| x.category == Some(*id)).collect();
            let mut h: Vec<f64> = v.iter().map(|x| x.hours).collect();
            json!({
                "category_id": id, "category": name, "projects": v.len(),
                "median_hours": pct(&mut h, 0.5).map(r1),
                "avg_revisions": mean(&v.iter().map(|x| x.revisions as f64).collect::<Vec<_>>()).map(r1),
                "avg_net_per_hour_mxn": mean(&v.iter().filter_map(|x| x.net_per_hour).collect::<Vec<_>>()).map(r1),
            })
        })
        .collect();
    Ok(json!({"finished_projects": s.len(), "by_category": per}))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn s(cat: i64, h: f64, est: Option<f64>, video: Option<i64>) -> Sample {
        Sample { category: Some(cat), hours: h, est, video_seconds: video, complexity: None, revisions: 2, render_hours: 1.0, days: Some(10), net_per_hour: Some(200.0) }
    }

    #[test]
    fn provisional_without_history() {
        let e = estimate_from(&[], Some(1), None, None, Some(12.0));
        assert!(e.provisional);
        assert_eq!(e.hours, Some(12.0));
        let e = estimate_from(&[], Some(1), None, None, None);
        assert_eq!((e.hours, e.provisional), (None, true));
    }

    #[test]
    fn learns_from_category_and_video_length() {
        let h = [s(1, 10.0, Some(8.0), Some(120)), s(1, 12.0, Some(10.0), Some(120)), s(1, 15.0, Some(10.0), Some(180)), s(2, 40.0, None, None)];
        let e = estimate_from(&h, Some(1), None, None, None);
        assert!(!e.provisional);
        assert_eq!((e.hours, e.samples), (Some(12.0), 3));
        assert_eq!(e.overrun, Some(1.25)); // se subestima ~25%
        // 3 min de video: medianas 5 h/min → 15 h
        let e = estimate_from(&h, Some(1), Some(180), None, None);
        assert_eq!(e.hours, Some(15.0));
        let e = estimate_from(&h, Some(1), Some(180), Some("high"), None);
        assert_eq!(e.hours, Some(19.5));
        // Otra categoría sin muestras suficientes → provisional con todo el historial.
        assert!(estimate_from(&h, Some(3), None, None, None).provisional);
    }
}
