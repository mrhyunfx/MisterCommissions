//! Planificador de producción determinista por integrante. Reparte las tareas abiertas según fecha de entrega,
//! prioridad, dependencias, habilidades y disponibilidad diaria de cada persona, con un margen para render, revisiones
//! e imprevistos. Es la fuente de verdad: lo que proponga la IA se verifica aquí. Nunca cambia fechas de entrega.
use crate::error::*;
use crate::planner::{self, BLOCKING};
use crate::schema;
use chrono::{Datelike, Duration, NaiveDate};
use rusqlite::{params, Connection};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Clone)]
pub struct Member {
    pub id: i64,
    pub name: String,
    pub skills: Vec<String>,
    pub weekday: [f64; 7],
    pub max_week: f64,
}

#[derive(Debug, Clone)]
pub struct PTask {
    pub id: i64,
    pub commission_id: i64,
    pub commission: String,
    pub title: String,
    pub hours: f64,
    pub member_id: Option<i64>,
    pub skill: Option<String>,
    pub depends_on: Option<i64>,
    pub due: Option<NaiveDate>,
    pub priority: u8,
    pub sort: i64,
}

/// Capacidad diaria por integrante (horas ya descontados bloqueos y disponibilidad temporal).
#[derive(Debug, Clone, Default)]
pub struct Calendar {
    /// (miembro, fecha) → horas máximas ese día (disponibilidad temporal).
    pub cap_override: HashMap<(i64, NaiveDate), f64>,
    /// (miembro, fecha) → horas bloqueadas (INFINITY = día completo).
    pub blocked: HashMap<(i64, NaiveDate), f64>,
}

impl Calendar {
    pub fn day(&self, m: &Member, d: NaiveDate) -> f64 {
        let mut h = m.weekday[d.weekday().num_days_from_monday() as usize];
        if let Some(o) = self.cap_override.get(&(m.id, d)) {
            h = h.min(*o);
        }
        (h - self.blocked.get(&(m.id, d)).copied().unwrap_or(0.0)).max(0.0)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct TaskPlan {
    pub id: i64,
    pub commission_id: i64,
    pub commission: String,
    pub title: String,
    pub member_id: Option<i64>,
    pub hours: f64,
    pub start: Option<NaiveDate>,
    pub finish: Option<NaiveDate>,
    pub auto_assigned: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct CommissionPlan {
    pub id: i64,
    pub title: String,
    pub due: Option<NaiveDate>,
    pub remaining_hours: f64,
    pub projected_finish: Option<NaiveDate>,
    pub late: bool,
    pub slack_days: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DayItem {
    pub task_id: i64,
    pub commission_id: i64,
    pub commission: String,
    pub title: String,
    pub hours: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct MemberLoad {
    pub id: i64,
    pub name: String,
    pub today_capacity: f64,
    pub today: Vec<DayItem>,
    /// Horas planificadas / capacidad en las próximas 4 semanas.
    pub weeks: Vec<(f64, f64)>,
    pub assigned_hours: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Plan {
    pub today: NaiveDate,
    pub tasks: Vec<TaskPlan>,
    pub commissions: Vec<CommissionPlan>,
    pub members: Vec<MemberLoad>,
    pub unschedulable: Vec<i64>,
}

const EPS: f64 = 1e-6;

fn r1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

/// Asigna tareas sin responsable al integrante con habilidad adecuada y menor carga relativa.
fn assign(tasks: &mut [PTask], members: &[Member]) -> Vec<i64> {
    let mut load: HashMap<i64, f64> = members.iter().map(|m| (m.id, 0.0)).collect();
    for t in tasks.iter().filter(|t| t.member_id.is_some()) {
        *load.entry(t.member_id.unwrap()).or_default() += t.hours;
    }
    let weekly = |m: &Member| m.weekday.iter().sum::<f64>().min(m.max_week).max(0.1);
    let mut auto = Vec::new();
    for t in tasks.iter_mut().filter(|t| t.member_id.is_none()) {
        let skill = t.skill.as_deref().map(str::to_lowercase);
        let skilled: Vec<&Member> = members.iter().filter(|m| skill.as_ref().is_some_and(|s| m.skills.iter().any(|k| k.contains(s.as_str()) || s.contains(k.as_str())))).collect();
        let pool: Vec<&Member> = if skilled.is_empty() { members.iter().filter(|m| weekly(m) > 0.1).collect() } else { skilled };
        if let Some(m) = pool.iter().min_by(|a, b| (load[&a.id] / weekly(a)).total_cmp(&(load[&b.id] / weekly(b))).then(a.id.cmp(&b.id))) {
            t.member_id = Some(m.id);
            *load.get_mut(&m.id).unwrap() += t.hours;
            auto.push(t.id);
        }
    }
    auto
}

pub fn schedule(mut tasks: Vec<PTask>, members: &[Member], cal: &Calendar, today: NaiveDate) -> Plan {
    tasks.sort_by(|a, b| (a.due.is_none(), a.due, a.priority, a.commission_id, a.sort, a.id).cmp(&(b.due.is_none(), b.due, b.priority, b.commission_id, b.sort, b.id)));
    let auto = assign(&mut tasks, members);
    let n = tasks.len();
    let idx: HashMap<i64, usize> = tasks.iter().enumerate().map(|(i, t)| (t.id, i)).collect();
    let mut left: Vec<f64> = tasks.iter().map(|t| t.hours.max(0.0)).collect();
    let mut start: Vec<Option<NaiveDate>> = vec![None; n];
    let mut finish: Vec<Option<NaiveDate>> = left.iter().map(|h| if *h <= EPS { Some(today) } else { None }).collect();
    let mut today_items: HashMap<i64, Vec<DayItem>> = HashMap::new();
    let mut weeks: HashMap<i64, Vec<(f64, f64)>> = members.iter().map(|m| (m.id, vec![(0.0, 0.0); 4])).collect();
    let mut week_used: HashMap<i64, f64> = HashMap::new();
    for day in 0..planner::HORIZON {
        let d = today + Duration::days(day);
        if d.weekday().num_days_from_monday() == 0 {
            week_used.clear();
        }
        let wk = (day / 7) as usize;
        for m in members {
            let used = week_used.entry(m.id).or_insert(0.0);
            let cap = cal.day(m, d).min((m.max_week - *used).max(0.0));
            if wk < 4 {
                weeks.get_mut(&m.id).unwrap()[wk].1 += cal.day(m, d);
            }
            let mut avail = cap;
            for i in 0..n {
                if avail <= EPS {
                    break;
                }
                let t = &tasks[i];
                if t.member_id != Some(m.id) || left[i] <= EPS {
                    continue;
                }
                // La dependencia debe haber terminado un día antes.
                if let Some(dep) = t.depends_on.and_then(|d| idx.get(&d)) {
                    if !finish[*dep].is_some_and(|f| f < d || (f == today && left[*dep] <= EPS && tasks[*dep].hours <= EPS)) {
                        continue;
                    }
                }
                let take = left[i].min(avail);
                left[i] -= take;
                avail -= take;
                *used += take;
                start[i].get_or_insert(d);
                if wk < 4 {
                    weeks.get_mut(&m.id).unwrap()[wk].0 += take;
                }
                if day == 0 {
                    today_items.entry(m.id).or_default().push(DayItem {
                        task_id: t.id,
                        commission_id: t.commission_id,
                        commission: t.commission.clone(),
                        title: t.title.clone(),
                        hours: r1(take),
                    });
                }
                if left[i] <= EPS {
                    finish[i] = Some(d);
                }
            }
        }
        if left.iter().all(|l| *l <= EPS) && day >= 27 {
            break;
        }
    }
    let task_plans: Vec<TaskPlan> = tasks
        .iter()
        .enumerate()
        .map(|(i, t)| TaskPlan {
            id: t.id,
            commission_id: t.commission_id,
            commission: t.commission.clone(),
            title: t.title.clone(),
            member_id: t.member_id,
            hours: r1(t.hours),
            start: start[i],
            finish: if left[i] <= EPS { finish[i] } else { None },
            auto_assigned: auto.contains(&t.id),
        })
        .collect();
    let mut by_c: BTreeMap<i64, CommissionPlan> = BTreeMap::new();
    for (i, t) in tasks.iter().enumerate() {
        let e = by_c.entry(t.commission_id).or_insert(CommissionPlan {
            id: t.commission_id,
            title: t.commission.clone(),
            due: t.due,
            remaining_hours: 0.0,
            projected_finish: Some(today),
            late: false,
            slack_days: None,
        });
        e.remaining_hours += t.hours;
        let f = if left[i] <= EPS { finish[i] } else { None };
        e.projected_finish = match (e.projected_finish, f) {
            (Some(a), Some(b)) => Some(a.max(b)),
            _ => None,
        };
    }
    let mut commissions: Vec<CommissionPlan> = by_c.into_values().collect();
    for c in commissions.iter_mut() {
        c.remaining_hours = r1(c.remaining_hours);
        c.late = match (c.due, c.projected_finish) {
            (Some(d), Some(f)) => f > d,
            (Some(_), None) => true,
            _ => false,
        };
        c.slack_days = match (c.due, c.projected_finish) {
            (Some(d), Some(f)) => Some((d - f).num_days()),
            _ => None,
        };
    }
    commissions.sort_by_key(|c| (c.due.is_none(), c.due));
    let members_out = members
        .iter()
        .map(|m| MemberLoad {
            id: m.id,
            name: m.name.clone(),
            today_capacity: r1(cal.day(m, today)),
            today: today_items.remove(&m.id).unwrap_or_default(),
            weeks: weeks[&m.id].iter().map(|(a, b)| (r1(*a), r1(*b))).collect(),
            assigned_hours: r1(tasks.iter().filter(|t| t.member_id == Some(m.id)).map(|t| t.hours).sum()),
        })
        .collect();
    let unschedulable = tasks.iter().enumerate().filter(|(i, _)| left[*i] > EPS).map(|(_, t)| t.id).collect();
    Plan { today, tasks: task_plans, commissions, members: members_out, unschedulable }
}

/// Propuestas realistas para comisiones que no llegan (no se aplican solas).
pub fn proposals(plan: &Plan, members: &[Member]) -> Vec<Value> {
    let mut out = Vec::new();
    for c in plan.commissions.iter().filter(|c| c.late) {
        let Some(due) = c.due else { continue };
        let days = (due - plan.today).num_days() + 1;
        let mut opts = Vec::new();
        if days > 0 {
            let per_day = c.remaining_hours / days as f64;
            opts.push(format!("Dedicar ≈{:.1} h/día entre el equipo hasta el {due} (hoy se planifican menos).", per_day));
        }
        let loads: Vec<_> = plan.members.iter().map(|m| (m.name.clone(), m.weeks.first().map(|w| w.1 - w.0).unwrap_or(0.0))).collect();
        if let Some((name, free)) = loads.iter().filter(|l| l.1 > 1.0).max_by(|a, b| a.1.total_cmp(&b.1)) {
            if members.len() > 1 {
                opts.push(format!("Reasignar tareas a {name}, que tiene ≈{free:.1} h libres esta semana."));
            }
        }
        opts.push("Reducir el alcance o posponer otras comisiones con más holgura.".into());
        opts.push(format!(
            "Negociar una nueva fecha con el cliente (proyección actual: {}). Requiere tu autorización.",
            c.projected_finish.map(|d| d.to_string()).unwrap_or_else(|| "sin capacidad".into())
        ));
        out.push(json!({"commission_id": c.id, "title": c.title, "due": c.due, "projected_finish": c.projected_finish, "options": opts}));
    }
    out
}

// ---------- Carga desde la base de datos ----------

pub fn load_members(conn: &Connection) -> R<Vec<Member>> {
    let mut st = conn.prepare("SELECT id, name, skills, weekday_hours, max_week_hours FROM members WHERE deleted_at IS NULL ORDER BY is_owner DESC, id")?;
    let rows: Vec<(i64, String, String, String, Option<String>)> =
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?.collect::<Result<_, _>>()?;
    Ok(rows
        .into_iter()
        .map(|(id, name, skills, wh, max)| {
            let mut weekday = [0.0; 7];
            let v: Vec<f64> = serde_json::from_str(&wh).unwrap_or_default();
            for (i, h) in v.iter().take(7).enumerate() {
                weekday[i] = *h;
            }
            let sum: f64 = weekday.iter().sum();
            Member {
                id,
                name,
                skills: serde_json::from_str::<Vec<String>>(&skills).unwrap_or_default().into_iter().map(|s| s.to_lowercase()).collect(),
                weekday,
                max_week: max.and_then(|m| m.parse().ok()).unwrap_or(sum),
            }
        })
        .collect())
}

pub fn load_calendar(conn: &Connection, members: &[Member], today: NaiveDate) -> R<Calendar> {
    let mut cal = Calendar::default();
    let to = today + Duration::days(planner::HORIZON);
    let mut st = conn.prepare("SELECT member_id, start_date, end_date, hours_per_day FROM availability WHERE deleted_at IS NULL AND end_date >= ?")?;
    let rows: Vec<(Option<i64>, String, String, String)> =
        st.query_map([today.to_string()], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<Result<_, _>>()?;
    for (mid, s, e, h) in rows {
        let (Some(s), Some(e)) = (schema::parse_date(&s), schema::parse_date(&e)) else { continue };
        let h: f64 = h.parse().unwrap_or(0.0);
        let mut d = s.max(today);
        while d <= e && d <= to {
            for m in members.iter().filter(|m| mid.is_none_or(|x| x == m.id)) {
                let slot = cal.cap_override.entry((m.id, d)).or_insert(h);
                *slot = slot.min(h);
            }
            d += Duration::days(1);
        }
    }
    let member_of: HashMap<i64, Option<i64>> = {
        let mut st = conn.prepare("SELECT id, member_id FROM calendar_events WHERE deleted_at IS NULL")?;
        let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
        v
    };
    for e in planner::load_events(conn)?.iter().filter(|e| BLOCKING.contains(&e.kind.as_str())) {
        let who = member_of.get(&e.id).copied().flatten();
        for (s, en) in planner::occurrences(e, today, to) {
            for m in members.iter().filter(|m| who.is_none_or(|x| x == m.id)) {
                if e.all_day {
                    let mut d = s.date();
                    while d <= en.date() {
                        cal.blocked.insert((m.id, d), f64::INFINITY);
                        d += Duration::days(1);
                    }
                } else {
                    *cal.blocked.entry((m.id, s.date())).or_insert(0.0) += (en - s).num_minutes() as f64 / 60.0;
                }
            }
        }
    }
    Ok(cal)
}

fn prio(s: &str) -> u8 {
    match s {
        "urgent" => 0,
        "high" => 1,
        "normal" => 2,
        _ => 3,
    }
}

/// Tareas abiertas con horas restantes (+ margen). Las comisiones sin tareas aportan una tarea sintética (id negativo).
pub fn load_tasks(conn: &Connection) -> R<Vec<PTask>> {
    let buffer = crate::settings::get(conn, "buffer_pct").and_then(|v| v.as_f64()).unwrap_or(20.0) / 100.0;
    let mut st = conn.prepare(
        "SELECT c.id, c.title, c.due_date, c.priority, c.est_hours, c.member_id, cat.est_hours, c.category_id, c.video_seconds, c.complexity
         FROM commissions c LEFT JOIN categories cat ON cat.id = c.category_id
         WHERE c.deleted_at IS NULL AND c.archived = 0 AND c.status NOT IN ('finished','delivered','cancelled','paused')",
    )?;
    type C = (i64, String, Option<String>, String, Option<String>, Option<i64>, Option<String>, Option<i64>, Option<i64>, Option<String>);
    let cs: Vec<C> = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?, r.get(9)?)))?
        .collect::<Result<_, _>>()?;
    let mut out = Vec::new();
    for (cid, title, due, p, est, owner, cat_est, cat, video, cx) in cs {
        let due = due.as_deref().and_then(schema::parse_date);
        let est: Option<f64> = est.or(cat_est).and_then(|s| s.parse().ok()).or_else(|| {
            crate::stats::estimate(conn, cat, video, cx.as_deref()).ok().and_then(|e| e.hours)
        });
        let worked = crate::domain::worked_seconds(conn, cid)? as f64 / 3600.0;
        let mut st = conn.prepare(
            "SELECT t.id, t.title, t.hours, t.weight, t.member_id, t.skill, t.depends_on, t.sort,
                    COALESCE((SELECT SUM(MAX(0, strftime('%s', COALESCE(e.ended_at, ?2)) - strftime('%s', e.started_at))) FROM time_entries e
                              WHERE e.task_id = t.id AND e.deleted_at IS NULL), 0)
             FROM tasks t WHERE t.commission_id = ?1 AND t.parent_id IS NULL AND t.done = 0",
        )?;
        let ts: Vec<(i64, String, Option<String>, String, Option<i64>, Option<String>, Option<i64>, i64, i64)> = st
            .query_map(params![cid, schema::now()], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?))
            })?
            .collect::<Result<_, _>>()?;
        let remaining_c = est.map(|e| (e - worked).max(0.0));
        if ts.is_empty() {
            if let Some(h) = remaining_c.filter(|h| *h > EPS) {
                out.push(PTask {
                    id: -cid,
                    commission_id: cid,
                    commission: title.clone(),
                    title: "Producción".into(),
                    hours: h * (1.0 + buffer),
                    member_id: owner,
                    skill: None,
                    depends_on: None,
                    due,
                    priority: prio(&p),
                    sort: 0,
                });
            }
            continue;
        }
        let explicit: f64 = ts.iter().filter_map(|t| t.2.as_deref().and_then(|h| h.parse::<f64>().ok())).sum();
        let w_free: f64 = ts.iter().filter(|t| t.2.is_none()).map(|t| t.3.parse::<f64>().unwrap_or(1.0).max(0.1)).sum();
        let pool = remaining_c.map(|r| (r - explicit).max(0.0)).unwrap_or(0.0);
        for (id, ttitle, hours, weight, member, skill, dep, sort, secs) in ts {
            let h = match hours.and_then(|h| h.parse::<f64>().ok()) {
                Some(h) => (h - secs as f64 / 3600.0).max(0.0),
                None if w_free > 0.0 => pool * weight.parse::<f64>().unwrap_or(1.0).max(0.1) / w_free,
                None => 0.0,
            };
            out.push(PTask {
                id,
                commission_id: cid,
                commission: title.clone(),
                title: ttitle,
                hours: h * (1.0 + buffer),
                member_id: member.or(owner),
                skill,
                depends_on: dep,
                due,
                priority: prio(&p),
                sort,
            });
        }
    }
    Ok(out)
}

pub fn plan(conn: &Connection, today: NaiveDate) -> R<(Plan, Vec<Member>)> {
    let members = load_members(conn)?;
    let cal = load_calendar(conn, &members, today)?;
    Ok((schedule(load_tasks(conn)?, &members, &cal, today), members))
}

/// Guarda la asignación (solo donde no había responsable) y la fecha programada de cada tarea. Las fechas de entrega no se tocan.
pub fn apply(conn: &Connection, plan: &Plan) -> R<usize> {
    let mut n = 0;
    let now = schema::now();
    for t in plan.tasks.iter().filter(|t| t.id > 0) {
        n += conn.execute(
            "UPDATE tasks SET member_id = COALESCE(member_id, ?1), scheduled_date = ?2, updated_at = ?3
             WHERE id = ?4 AND (member_id IS NOT ?1 OR scheduled_date IS NOT ?2)",
            params![t.member_id, t.start.map(|d| d.to_string()), now, t.id],
        )?;
    }
    Ok(n)
}

/// ¿Cabe un trabajo nuevo de `hours` h para `due`? Simula con el equipo real sin guardar nada.
pub fn can_accept(conn: &Connection, today: NaiveDate, hours: f64, due: Option<NaiveDate>, priority: u8, skill: Option<String>) -> R<Value> {
    let members = load_members(conn)?;
    let cal = load_calendar(conn, &members, today)?;
    let tasks = load_tasks(conn)?;
    let before = schedule(tasks.clone(), &members, &cal, today);
    let buffer = crate::settings::get(conn, "buffer_pct").and_then(|v| v.as_f64()).unwrap_or(20.0) / 100.0;
    // El trabajo nuevo se reparte entre los integrantes que pueden hacerlo (por habilidad si se indica).
    let sk = skill.as_deref().map(str::to_lowercase);
    let skilled: Vec<&Member> = members.iter().filter(|m| sk.as_ref().is_some_and(|s| m.skills.iter().any(|k| k.contains(s.as_str()) || s.contains(k.as_str())))).collect();
    let pool: Vec<&Member> = if skilled.is_empty() { members.iter().filter(|m| m.weekday.iter().sum::<f64>() > 0.0).collect() } else { skilled };
    let parts = pool.len().max(1);
    let mut with = tasks;
    for i in 0..parts {
        with.push(PTask {
            id: -1_000_000 - i as i64,
            commission_id: -1_000_000,
            commission: "Nueva comisión".into(),
            title: "Producción".into(),
            hours: hours * (1.0 + buffer) / parts as f64,
            member_id: pool.get(i).map(|m| m.id),
            skill: skill.clone(),
            depends_on: None,
            due,
            priority,
            sort: i as i64,
        });
    }
    let after = schedule(with, &members, &cal, today);
    let new = after.commissions.iter().find(|c| c.id == -1_000_000).cloned();
    let was_late: Vec<i64> = before.commissions.iter().filter(|c| c.late).map(|c| c.id).collect();
    let newly_late: Vec<&CommissionPlan> = after.commissions.iter().filter(|c| c.id > 0 && c.late && !was_late.contains(&c.id)).collect();
    let finish = new.as_ref().and_then(|c| c.projected_finish);
    let on_time = match (due, finish) {
        (Some(d), Some(f)) => f <= d,
        (None, Some(_)) => true,
        _ => false,
    };
    let feasible = on_time && newly_late.is_empty();
    let message = match (feasible, finish) {
        (true, Some(f)) => format!("Sí: con el margen del {:.0}% terminaríais hacia el {f} sin retrasar otras entregas.", buffer * 100.0),
        (false, Some(f)) if !newly_late.is_empty() => format!("Terminaríais el {f}, pero se retrasarían {} entrega(s): {}.", newly_late.len(), newly_late.iter().map(|c| c.title.as_str()).collect::<Vec<_>>().join(", ")),
        (false, Some(f)) => format!("No llegáis: con la carga actual terminaríais el {f}."),
        _ => "No hay capacidad suficiente con los horarios actuales del equipo.".into(),
    };
    let who: Vec<String> = pool.iter().map(|m| m.name.clone()).collect();
    Ok(json!({"feasible": feasible, "projected_finish": finish, "split_between": who, "newly_late": newly_late, "message": message, "hours_with_buffer": r1(hours * (1.0 + buffer))}))
}

pub fn overview(conn: &Connection, today: NaiveDate) -> R<Value> {
    let (p, members) = plan(conn, today)?;
    let props = proposals(&p, &members);
    Ok(json!({"plan": p, "proposals": props}))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn d(s: &str) -> NaiveDate {
        schema::parse_date(s).unwrap()
    }
    fn m(id: i64, name: &str, skills: &[&str], h: f64) -> Member {
        Member { id, name: name.into(), skills: skills.iter().map(|s| s.to_string()).collect(), weekday: [h, h, h, h, h, 0.0, 0.0], max_week: h * 5.0 }
    }
    fn t(id: i64, c: i64, h: f64, due: &str, member: Option<i64>, skill: Option<&str>, dep: Option<i64>) -> PTask {
        PTask { id, commission_id: c, commission: format!("C{c}"), title: format!("T{id}"), hours: h, member_id: member, skill: skill.map(String::from), depends_on: dep, due: Some(d(due)), priority: 2, sort: id }
    }

    #[test]
    fn balances_unassigned_work_between_two_members() {
        let ms = [m(1, "Ana", &["animación"], 4.0), m(2, "Beto", &["3d", "render"], 4.0)];
        let tasks = vec![t(1, 1, 8.0, "2026-12-11", None, None, None), t(2, 1, 8.0, "2026-12-11", None, None, None)];
        let p = schedule(tasks, &ms, &Calendar::default(), d("2026-11-30"));
        let owners: Vec<_> = p.tasks.iter().map(|t| t.member_id).collect();
        assert!(owners.contains(&Some(1)) && owners.contains(&Some(2)), "no sobrecarga a una sola persona");
        assert_eq!(p.commissions[0].projected_finish, Some(d("2026-12-01")));
    }

    #[test]
    fn skills_and_dependencies() {
        let ms = [m(1, "Ana", &["animación"], 4.0), m(2, "Beto", &["render"], 4.0)];
        // El render (Beto) depende de la animación (Ana, 8 h → termina el martes) → empieza el miércoles.
        let tasks = vec![t(1, 1, 8.0, "2026-12-11", None, Some("animación"), None), t(2, 1, 2.0, "2026-12-11", None, Some("render"), Some(1))];
        let p = schedule(tasks, &ms, &Calendar::default(), d("2026-11-30"));
        let r = p.tasks.iter().find(|x| x.id == 2).unwrap();
        assert_eq!((r.member_id, r.start), (Some(2), Some(d("2026-12-02"))));
        let a = p.tasks.iter().find(|x| x.id == 1).unwrap();
        assert_eq!(a.member_id, Some(1));
    }

    #[test]
    fn availability_override_and_late_with_proposals() {
        let ms = [m(1, "Ana", &[], 4.0)];
        let mut cal = Calendar::default();
        for i in 0..5 {
            cal.cap_override.insert((1, d("2026-11-30") + Duration::days(i)), 1.0); // "esta semana solo 1 h al día"
        }
        let p = schedule(vec![t(1, 1, 8.0, "2026-12-04", Some(1), None, None)], &ms, &cal, d("2026-11-30"));
        assert!(p.commissions[0].late);
        assert_eq!(p.members[0].today_capacity, 1.0);
        assert_eq!(p.members[0].today[0].hours, 1.0);
        let props = proposals(&p, &ms);
        assert_eq!(props.len(), 1);
        assert!(props[0]["options"].as_array().unwrap().iter().any(|o| o.as_str().unwrap().contains("autorización")));
    }

    #[test]
    fn blocked_day_per_member() {
        let ms = [m(1, "Ana", &[], 4.0), m(2, "Beto", &[], 4.0)];
        let mut cal = Calendar::default();
        cal.blocked.insert((1, d("2026-11-30")), f64::INFINITY);
        assert_eq!(cal.day(&ms[0], d("2026-11-30")), 0.0);
        assert_eq!(cal.day(&ms[1], d("2026-11-30")), 4.0);
    }
}
