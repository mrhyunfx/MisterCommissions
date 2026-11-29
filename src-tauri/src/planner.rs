//! Planificación de capacidad: reparte las horas restantes de cada comisión sobre tus horarios laborales,
//! descansos y bloqueos. Solo PROYECTA: nunca modifica fechas acordadas con clientes.
use crate::error::*;
use crate::schema;
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime};
use rusqlite::Connection;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct Job {
    pub id: i64,
    pub title: String,
    pub remaining: f64,
    pub due: Option<NaiveDate>,
    pub priority: u8,
    pub start: Option<NaiveDate>,
}

#[derive(Debug, Clone, Default)]
pub struct Capacity {
    /// Horas por día de la semana (lunes = 0).
    pub weekday: [f64; 7],
    pub max_week: f64,
    /// Horas bloqueadas por fecha (f64::INFINITY = día completo).
    pub blocked: HashMap<NaiveDate, f64>,
}

impl Capacity {
    pub fn day(&self, d: NaiveDate) -> f64 {
        let base = self.weekday[d.weekday().num_days_from_monday() as usize];
        (base - self.blocked.get(&d).copied().unwrap_or(0.0)).max(0.0)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct JobPlan {
    pub id: i64,
    pub title: String,
    pub remaining_hours: f64,
    pub projected_finish: Option<NaiveDate>,
    pub due: Option<NaiveDate>,
    pub late: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Plan {
    pub jobs: Vec<JobPlan>,
    pub next_free: Option<NaiveDate>,
    pub total_remaining: f64,
    pub weekly_capacity: f64,
}

const EPS: f64 = 1e-6;
pub const HORIZON: i64 = 730;

fn order(jobs: &mut [Job]) {
    jobs.sort_by(|a, b| {
        (a.due.is_none(), a.due, a.priority, a.id).cmp(&(b.due.is_none(), b.due, b.priority, b.id))
    });
}

/// Programa por fecha de entrega más próxima (y prioridad), respetando el tope semanal.
pub fn schedule(jobs: &[Job], cap: &Capacity, today: NaiveDate) -> Plan {
    let mut q: Vec<Job> = jobs.to_vec();
    order(&mut q);
    let mut left: Vec<f64> = q.iter().map(|j| j.remaining.max(0.0)).collect();
    let mut finish: Vec<Option<NaiveDate>> = left.iter().map(|l| if *l <= EPS { Some(today) } else { None }).collect();
    let mut next_free = None;
    let mut week_used = 0.0;
    for i in 0..HORIZON {
        let d = today + Duration::days(i);
        if d.weekday().num_days_from_monday() == 0 {
            week_used = 0.0;
        }
        let mut avail = cap.day(d).min((cap.max_week - week_used).max(0.0));
        let day_total = avail;
        for (k, j) in q.iter().enumerate() {
            if avail <= EPS {
                break;
            }
            if left[k] <= EPS || j.start.is_some_and(|s| s > d) {
                continue;
            }
            let take = left[k].min(avail);
            left[k] -= take;
            avail -= take;
            week_used += take;
            if left[k] <= EPS {
                finish[k] = Some(d);
            }
        }
        if next_free.is_none() && day_total > EPS && avail >= 1.0_f64.min(day_total) - EPS {
            next_free = Some(d);
        }
        if next_free.is_some() && left.iter().all(|l| *l <= EPS) {
            break;
        }
    }
    let jobs = q
        .iter()
        .enumerate()
        .map(|(k, j)| JobPlan {
            id: j.id,
            title: j.title.clone(),
            remaining_hours: (j.remaining.max(0.0) * 10.0).round() / 10.0,
            projected_finish: finish[k],
            due: j.due,
            late: match (j.due, finish[k]) {
                (Some(due), Some(f)) => f > due,
                (Some(_), None) => true,
                _ => false,
            },
        })
        .collect();
    let weekly = cap.weekday.iter().sum::<f64>().min(cap.max_week);
    Plan { jobs, next_free, total_remaining: q.iter().map(|j| j.remaining.max(0.0)).sum(), weekly_capacity: weekly }
}

#[derive(Debug, Serialize)]
pub struct Acceptance {
    pub feasible: bool,
    pub projected_finish: Option<NaiveDate>,
    pub newly_late: Vec<JobPlan>,
    pub message: String,
}

/// ¿Puedo aceptar un trabajo de `hours` horas para `due`? Simula sin cambiar nada.
pub fn can_accept(jobs: &[Job], cap: &Capacity, today: NaiveDate, hours: f64, due: Option<NaiveDate>, priority: u8) -> Acceptance {
    let before = schedule(jobs, cap, today);
    let mut with = jobs.to_vec();
    with.push(Job { id: -1, title: "Nueva comisión".into(), remaining: hours, due, priority, start: None });
    let after = schedule(&with, cap, today);
    let new = after.jobs.iter().find(|j| j.id == -1).cloned();
    let was_late: std::collections::HashSet<i64> = before.jobs.iter().filter(|j| j.late).map(|j| j.id).collect();
    let newly_late: Vec<JobPlan> = after.jobs.iter().filter(|j| j.id != -1 && j.late && !was_late.contains(&j.id)).cloned().collect();
    let finish = new.as_ref().and_then(|j| j.projected_finish);
    let on_time = match (due, finish) {
        (Some(d), Some(f)) => f <= d,
        (None, Some(_)) => true,
        _ => false,
    };
    let feasible = on_time && newly_late.is_empty();
    let message = match (feasible, finish) {
        (true, Some(f)) => format!("Sí: terminarías aproximadamente el {f} sin retrasar otras entregas."),
        (false, Some(f)) if !newly_late.is_empty() => format!("Terminarías el {f}, pero retrasaría {} entrega(s) existentes.", newly_late.len()),
        (false, Some(f)) => format!("No llegas: con tu carga actual terminarías el {f}."),
        _ => "No hay capacidad suficiente en los próximos dos años con tu horario actual.".into(),
    };
    Acceptance { feasible, projected_finish: finish, newly_late, message }
}

// ---------- Carga desde la base de datos ----------

#[derive(Debug, Clone)]
pub struct Event {
    pub id: i64,
    pub title: String,
    pub kind: String,
    pub start: NaiveDateTime,
    pub end: Option<NaiveDateTime>,
    pub all_day: bool,
    pub weekly: bool,
    pub until: Option<NaiveDate>,
    pub commission_id: Option<i64>,
}

pub const BLOCKING: &[&str] = &["block", "rest", "university", "personal"];

pub fn load_events(conn: &Connection) -> R<Vec<Event>> {
    let mut st = conn.prepare(
        "SELECT id, title, kind, start_at, end_at, all_day, repeat_weekly, repeat_until, commission_id FROM calendar_events WHERE deleted_at IS NULL",
    )?;
    let v = st
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, i64>(5)?,
                r.get::<_, i64>(6)?,
                r.get::<_, Option<String>>(7)?,
                r.get::<_, Option<i64>>(8)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(v.into_iter()
        .filter_map(|(id, title, kind, s, e, ad, w, u, c)| {
            Some(Event {
                id,
                title,
                kind,
                start: schema::parse_dt(&s)?,
                end: e.as_deref().and_then(schema::parse_dt),
                all_day: ad != 0,
                weekly: w != 0,
                until: u.as_deref().and_then(schema::parse_date),
                commission_id: c,
            })
        })
        .collect())
}

/// Ocurrencias (inicio, fin) de un evento entre dos fechas.
pub fn occurrences(e: &Event, from: NaiveDate, to: NaiveDate) -> Vec<(NaiveDateTime, NaiveDateTime)> {
    let len = e.end.map(|en| en - e.start).unwrap_or(if e.all_day { Duration::zero() } else { Duration::hours(1) });
    let mut out = Vec::new();
    let mut s = e.start;
    let limit = e.until.unwrap_or(to).min(to);
    loop {
        if s.date() > limit {
            break;
        }
        if (s + len).date() >= from {
            out.push((s, s + len));
        }
        if !e.weekly {
            break;
        }
        s += Duration::weeks(1);
        if out.len() > 2000 {
            break;
        }
    }
    out
}

pub fn capacity(conn: &Connection, today: NaiveDate) -> R<Capacity> {
    // Capacidad del equipo completo (suma de integrantes); sin integrantes, el horario de los ajustes.
    let members = crate::production::load_members(conn)?;
    let mut weekday = [0.0; 7];
    let max_week = if members.is_empty() {
        let wh = crate::settings::get(conn, "work_hours").and_then(|v| v.as_array().cloned()).unwrap_or_default();
        for (i, h) in wh.iter().take(7).enumerate() {
            weekday[i] = h.as_f64().unwrap_or(0.0);
        }
        crate::settings::get(conn, "max_week_hours").and_then(|v| v.as_f64()).unwrap_or(40.0)
    } else {
        for m in &members {
            for (i, h) in m.weekday.iter().enumerate() {
                weekday[i] += h;
            }
        }
        members.iter().map(|m| m.max_week).sum()
    };
    let mut blocked = HashMap::new();
    let to = today + Duration::days(HORIZON);
    for e in load_events(conn)?.iter().filter(|e| BLOCKING.contains(&e.kind.as_str())) {
        for (s, en) in occurrences(e, today, to) {
            if e.all_day {
                let mut d = s.date();
                while d <= en.date() {
                    blocked.insert(d, f64::INFINITY);
                    d += Duration::days(1);
                }
            } else {
                let h = (en - s).num_minutes() as f64 / 60.0;
                *blocked.entry(s.date()).or_insert(0.0) += h;
            }
        }
    }
    Ok(Capacity { weekday, max_week, blocked })
}

fn prio(s: &str) -> u8 {
    match s {
        "urgent" => 0,
        "high" => 1,
        "normal" => 2,
        _ => 3,
    }
}

/// Comisiones abiertas con sus horas restantes (estimado − trabajado).
pub fn load_jobs(conn: &Connection) -> R<Vec<Job>> {
    let mut st = conn.prepare(
        "SELECT c.id, c.title, COALESCE(c.est_hours, cat.est_hours), c.due_date, c.priority, c.start_date, c.status
         FROM commissions c LEFT JOIN categories cat ON cat.id = c.category_id
         WHERE c.deleted_at IS NULL AND c.archived = 0 AND c.status NOT IN ('finished','delivered','cancelled','paused')",
    )?;
    let rows: Vec<(i64, String, Option<String>, Option<String>, String, Option<String>, String)> =
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)))?.collect::<Result<_, _>>()?;
    let mut jobs = Vec::new();
    for (id, title, est, due, p, start, _) in rows {
        let est: f64 = est.and_then(|s| s.parse().ok()).unwrap_or(0.0);
        let worked = crate::domain::worked_seconds(conn, id)? as f64 / 3600.0;
        jobs.push(Job {
            id,
            title,
            remaining: (est - worked).max(0.0),
            due: due.as_deref().and_then(schema::parse_date),
            priority: prio(&p),
            start: start.as_deref().and_then(schema::parse_date),
        });
    }
    Ok(jobs)
}

pub fn overview(conn: &Connection, today: NaiveDate) -> R<Value> {
    let cap = capacity(conn, today)?;
    let jobs = load_jobs(conn)?;
    let plan = schedule(&jobs, &cap, today);
    let missing_estimate: Vec<Value> = jobs.iter().filter(|j| j.remaining <= EPS).map(|j| json!({"id": j.id, "title": j.title})).collect();
    let weeks = if plan.weekly_capacity > 0.0 { plan.total_remaining / plan.weekly_capacity } else { f64::INFINITY };
    // Carga de esta semana: horas planificadas frente a capacidad.
    Ok(json!({
        "plan": plan,
        "weeks_of_work": if weeks.is_finite() { Some((weeks * 10.0).round() / 10.0) } else { None },
        "missing_estimate": missing_estimate,
        "conflicts": conflicts(conn, today, &cap)?,
    }))
}

/// Entregas en días bloqueados y varias entregas el mismo día.
pub fn conflicts(conn: &Connection, today: NaiveDate, cap: &Capacity) -> R<Vec<Value>> {
    let mut st = conn.prepare(
        "SELECT id, title, due_date FROM commissions WHERE deleted_at IS NULL AND archived = 0 AND due_date >= ?
         AND status NOT IN ('finished','delivered','cancelled')",
    )?;
    let rows: Vec<(i64, String, String)> = st.query_map([today.to_string()], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?;
    let mut out = Vec::new();
    let mut by_day: HashMap<String, Vec<&str>> = HashMap::new();
    for (id, title, due) in &rows {
        by_day.entry(due.clone()).or_default().push(title);
        if let Some(d) = schema::parse_date(due) {
            if cap.blocked.get(&d).is_some_and(|h| h.is_infinite()) {
                out.push(json!({"kind": "blocked_day", "date": due, "commission_id": id, "message": format!("«{title}» se entrega en un día bloqueado o de descanso.")}));
            }
        }
    }
    let mut days: Vec<_> = by_day.into_iter().filter(|(_, v)| v.len() > 1).collect();
    days.sort();
    for (d, v) in days {
        out.push(json!({"kind": "same_day", "date": d, "message": format!("{} entregas el mismo día: {}.", v.len(), v.join(", "))}));
    }
    Ok(out)
}

/// Elementos de calendario en un rango: entregas, inicios, eventos (con repeticiones) y barras Gantt.
pub fn calendar(conn: &Connection, from: NaiveDate, to: NaiveDate) -> R<Value> {
    let mut items = Vec::new();
    let mut st = conn.prepare(
        "SELECT c.id, c.title, c.start_date, c.due_date, c.status, cat.color, c.progress FROM commissions c
         LEFT JOIN categories cat ON cat.id = c.category_id
         WHERE c.deleted_at IS NULL AND c.archived = 0 AND (c.due_date BETWEEN ?1 AND ?2 OR c.start_date BETWEEN ?1 AND ?2
           OR (c.start_date <= ?2 AND c.due_date >= ?1))",
    )?;
    let rows: Vec<(i64, String, Option<String>, Option<String>, String, Option<String>, i64)> = st
        .query_map([from.to_string(), to.to_string()], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)))?
        .collect::<Result<_, _>>()?;
    let today = schema::today();
    let plan = schedule(&load_jobs(conn)?, &capacity(conn, today)?, today);
    let mut gantt = Vec::new();
    for (id, title, start, due, status, color, progress) in &rows {
        let inr = |d: &Option<String>| d.as_deref().and_then(schema::parse_date).is_some_and(|d| d >= from && d <= to);
        if inr(due) {
            items.push(json!({"type": "due", "date": due, "title": title, "commission_id": id, "status": status, "color": color}));
        }
        if inr(start) {
            items.push(json!({"type": "start", "date": start, "title": title, "commission_id": id, "status": status, "color": color}));
        }
        let p = plan.jobs.iter().find(|j| j.id == *id);
        gantt.push(json!({"id": id, "title": title, "start": start, "due": due, "status": status, "color": color, "progress": progress,
            "projected_finish": p.and_then(|p| p.projected_finish), "late": p.is_some_and(|p| p.late)}));
    }
    // Plan de producción por integrante (determinista): una entrada por día de trabajo de cada tarea, con su color.
    // Las comisiones sin entrega confirmada muestran su fin previsto como fecha interna, nunca como compromiso.
    let (pp, _) = crate::production::plan(conn, today)?;
    let mut st = conn.prepare("SELECT id, name, color FROM members WHERE deleted_at IS NULL")?;
    let members: std::collections::HashMap<i64, (String, Option<String>)> =
        st.query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?.collect::<Result<_, _>>()?;
    for t in &pp.tasks {
        let (Some(s), Some(f)) = (t.start, t.finish) else { continue };
        let mut d = s.max(from);
        let m = t.member_id.and_then(|id| members.get(&id));
        while d <= f.min(to) {
            items.push(json!({"type": "work", "date": d, "title": t.title, "commission": t.commission, "commission_id": t.commission_id, "task_id": t.id,
                "hours": t.hours, "member": m.map(|m| m.0.clone()), "color": m.and_then(|m| m.1.clone()), "first_day": d == s}));
            d += chrono::Duration::days(1);
        }
    }
    for c in pp.commissions.iter().filter(|c| c.due.is_none()) {
        if let Some(p) = c.projected_finish.filter(|p| *p >= from && *p <= to) {
            items.push(json!({"type": "projected", "date": p, "title": c.title, "commission_id": c.id}));
        }
    }
    for e in load_events(conn)? {
        for (s, en) in occurrences(&e, from, to) {
            items.push(json!({"type": "event", "event_id": e.id, "kind": e.kind, "title": e.title, "start": schema::fmt_dt(s), "end": schema::fmt_dt(en),
                "date": s.date().to_string(), "all_day": e.all_day, "commission_id": e.commission_id, "recurring": e.weekly}));
        }
    }
    // Recordatorios y tareas con fecha límite propia.
    let range = [from.to_string(), to.to_string()];
    let mut st = conn.prepare(
        "SELECT id, title, due_at, commission_id, member_id, done FROM reminders WHERE deleted_at IS NULL AND substr(due_at, 1, 10) BETWEEN ?1 AND ?2",
    )?;
    for r in st.query_map(range.clone(), |r| {
        let at: String = r.get(2)?;
        Ok(json!({"type": "reminder", "id": r.get::<_, i64>(0)?, "title": r.get::<_, String>(1)?, "date": at.chars().take(10).collect::<String>(), "start": at,
            "commission_id": r.get::<_, Option<i64>>(3)?, "member_id": r.get::<_, Option<i64>>(4)?, "done": r.get::<_, i64>(5)? != 0}))
    })? {
        items.push(r?);
    }
    let mut st = conn.prepare(
        "SELECT t.id, t.title, t.due_date, t.commission_id, t.member_id, t.done FROM tasks t JOIN commissions c ON c.id = t.commission_id
         WHERE c.deleted_at IS NULL AND c.archived = 0 AND c.status != 'cancelled' AND t.due_date BETWEEN ?1 AND ?2",
    )?;
    for r in st.query_map(range, |r| {
        Ok(json!({"type": "task", "id": r.get::<_, i64>(0)?, "title": r.get::<_, String>(1)?, "date": r.get::<_, String>(2)?,
            "commission_id": r.get::<_, i64>(3)?, "member_id": r.get::<_, Option<i64>>(4)?, "done": r.get::<_, i64>(5)? != 0}))
    })? {
        items.push(r?);
    }
    // Cada elemento lleva el estado y el responsable de su comisión: con eso la interfaz filtra sin más consultas.
    let mut st = conn.prepare(
        "SELECT c.id, c.status, c.title, COALESCE(c.member_id, (SELECT t.member_id FROM tasks t WHERE t.commission_id = c.id AND t.done = 0 AND t.member_id IS NOT NULL ORDER BY t.sort, t.id LIMIT 1))
         FROM commissions c WHERE c.deleted_at IS NULL",
    )?;
    let info: HashMap<i64, (String, String, Option<i64>)> =
        st.query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?))))?.collect::<Result<_, _>>()?;
    let mut st = conn.prepare("SELECT id, member_id FROM calendar_events WHERE deleted_at IS NULL")?;
    let event_member: HashMap<i64, Option<i64>> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
    for i in items.iter_mut() {
        let c = i["commission_id"].as_i64().and_then(|id| info.get(&id));
        let own = i["member_id"].as_i64().or_else(|| i["event_id"].as_i64().and_then(|id| event_member.get(&id).copied().flatten()));
        let mid = own.or(c.and_then(|c| c.2));
        let who = mid.and_then(|id| members.get(&id)).map(|m| m.0.clone());
        let Some(o) = i.as_object_mut() else { continue };
        if let Some(c) = c {
            o.insert("status".into(), json!(c.0));
            if o.get("commission").is_none_or(Value::is_null) {
                o.insert("commission".into(), json!(c.1));
            }
        }
        // El trabajo planificado ya trae su responsable según el planificador.
        if o.get("member").is_none_or(Value::is_null) {
            o.insert("member".into(), json!(who));
        }
    }
    Ok(json!({"items": items, "gantt": gantt}))
}

fn ics_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace(';', "\\;").replace(',', "\\,").replace('\n', "\\n").replace('\r', "")
}

/// Exporta entregas, inicios y eventos a iCalendar (RFC 5545).
pub fn ics(conn: &Connection) -> R<String> {
    let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
    let mut out = String::from("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//MisterCommissions//ES\r\nCALSCALE:GREGORIAN\r\n");
    let mut push = |uid: String, start: String, end: String, summary: &str, extra: &str| {
        out.push_str(&format!(
            "BEGIN:VEVENT\r\nUID:{uid}@mistercommissions\r\nDTSTAMP:{stamp}\r\n{start}\r\n{end}\r\nSUMMARY:{}\r\n{extra}END:VEVENT\r\n",
            ics_escape(summary)
        ));
    };
    let mut st = conn.prepare(
        "SELECT c.id, c.title, c.start_date, c.due_date, cl.name FROM commissions c LEFT JOIN clients cl ON cl.id = c.client_id
         WHERE c.deleted_at IS NULL AND c.status != 'cancelled'",
    )?;
    let rows: Vec<(i64, String, Option<String>, Option<String>, Option<String>)> =
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?.collect::<Result<_, _>>()?;
    let day = |d: NaiveDate| (format!("DTSTART;VALUE=DATE:{}", d.format("%Y%m%d")), format!("DTEND;VALUE=DATE:{}", (d + Duration::days(1)).format("%Y%m%d")));
    for (id, title, start, due, client) in rows {
        let who = client.map(|c| format!(" · {c}")).unwrap_or_default();
        if let Some(d) = due.as_deref().and_then(schema::parse_date) {
            let (s, e) = day(d);
            push(format!("due-{id}"), s, e, &format!("Entrega: {title}{who}"), "");
        }
        if let Some(d) = start.as_deref().and_then(schema::parse_date) {
            let (s, e) = day(d);
            push(format!("start-{id}"), s, e, &format!("Inicio: {title}{who}"), "");
        }
    }
    for e in load_events(conn)? {
        let (s, en) = if e.all_day {
            let end = e.end.map(|x| x.date()).unwrap_or(e.start.date()) + Duration::days(1);
            (format!("DTSTART;VALUE=DATE:{}", e.start.format("%Y%m%d")), format!("DTEND;VALUE=DATE:{}", end.format("%Y%m%d")))
        } else {
            let end = e.end.unwrap_or(e.start + Duration::hours(1));
            (format!("DTSTART:{}", e.start.format("%Y%m%dT%H%M%S")), format!("DTEND:{}", end.format("%Y%m%dT%H%M%S")))
        };
        let rrule = if e.weekly {
            match e.until {
                Some(u) => format!("RRULE:FREQ=WEEKLY;UNTIL={}T235959\r\n", u.format("%Y%m%d")),
                None => "RRULE:FREQ=WEEKLY\r\n".into(),
            }
        } else {
            String::new()
        };
        push(format!("event-{}", e.id), s, en, &e.title, &rrule);
    }
    out.push_str("END:VCALENDAR\r\n");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calendar_shows_planned_work_and_internal_finish() {
        let c = crate::db::open_memory().unwrap();
        // Comisión sin fecha confirmada (típica de Discord): aun así su trabajo aparece en el calendario.
        crate::tools::execute(&c, "create_commission", &serde_json::json!({"title": "Lyric Nova", "tasks": [{"title": "Animación", "hours": 6}]})).unwrap();
        let today = schema::today();
        let v = calendar(&c, today, today + chrono::Duration::days(30)).unwrap();
        let items = v["items"].as_array().unwrap();
        assert!(items.iter().any(|i| i["type"] == "work" && i["title"] == "Animación" && i["member"].is_string()), "{items:?}");
        assert!(items.iter().any(|i| i["type"] == "projected"), "fin previsto interno, sin inventar entrega");
        assert!(!items.iter().any(|i| i["type"] == "due"));
    }

    fn d(s: &str) -> NaiveDate {
        schema::parse_date(s).unwrap()
    }
    fn cap() -> Capacity {
        Capacity { weekday: [4.0, 4.0, 4.0, 4.0, 4.0, 0.0, 0.0], max_week: 20.0, blocked: HashMap::new() }
    }
    fn job(id: i64, h: f64, due: Option<&str>) -> Job {
        Job { id, title: format!("J{id}"), remaining: h, due: due.map(d), priority: 2, start: None }
    }

    #[test]
    fn schedules_by_due_date_on_workdays() {
        // 2026-11-30 es lunes.
        let p = schedule(&[job(1, 8.0, Some("2026-12-10")), job(2, 4.0, Some("2026-12-01"))], &cap(), d("2026-11-30"));
        let j2 = p.jobs.iter().find(|j| j.id == 2).unwrap();
        let j1 = p.jobs.iter().find(|j| j.id == 1).unwrap();
        assert_eq!(j2.projected_finish, Some(d("2026-11-30")));
        assert_eq!(j1.projected_finish, Some(d("2026-12-02")));
        assert!(!j1.late && !j2.late);
        assert_eq!(p.next_free, Some(d("2026-12-03")));
    }

    #[test]
    fn weekends_blocks_and_weekly_cap() {
        let mut c = cap();
        c.blocked.insert(d("2026-12-01"), f64::INFINITY); // martes bloqueado (universidad)
        c.max_week = 8.0;
        // 12 h desde el lunes: lun 4, mar 0 (bloqueado), mié 4 → tope 8 alcanzado; sigue el lunes siguiente.
        let p = schedule(&[job(1, 12.0, Some("2026-12-04"))], &c, d("2026-11-30"));
        assert_eq!(p.jobs[0].projected_finish, Some(d("2026-12-07")));
        assert!(p.jobs[0].late);
    }

    #[test]
    fn acceptance_detects_impact() {
        let today = d("2026-11-30");
        let jobs = [job(1, 16.0, Some("2026-12-03"))];
        let a = can_accept(&jobs, &cap(), today, 4.0, Some(d("2026-12-11")), 2);
        assert!(a.feasible, "{}", a.message);
        // Un trabajo urgente con entrega antes desplaza al existente y lo retrasa.
        let a = can_accept(&jobs, &cap(), today, 8.0, Some(d("2026-12-01")), 0);
        assert!(!a.feasible);
        assert_eq!(a.newly_late.len(), 1);
        // Sin capacidad alguna.
        let none = Capacity { weekday: [0.0; 7], max_week: 0.0, blocked: HashMap::new() };
        assert!(!can_accept(&[], &none, today, 1.0, None, 2).feasible);
    }

    #[test]
    fn weekly_event_occurrences() {
        let e = Event {
            id: 1,
            title: "Clase".into(),
            kind: "university".into(),
            start: schema::parse_dt("2026-11-30T08:00").unwrap(),
            end: schema::parse_dt("2026-11-30T12:00"),
            all_day: false,
            weekly: true,
            until: Some(d("2026-12-20")),
            commission_id: None,
        };
        let o = occurrences(&e, d("2026-11-30"), d("2027-01-31"));
        assert_eq!(o.len(), 3);
        assert_eq!(o[2].0.date(), d("2026-12-14"));
    }
}
