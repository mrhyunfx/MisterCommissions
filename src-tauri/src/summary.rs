//! Resumen principal: responde «¿qué hacemos ahora?» con datos reales (SQL + planificador), en lenguaje natural y sin
//! llamar a la IA. Agrupa por comisión lo accionable (tareas, aprobaciones, pagos, datos por confirmar, clientes que
//! esperan) y lo ordena por urgencia.
use crate::error::*;
use crate::{production, schema, settings};
use chrono::{Duration, NaiveDate};
use rusqlite::{Connection, OptionalExtension};
use serde_json::{json, Value};
use std::collections::HashMap;

fn label(code: &str) -> String {
    schema::STATUS.iter().find(|s| s.0 == code).map(|s| s.1.to_string()).unwrap_or_else(|| code.to_string())
}

fn day(d: &str) -> String {
    const M: [&str; 12] = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic"];
    schema::parse_date(d).map(|x| format!("{} {}", chrono::Datelike::day(&x), M[chrono::Datelike::month0(&x) as usize])).unwrap_or_else(|| d.to_string())
}

fn amount(a: &str, ccy: &str) -> String {
    let v = crate::money::parse_dec(a).map(|d| crate::money::s2(d)).unwrap_or_else(|_| a.to_string());
    format!("${v} {ccy}")
}

/// Texto natural para una acción que el agente propone (nunca nombres de herramientas ni JSON).
pub fn describe_proposal(conn: &Connection, tool: &str, a: &Value) -> String {
    let cur = a["commission_id"].as_i64().and_then(|id| {
        conn.query_row("SELECT title, price, currency, due_date, status FROM commissions WHERE id = ?", [id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, String>(2)?, r.get::<_, Option<String>>(3)?, r.get::<_, String>(4)?))
        })
        .optional()
        .ok()
        .flatten()
    });
    let s = |k: &str| a[k].as_str().map(String::from);
    match tool {
        "update_commission" => {
            let mut parts = Vec::new();
            if let Some(p) = s("price") {
                let ccy = s("currency").or(cur.as_ref().map(|c| c.2.clone())).unwrap_or_default();
                parts.push(match cur.as_ref().and_then(|c| c.1.clone()) {
                    Some(old) => format!("Cambiar el precio acordado de {} a {}", amount(&old, &cur.as_ref().unwrap().2), amount(&p, &ccy)),
                    None => format!("Fijar el precio acordado en {}", amount(&p, &ccy)),
                });
            } else if let Some(c) = s("currency") {
                parts.push(format!("Cambiar la moneda a {c}"));
            }
            if let Some(d) = s("due_date") {
                parts.push(match cur.as_ref().and_then(|c| c.3.clone()) {
                    Some(old) => format!("Mover la entrega del {} al {}", day(&old), day(&d)),
                    None => format!("Fijar la entrega para el {}", day(&d)),
                });
            }
            if let Some(st) = s("status") {
                parts.push(if st == "cancelled" { "Cancelar la comisión".into() } else { format!("Cambiar el estado a «{}»", label(&st)) });
            }
            if parts.is_empty() {
                "Actualizar los datos de la comisión".into()
            } else {
                parts.join(" y ")
            }
        }
        "create_commission" => format!("Registrar la comisión «{}»", s("title").unwrap_or_default()),
        "create_client" => format!("Registrar al cliente {}", s("name").unwrap_or_default()),
        "register_payment_claim" => format!("Anotar un pago declarado de {}", amount(&s("amount").unwrap_or_default(), &s("currency").unwrap_or_default())),
        "create_task" => format!("Añadir la tarea «{}»", s("title").unwrap_or_default()),
        "complete_task" => "Marcar una tarea como terminada".into(),
        "record_change_request" => format!("Registrar el cambio pedido: {}", s("summary").unwrap_or_default()),
        "assign_team_member" => "Reasignar tareas a otro integrante".into(),
        "schedule_task" | "reschedule_task" | "organize_schedule" => "Reorganizar el calendario de producción".into(),
        "set_availability" | "update_member" => "Ajustar el horario de un integrante".into(),
        "create_reminder" => format!("Crear el recordatorio «{}»", s("title").unwrap_or_default()),
        _ => "Aplicar un cambio propuesto por el agente".into(),
    }
}

#[derive(Default)]
struct Group {
    items: Vec<Value>,
    urgency: i64,
}

/// Datos del Resumen. `since`: última vez que se abrió (para «qué ha cambiado»).
pub fn summary(conn: &Connection, today: NaiveDate, since: Option<&str>) -> R<Value> {
    let (plan, _) = production::plan(conn, today)?;
    let mut st = conn.prepare(
        "SELECT c.id, c.title, cl.name, c.status, c.due_date, c.priority, c.progress, c.pending_info, c.materials, c.discord_channel_id
         FROM commissions c LEFT JOIN clients cl ON cl.id = c.client_id WHERE c.deleted_at IS NULL AND c.archived = 0",
    )?;
    type C = (String, Option<String>, String, Option<String>, String, i64, String, String, Option<String>);
    let comms: HashMap<i64, C> = st
        .query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?, r.get(9)?))))?
        .collect::<Result<_, _>>()?;
    let open = |s: &str| !["finished", "delivered", "cancelled"].contains(&s);
    let mut groups: HashMap<i64, Group> = HashMap::new();
    let mut add = |cid: i64, urgency: i64, item: Value| {
        let g = groups.entry(cid).or_default();
        g.urgency = g.urgency.max(urgency);
        g.items.push(item);
    };

    // Aprobaciones del agente.
    let mut q = conn.prepare("SELECT id, tool, args FROM ai_actions WHERE status = 'proposed' ORDER BY id")?;
    for r in q.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))? {
        let (id, tool, args) = r?;
        let a: Value = serde_json::from_str(&args).unwrap_or(Value::Null);
        add(a["commission_id"].as_i64().unwrap_or(0), 90, json!({"kind": "approval", "id": id, "text": describe_proposal(conn, &tool, &a), "hint": "El agente lo propone; no se aplica sin tu aprobación."}));
    }
    // Pagos declarados sin verificar.
    let mut q = conn.prepare(
        "SELECT p.id, p.commission_id, p.gross, p.currency, cl.name FROM payments p JOIN commissions c ON c.id = p.commission_id
         LEFT JOIN clients cl ON cl.id = c.client_id WHERE p.confirmed = 0 AND p.deleted_at IS NULL AND c.deleted_at IS NULL",
    )?;
    for r in q.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, Option<String>>(4)?)))? {
        let (id, cid, g, ccy, client) = r?;
        add(cid, 70, json!({"kind": "payment", "id": id, "text": format!("Verificar el pago de {} que declaró {}", amount(&g, &ccy), client.unwrap_or_else(|| "el cliente".into())),
            "hint": "Márcalo como recibido solo cuando lo veas en tu cuenta."}));
    }
    // Clientes que esperan respuesta en Discord.
    let tix = crate::tickets::view(conn, settings::get(conn, "discord_unanswered_hours").and_then(|v| v.as_f64()).unwrap_or(12.0))?;
    let mut waiting = Vec::new();
    for t in tix.iter().filter(|t| t["unanswered"] == true) {
        let who = t["client"].as_str().or(t["opener"].as_str()).unwrap_or("el cliente").to_string();
        let cid = t["commission_id"].as_i64().unwrap_or(0);
        add(cid, if t["unanswered_long"] == true { 85 } else { 60 }, json!({"kind": "reply", "text": format!("Responder a {who} en Discord"), "url": t["url"], "since": t["last_client_at"]}));
        waiting.push(json!({"client": who, "since": t["last_client_at"], "url": t["url"], "commission_id": t["commission_id"], "avatar": t["avatar"]}));
    }
    for t in tix.iter().filter(|t| ["intervention", "partial", "recoverable"].contains(&t["state"].as_str().unwrap_or(""))) {
        add(t["commission_id"].as_i64().unwrap_or(0), 50, json!({"kind": "ticket", "id": t["id"], "text": format!("Revisar la conversación de #{}: el análisis no terminó", t["name"].as_str().unwrap_or("")), "url": t["url"]}));
    }
    // Datos por confirmar, materiales y cambios.
    for (id, c) in comms.iter().filter(|(_, c)| open(&c.2)) {
        let pending: Vec<String> = serde_json::from_str(&c.6).unwrap_or_default();
        for p in pending {
            let l = p.to_lowercase();
            let text = if l.contains("precio") {
                "Confirmar el precio con el cliente".to_string()
            } else if l.contains("fecha") {
                "Confirmar la fecha de entrega".to_string()
            } else {
                format!("Pedir al cliente: {p}")
            };
            add(*id, 40, json!({"kind": "ask", "text": text}));
        }
        if c.7 == "missing" {
            add(*id, 45, json!({"kind": "ask", "text": "Solicitar los materiales pendientes"}));
        }
        if c.2 == "changes_requested" {
            add(*id, 65, json!({"kind": "change", "text": "Revisar los cambios que pidió el cliente"}));
        }
    }
    // Trabajo de producción de los próximos 7 días (del planificador).
    let horizon = today + Duration::days(7);
    let mut q = conn.prepare("SELECT id, name, color FROM members WHERE deleted_at IS NULL")?;
    let members: HashMap<i64, (String, Option<String>)> = q.query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?.collect::<Result<_, _>>()?;
    let late: HashMap<i64, bool> = plan.commissions.iter().map(|c| (c.id, c.late)).collect();
    for t in plan.tasks.iter().filter(|t| t.start.is_some_and(|s| s <= horizon)).take(60) {
        let m = t.member_id.and_then(|id| members.get(&id));
        let start = t.start.unwrap_or(today);
        let urg = if late.get(&t.commission_id) == Some(&true) { 80 } else if start <= today { 55 } else { 30 - (start - today).num_days().min(7) };
        add(t.commission_id, urg, json!({"kind": "task", "id": t.id, "text": t.title, "member": m.map(|m| m.0.clone()), "color": m.and_then(|m| m.1.clone()),
            "hours": t.hours, "when": if start <= today { "hoy".to_string() } else { day(&start.to_string()) }}));
    }

    // Orden: urgencia y entrega más cercana.
    let mut out: Vec<(i64, Value)> = groups
        .into_iter()
        .map(|(cid, g)| {
            let c = comms.get(&cid);
            let due = c.and_then(|c| c.3.clone());
            let dd = due.as_deref().and_then(schema::parse_date).map(|d| (d - today).num_days());
            let urg = g.urgency + dd.map(|d| if d < 0 { 40 } else if d <= 3 { 25 } else if d <= 7 { 10 } else { 0 }).unwrap_or(0) + if late.get(&cid) == Some(&true) { 20 } else { 0 };
            (urg, json!({"commission_id": if cid == 0 { Value::Null } else { json!(cid) }, "title": c.map(|c| c.0.clone()).unwrap_or_else(|| "Sin comisión asociada".into()),
                "client": c.and_then(|c| c.1.clone()), "status": c.map(|c| label(&c.2)), "due": due, "days_left": dd, "late": late.get(&cid) == Some(&true), "items": g.items}))
        })
        .collect();
    out.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1["days_left"].as_i64().unwrap_or(999).cmp(&b.1["days_left"].as_i64().unwrap_or(999))));
    let todo: Vec<Value> = out.into_iter().map(|x| x.1).collect();

    // Comisiones (activas y finalizadas) con su próxima acción.
    let next_of: HashMap<i64, String> = todo
        .iter()
        .filter_map(|g| Some((g["commission_id"].as_i64()?, g["items"][0]["text"].as_str()?.to_string())))
        .collect();
    let mut list: Vec<Value> = comms
        .iter()
        .map(|(id, c)| {
            json!({"id": id, "title": c.0, "client": c.1, "status": c.2, "status_label": label(&c.2), "due": c.3, "priority": c.4, "progress": c.5,
                "open": open(&c.2), "late": late.get(id) == Some(&true), "next": next_of.get(id), "discord": c.8.is_some()})
        })
        .collect();
    list.sort_by(|a, b| a["due"].as_str().unwrap_or("9999").cmp(b["due"].as_str().unwrap_or("9999")));
    let upcoming: Vec<Value> = list
        .iter()
        .filter(|c| c["open"] == true && c["due"].as_str().and_then(schema::parse_date).is_some_and(|d| d <= today + Duration::days(14)))
        .map(|c| json!({"id": c["id"], "title": c["title"], "due": c["due"], "label": day(c["due"].as_str().unwrap_or("")), "late": c["late"],
            "days_left": c["due"].as_str().and_then(schema::parse_date).map(|d| (d - today).num_days())}))
        .collect();

    // Qué ha cambiado desde la última visita (actividad real, en frases).
    let mut changes = Vec::new();
    if let Some(since) = since {
        let mut q = conn.prepare("SELECT at, entity, entity_id, action, detail FROM activity_log WHERE at > ? ORDER BY id DESC LIMIT 200")?;
        let rows: Vec<(String, String, Option<i64>, String, Option<String>)> =
            q.query_map([since], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?.collect::<Result<_, _>>()?;
        let title_of = |id: Option<i64>| id.and_then(|i| comms.get(&i).map(|c| c.0.clone()));
        for (at, ent, id, action, detail) in rows {
            let d: Value = detail.and_then(|x| serde_json::from_str(&x).ok()).unwrap_or(Value::Null);
            let text = match (ent.as_str(), action.as_str()) {
                ("commissions", "create") => format!("Nueva comisión «{}»", d["title"].as_str().map(String::from).or(title_of(id)).unwrap_or_default()),
                ("commissions", "update") if d.get("status").is_some() => {
                    format!("«{}» pasó a {}", title_of(id).unwrap_or_default(), label(d["status"][1].as_str().unwrap_or("")).to_lowercase())
                }
                ("commissions", "update") if d.get("price").is_some() || d.get("due_date").is_some() => format!("Se actualizaron el precio o la entrega de «{}»", title_of(id).unwrap_or_default()),
                ("tasks", "update") if d["done"][1] == true => format!("Tarea terminada: {}", conn.query_row("SELECT title FROM tasks WHERE id = ?", [id.unwrap_or(0)], |r| r.get::<_, String>(0)).unwrap_or_default()),
                ("clients", "create") => format!("Nuevo cliente: {}", d["title"].as_str().unwrap_or("")),
                ("payments", "create") => "Se registró un pago".into(),
                _ => continue,
            };
            changes.push(json!({"at": at, "text": text}));
        }
        changes.dedup_by(|a, b| a["text"] == b["text"]);
        changes.truncate(12);
    }
    let active = list.iter().filter(|c| c["open"] == true).count();
    let attention: usize = todo.iter().map(|g| g["items"].as_array().map(|a| a.iter().filter(|i| i["kind"] != "task").count()).unwrap_or(0)).sum();
    let week = upcoming.iter().filter(|u| u["days_left"].as_i64().is_some_and(|d| d <= 7)).count();
    Ok(json!({"date": today, "active": active, "attention": attention, "upcoming_week": week, "todo": todo, "commissions": list, "upcoming": upcoming, "waiting": waiting, "changes": changes}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_todo_grouped_and_ordered() {
        let c = crate::db::open_memory().unwrap();
        crate::fx::record(&c, rust_decimal::Decimal::new(195, 1), "manual", None, "2026-11-01").unwrap();
        let today = schema::today();
        let soon = (today + Duration::days(2)).to_string();
        let o = crate::tools::execute(&c, "create_commission", &json!({"title": "Lyric Nova", "price": "80", "currency": "USD", "due_date": soon, "pending_info": ["Fecha de entrega por confirmar", "letra final"], "tasks": [{"title": "Animación de letras", "hours": 4}]})).unwrap();
        let cid = o.result["commission_id"].as_i64().unwrap();
        crate::tools::execute(&c, "create_commission", &json!({"title": "Sin prisa", "tasks": [{"title": "Boceto", "hours": 2}]})).unwrap();
        crate::tools::execute(&c, "register_payment_claim", &json!({"commission_id": cid, "amount": "40", "currency": "USD", "method": "paypal"})).unwrap();
        c.execute("INSERT INTO ai_runs (id, source, input, mode, status, created_at) VALUES (1, 'chat', 'x', 'automatic', 'needs_approval', '2026-01-01')", []).unwrap();
        c.execute(
            "INSERT INTO ai_actions (run_id, seq, tool, args, args_hash, status, created_at, updated_at) VALUES (1, 1, 'update_commission', ?, 'h', 'proposed', 'x', 'x')",
            [json!({"commission_id": cid, "price": "48"}).to_string()],
        )
        .unwrap();
        let s = summary(&c, today, Some("2000-01-01T00:00:00")).unwrap();
        let first = &s["todo"][0];
        assert_eq!(first["title"], "Lyric Nova", "la entrega más urgente va primero");
        let texts: Vec<&str> = first["items"].as_array().unwrap().iter().filter_map(|i| i["text"].as_str()).collect();
        assert!(texts.contains(&"Cambiar el precio acordado de $80.00 USD a $48.00 USD"), "{texts:?}");
        assert!(texts.iter().any(|t| t.starts_with("Verificar el pago de $40.00 USD")));
        assert!(texts.contains(&"Confirmar la fecha de entrega") && texts.contains(&"Pedir al cliente: letra final"));
        assert!(!s.to_string().contains("update_commission"), "nunca nombres técnicos");
        assert_eq!((s["active"].as_u64(), s["upcoming_week"].as_u64()), (Some(2), Some(1)));
        assert!(s["changes"].as_array().unwrap().iter().any(|x| x["text"].as_str().unwrap_or("").starts_with("Nueva comisión")));
        assert_eq!(s["commissions"].as_array().unwrap().iter().find(|x| x["id"] == cid).unwrap()["next"], json!("Cambiar el precio acordado de $80.00 USD a $48.00 USD"));
    }
}
