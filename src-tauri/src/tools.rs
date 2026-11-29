//! Herramientas del agente. Cada una declara su JSON Schema, se valida aquí y se ejecuta con la misma capa
//! validada que usa la interfaz (`schema::save`). El modelo nunca ve SQL ni rutas de archivos.
//! Toda escritura devuelve datos para deshacerla y algunas se marcan como sensibles (requieren confirmación).
use crate::error::*;
use crate::schema::{self, ListQuery};
use crate::{domain, finance, money, planner, production, settings, stats};
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

pub struct ToolDef {
    pub name: &'static str,
    pub write: bool,
    pub description: &'static str,
    pub params: Value,
}

fn t(k: &str) -> Value {
    json!({ "type": k })
}
fn d(k: &str, desc: &str) -> Value {
    json!({ "type": k, "description": desc })
}
fn en(vals: &[&str]) -> Value {
    json!({ "type": "string", "enum": vals })
}
fn strs() -> Value {
    json!({ "type": "array", "items": { "type": "string" } })
}
fn obj(props: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": props, "required": required, "additionalProperties": false })
}

const DATE: &str = "YYYY-MM-DD";
const PRIORITY: &[&str] = &["low", "normal", "high", "urgent"];
const STATUS: &[&str] = &["received", "pending_confirmation", "awaiting_payment", "queued", "in_progress", "in_review", "changes_requested", "paused", "finished", "delivered", "cancelled"];
const METHODS: &[&str] = &["paypal", "vgen", "stripe", "bank_transfer", "mercado_pago", "other"];

fn commission_fields() -> Map<String, Value> {
    let v = json!({
        "title": t("string"), "category_id": t("integer"), "subcategory": t("string"), "description": t("string"),
        "price": d("string", "decimal amount, e.g. \"80.00\""), "currency": en(&["USD", "MXN"]), "deposit": d("string", "required deposit amount"),
        "due_date": d("string", DATE), "start_date": d("string", DATE), "est_hours": t("number"), "video_seconds": t("integer"),
        "complexity": en(&["low", "medium", "high"]), "priority": en(PRIORITY), "status": en(STATUS), "revisions_included": t("integer"),
        "materials": en(&["unknown", "missing", "partial", "ready"]), "awaiting_client": t("boolean"), "member_id": t("integer"),
    });
    v.as_object().unwrap().clone()
}

pub fn defs() -> Vec<ToolDef> {
    let mut create_c = commission_fields();
    create_c.insert("client_id".into(), d("integer", "existing client id (use find_client/create_client first)"));
    create_c.insert("refs".into(), d("array", "reference URLs"));
    create_c.insert("pending_info".into(), d("array", "missing non-essential info to ask the client"));
    create_c.insert("notes".into(), t("string"));
    create_c.insert(
        "tasks".into(),
        json!({"type": "array", "description": "custom production tasks; omit to use the category template",
               "items": obj(json!({"title": t("string"), "hours": t("number"), "skill": t("string"), "member_id": t("integer")}), &["title"])}),
    );
    create_c.get_mut("refs").unwrap()["items"] = t("string");
    create_c.get_mut("pending_info").unwrap()["items"] = t("string");
    let mut update_c = commission_fields();
    update_c.insert("commission_id".into(), t("integer"));
    update_c.insert("revisions_used".into(), t("integer"));
    for k in ["notes_append", "pending_info_add", "pending_info_remove", "refs_add"] {
        update_c.insert(k.into(), if k == "notes_append" { t("string") } else { strs() });
    }
    vec![
        ToolDef { name: "find_client", write: false, description: "Search existing clients by name, Discord, email or VGen handle. Always call before create_client.", params: obj(json!({"query": t("string")}), &["query"]) },
        ToolDef { name: "create_client", write: true, description: "Create a client. If a matching client exists it is returned instead (no duplicates).", params: obj(json!({"name": t("string"), "discord": t("string"), "email": t("string"), "vgen": t("string"), "country": t("string"), "timezone": t("string"), "currency": en(&["USD", "MXN"]), "payment_method": en(METHODS), "notes": t("string")}), &["name"]) },
        ToolDef { name: "update_client", write: true, description: "Update client fields.", params: obj(json!({"client_id": t("integer"), "name": t("string"), "discord": t("string"), "email": t("string"), "vgen": t("string"), "country": t("string"), "timezone": t("string"), "currency": en(&["USD", "MXN"]), "payment_method": en(METHODS), "notes_append": t("string")}), &["client_id"]) },
        ToolDef { name: "find_commission", write: false, description: "Find commissions by words in title, client name or task names (ranked), or get full details (tasks with ids, payments, notes) with commission_id.", params: obj(json!({"query": t("string"), "client_id": t("integer"), "commission_id": t("integer"), "status_group": en(&["open", "finished", "cancelled", "all"])}), &[]) },
        ToolDef { name: "create_commission", write: true, description: "Register a new commission. Tasks come from the category template unless `tasks` is given. Missing est_hours is estimated from history. Returns the existing one if it is a duplicate.", params: obj(Value::Object(create_c), &["title"]) },
        ToolDef { name: "update_commission", write: true, description: "Update a commission. Changing an agreed price, a promised due date or cancelling requires user confirmation (it will be queued automatically).", params: obj(Value::Object(update_c), &["commission_id"]) },
        ToolDef { name: "categorize_commission", write: true, description: "Set category/subcategory/complexity; apply_template generates the category's tasks if it has none. suggest_new_category only reports a suggestion.", params: obj(json!({"commission_id": t("integer"), "category_id": t("integer"), "subcategory": t("string"), "complexity": en(&["low", "medium", "high"]), "apply_template": t("boolean"), "suggest_new_category": t("string")}), &["commission_id"]) },
        ToolDef { name: "create_task", write: true, description: "Add a task or subtask (parent_task_id) to a commission.", params: obj(json!({"commission_id": t("integer"), "title": t("string"), "hours": t("number"), "skill": t("string"), "member_id": t("integer"), "parent_task_id": t("integer"), "depends_on": d("integer", "task id that must finish first"), "due_date": d("string", DATE), "notes": t("string"), "done": t("boolean")}), &["commission_id", "title"]) },
        ToolDef { name: "update_task", write: true, description: "Edit a task.", params: obj(json!({"task_id": t("integer"), "title": t("string"), "hours": t("number"), "skill": t("string"), "depends_on": t("integer"), "due_date": d("string", DATE), "notes_append": t("string")}), &["task_id"]) },
        ToolDef { name: "complete_task", write: true, description: "Mark a task (and its subtasks) as done, or reopen it with done=false. Progress is recalculated.", params: obj(json!({"task_id": t("integer"), "done": t("boolean")}), &["task_id"]) },
        ToolDef { name: "assign_team_member", write: true, description: "Assign a team member to specific tasks (task_ids), to tasks whose title contains title_contains, or to a whole commission.", params: obj(json!({"member_id": t("integer"), "commission_id": t("integer"), "task_ids": {"type": "array", "items": t("integer")}, "title_contains": t("string")}), &["member_id"]) },
        ToolDef { name: "get_team_availability", write: false, description: "Team members, skills, weekly hours, temporary availability and planned load.", params: obj(json!({}), &[]) },
        ToolDef { name: "set_availability", write: true, description: "Temporary limit of working hours per day for a member (or the whole team if member_id is omitted), e.g. 'this week only 1 hour a day'. Use 0 for days off.", params: obj(json!({"member_id": t("integer"), "start_date": d("string", DATE), "end_date": d("string", DATE), "hours_per_day": t("number"), "note": t("string")}), &["start_date", "end_date", "hours_per_day"]) },
        ToolDef { name: "update_member", write: true, description: "Change a member's regular weekly schedule (7 numbers Monday..Sunday), weekly maximum or skills.", params: obj(json!({"member_id": t("integer"), "weekday_hours": {"type": "array", "items": t("number")}, "max_week_hours": t("number"), "skills": strs()}), &["member_id"]) },
        ToolDef { name: "schedule_task", write: true, description: "Plan a task for a day (internal plan, never the client due date).", params: obj(json!({"task_id": t("integer"), "date": d("string", DATE), "member_id": t("integer")}), &["task_id", "date"]) },
        ToolDef { name: "reschedule_task", write: true, description: "Move a planned task to another day (internal plan only).", params: obj(json!({"task_id": t("integer"), "date": d("string", DATE), "member_id": t("integer")}), &["task_id", "date"]) },
        ToolDef { name: "check_new_commission_fit", write: false, description: "Deterministic check: can the team take a new job of N hours for a due date without delaying existing deliveries? Use it for any 'can we accept / will we make it' question instead of calculating yourself.", params: obj(json!({"hours": t("number"), "due_date": d("string", DATE), "priority": en(PRIORITY), "skill": t("string")}), &["hours"]) },
        ToolDef { name: "get_workload", write: false, description: "Deterministic production plan: remaining hours, projected finish vs due date, member load, late projects and realistic proposals.", params: obj(json!({}), &[]) },
        ToolDef { name: "organize_schedule", write: true, description: "Run the deterministic planner and save task assignments and planned days for all open work. Due dates are never changed. Optional target_date reports what would not finish by then.", params: obj(json!({"target_date": d("string", DATE)}), &[]) },
        ToolDef { name: "get_pending_payments", write: false, description: "Balances still to collect and unverified payment claims.", params: obj(json!({}), &[]) },
        ToolDef { name: "register_payment_claim", write: true, description: "Record a payment the client says they made. It is stored as UNVERIFIED (never confirmed) until the user checks it.", params: obj(json!({"commission_id": t("integer"), "amount": d("string", "decimal"), "currency": en(&["USD", "MXN"]), "method": en(METHODS), "date": d("string", DATE), "kind": en(&["deposit", "payment", "final"]), "evidence": t("string")}), &["commission_id", "amount", "currency", "method"]) },
        ToolDef { name: "create_reminder", write: true, description: "Schedule a reminder notification.", params: obj(json!({"title": t("string"), "due_at": d("string", "YYYY-MM-DDTHH:MM"), "commission_id": t("integer"), "member_id": t("integer"), "notes": t("string")}), &["title", "due_at"]) },
        ToolDef { name: "calculate_project_estimate", write: false, description: "Estimate hours from our real history (category, video length, complexity). Marked provisional when there is little history.", params: obj(json!({"category_id": t("integer"), "video_seconds": t("integer"), "complexity": en(&["low", "medium", "high"])}), &[]) },
        ToolDef { name: "generate_daily_summary", write: false, description: "Today's data: tasks per member, priorities, available time, problems, info to request from clients, finances.", params: obj(json!({}), &[]) },
        ToolDef { name: "generate_weekly_summary", write: false, description: "This week's data: completed projects, progress, hours, income, pending payments, upcoming deliveries, capacity.", params: obj(json!({}), &[]) },
        ToolDef { name: "detect_deadline_conflicts", write: false, description: "Late or at-risk deliveries, same-day deliveries, deliveries on blocked days, with proposals.", params: obj(json!({}), &[]) },
        ToolDef { name: "get_project_history", write: false, description: "Past finished projects (hours, price, revisions) and per-category statistics.", params: obj(json!({"client_id": t("integer"), "category_id": t("integer"), "limit": t("integer")}), &[]) },
        ToolDef { name: "record_change_request", write: true, description: "Register a client change request on a commission: note, optional new tasks, revision count. If extra_work is true it flags it as out of the original budget and creates a reminder to send an additional quote.", params: obj(json!({"commission_id": t("integer"), "summary": t("string"), "is_revision": t("boolean"), "extra_work": t("boolean"), "new_tasks": strs(), "new_references": strs()}), &["commission_id", "summary"]) },
        ToolDef { name: "get_discord_tickets", write: false, description: "Discord tickets with their client, linked commission and processing state. Filter: unanswered (clients waiting for a reply), without_commission (tickets not linked to any commission), attention (processing problems) or all.", params: obj(json!({"filter": en(&["unanswered", "without_commission", "attention", "all"])}), &[]) },
        // Solo escribe metadatos del ticket (no datos del negocio): se ejecuta siempre, también en modo supervisado.
        ToolDef { name: "link_discord_ticket", write: false, description: "Finish every Discord ticket item with this: link the ticket to its client and commission and store the cumulative summary, missing information, problems and who must act next.", params: obj(json!({"ticket_id": t("integer"), "client_id": t("integer"), "commission_id": t("integer"), "summary": t("string"), "missing_info": strs(), "problems": strs(), "waiting_on": en(&["client", "team", "none"])}), &["ticket_id", "summary"]) },
    ]
    .into_iter()
    .map(|mut d| {
        // Los nulos se aceptan en cualquier campo opcional.
        let req: Vec<String> = d.params["required"].as_array().unwrap().iter().filter_map(|v| v.as_str().map(String::from)).collect();
        if let Some(props) = d.params["properties"].as_object_mut() {
            for (k, v) in props.iter_mut() {
                if !req.contains(k) {
                    if let Some(ty) = v["type"].as_str().map(String::from) {
                        v["type"] = json!([ty, "null"]);
                    }
                }
            }
        }
        d
    })
    .collect()
}

pub fn def(name: &str) -> Option<ToolDef> {
    defs().into_iter().find(|d| d.name == name)
}

/// Formato de herramientas para OpenRouter.
pub fn openrouter_tools() -> Value {
    Value::Array(defs().iter().map(|d| json!({"type": "function", "function": {"name": d.name, "description": d.description, "parameters": d.params}})).collect())
}

fn type_ok(v: &Value, ty: &str) -> bool {
    match ty {
        "string" => v.is_string(),
        "integer" => v.as_i64().is_some() || v.as_f64().is_some_and(|f| f.fract() == 0.0),
        "number" => v.is_number(),
        "boolean" => v.is_boolean(),
        "array" => v.is_array(),
        "object" => v.is_object(),
        "null" => v.is_null(),
        _ => false,
    }
}

/// Validación JSON Schema (subconjunto usado aquí): tipos, requeridos, enums, sin propiedades extra.
pub fn validate(schema: &Value, v: &Value, path: &str) -> Result<(), String> {
    let types: Vec<&str> = match &schema["type"] {
        Value::String(s) => vec![s.as_str()],
        Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
        _ => vec![],
    };
    if !types.is_empty() && !types.iter().any(|t| type_ok(v, t)) {
        return Err(format!("{path}: se esperaba {}", types.join(" o ")));
    }
    if let (Some(e), false) = (schema["enum"].as_array(), v.is_null()) {
        if !e.contains(v) {
            return Err(format!("{path}: valor no permitido {v}"));
        }
    }
    if let (Some(props), Some(o)) = (schema["properties"].as_object(), v.as_object()) {
        for k in o.keys() {
            if !props.contains_key(k) {
                return Err(format!("{path}: argumento desconocido «{k}»"));
            }
        }
        for r in schema["required"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            if o.get(r).is_none_or(|x| x.is_null()) {
                return Err(format!("{path}: falta «{r}»"));
            }
        }
        for (k, x) in o {
            validate(&props[k], x, &format!("{path}.{k}"))?;
        }
    }
    if let (Some(items), Some(a)) = (schema.get("items"), v.as_array()) {
        if a.len() > 60 {
            return Err(format!("{path}: demasiados elementos"));
        }
        for (i, x) in a.iter().enumerate() {
            validate(items, x, &format!("{path}[{i}]"))?;
        }
    }
    Ok(())
}

// ---------- Utilidades ----------

fn s<'a>(a: &'a Value, k: &str) -> Option<&'a str> {
    a.get(k).and_then(Value::as_str).map(str::trim).filter(|x| !x.is_empty())
}
fn i(a: &Value, k: &str) -> Option<i64> {
    a.get(k).and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))
}
fn b(a: &Value, k: &str) -> Option<bool> {
    a.get(k).and_then(Value::as_bool)
}
fn list(a: &Value, k: &str) -> Vec<String> {
    a.get(k).and_then(Value::as_array).map(|v| v.iter().filter_map(|x| x.as_str().map(|s| s.trim().to_string())).filter(|x| !x.is_empty()).collect()).unwrap_or_default()
}
fn ent(n: &str) -> &'static schema::Entity {
    schema::entity(n).expect("entidad")
}
fn row(conn: &Connection, e: &str, id: i64) -> R<Value> {
    schema::get(conn, ent(e), id)?.ok_or_else(|| AppError(format!("No existe {e} con id {id}.")))
}
fn copy(a: &Value, keys: &[&str]) -> Map<String, Value> {
    let mut m = Map::new();
    for k in keys {
        if let Some(v) = a.get(*k).filter(|v| !v.is_null()) {
            m.insert((*k).into(), match v {
                Value::Number(n) if n.is_f64() => json!(n.to_string()),
                x => x.clone(),
            });
        }
    }
    m
}
fn today() -> String {
    schema::today().to_string()
}
fn norm(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Crea y devuelve (id, deshacer).
pub fn create(conn: &Connection, e: &str, data: Map<String, Value>) -> R<(i64, Value)> {
    let id = schema::save(conn, ent(e), &data)?;
    Ok((id, json!({"op": "create", "entity": e, "id": id})))
}

/// Actualiza y devuelve el registro de deshacer con valores previos y nuevos.
pub fn update(conn: &Connection, e: &str, id: i64, mut data: Map<String, Value>) -> R<Value> {
    let old = row(conn, e, id)?;
    data.insert("id".into(), json!(id));
    schema::save(conn, ent(e), &data)?;
    let new = row(conn, e, id)?;
    let keys: Vec<&String> = data.keys().filter(|k| *k != "id").collect();
    let pick = |r: &Value| Value::Object(keys.iter().map(|k| ((*k).clone(), r[k.as_str()].clone())).collect());
    Ok(json!({"op": "update", "entity": e, "id": id, "before": pick(&old), "after": pick(&new)}))
}

fn batch(items: Vec<Value>) -> Value {
    json!({"op": "batch", "items": items})
}

/// Deshace un cambio si nadie lo modificó después.
pub fn undo(conn: &Connection, u: &Value) -> R<()> {
    match u["op"].as_str() {
        Some("create") => {
            let e = ent(u["entity"].as_str().unwrap_or(""));
            let id = u["id"].as_i64().unwrap_or(0);
            if schema::get(conn, e, id)?.is_some_and(|r| r.get("deleted_at").is_none_or(|d| d.is_null())) {
                schema::delete(conn, e, id)?;
            }
            Ok(())
        }
        Some("update") => {
            let e = u["entity"].as_str().unwrap_or("");
            let id = u["id"].as_i64().unwrap_or(0);
            let cur = row(conn, e, id)?;
            for (k, v) in u["after"].as_object().into_iter().flatten() {
                if &cur[k.as_str()] != v {
                    return err(format!("«{k}» cambió después de esta acción; no se deshace para no perder ese cambio."));
                }
            }
            let mut m = u["before"].as_object().cloned().unwrap_or_default();
            m.insert("id".into(), json!(id));
            schema::save(conn, ent(e), &m)?;
            Ok(())
        }
        Some("batch") => {
            for x in u["items"].as_array().into_iter().flatten().rev() {
                undo(conn, x)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

// ---------- Reglas de confirmación ----------

/// Motivo por el que una acción necesita confirmación aunque el modo sea automático.
pub fn sensitive(conn: &Connection, name: &str, a: &Value) -> R<Option<String>> {
    if name != "update_commission" {
        return Ok(None);
    }
    let Some(id) = i(a, "commission_id") else { return Ok(None) };
    let Ok(c) = row(conn, "commissions", id) else { return Ok(None) };
    if s(a, "status") == Some("cancelled") && c["status"] != "cancelled" {
        return Ok(Some(format!("Cancelar la comisión «{}»", c["title"].as_str().unwrap_or(""))));
    }
    if let (Some(new), Some(old)) = (s(a, "price"), c["price"].as_str()) {
        if money::parse_dec(new).ok() != money::parse_dec(old).ok() {
            return Ok(Some(format!("Cambiar el precio acordado de {old} a {new}")));
        }
    }
    if let (Some(new), Some(old)) = (s(a, "currency"), c["currency"].as_str()) {
        if new != old && c["price"].is_string() {
            return Ok(Some(format!("Cambiar la moneda del precio acordado de {old} a {new}")));
        }
    }
    if let (Some(new), Some(old)) = (s(a, "due_date"), c["due_date"].as_str()) {
        if new != old {
            return Ok(Some(format!("Cambiar la fecha de entrega prometida del {old} al {new}")));
        }
    }
    Ok(None)
}

// ---------- Ejecución ----------

#[derive(Debug)]
pub struct Outcome {
    pub result: Value,
    pub undo: Option<Value>,
}

fn out(result: Value, undo: Option<Value>) -> R<Outcome> {
    Ok(Outcome { result, undo })
}

pub fn execute(conn: &Connection, name: &str, a: &Value) -> R<Outcome> {
    let def = def(name).ok_or_else(|| AppError(format!("Herramienta desconocida: {name}")))?;
    validate(&def.params, a, name).map_err(AppError)?;
    match name {
        "find_client" => out(json!({"clients": find_client(conn, s(a, "query").unwrap_or(""))?}), None),
        "create_client" => create_client(conn, a),
        "update_client" => {
            let id = i(a, "client_id").unwrap();
            let mut m = copy(a, &["name", "discord", "email", "vgen", "country", "timezone", "currency", "payment_method"]);
            if let Some(n) = s(a, "notes_append") {
                let old = row(conn, "clients", id)?["notes"].as_str().unwrap_or("").to_string();
                m.insert("notes".into(), json!(format!("{old}\n[{}] {n}", today()).trim().to_string()));
            }
            let u = update(conn, "clients", id, m)?;
            out(json!({"updated": id}), Some(u))
        }
        "find_commission" => match i(a, "commission_id") {
            Some(id) => out(commission_detail(conn, id)?, None),
            None => out(json!({"commissions": find_commissions(conn, s(a, "query"), i(a, "client_id"), s(a, "status_group").unwrap_or("open"))?}), None),
        },
        "create_commission" => create_commission(conn, a),
        "update_commission" => update_commission(conn, a),
        "categorize_commission" => {
            let id = i(a, "commission_id").unwrap();
            let m = copy(a, &["category_id", "subcategory", "complexity"]);
            let mut undos = Vec::new();
            if !m.is_empty() {
                undos.push(update(conn, "commissions", id, m)?);
            }
            let mut created = 0;
            if b(a, "apply_template") == Some(true) {
                let c = row(conn, "commissions", id)?;
                let n: i64 = conn.query_row("SELECT COUNT(*) FROM tasks WHERE commission_id = ?", [id], |r| r.get(0))?;
                if let (Some(cat), 0) = (c["category_id"].as_i64(), n) {
                    domain::apply_template(conn, id, cat)?;
                    let mut st = conn.prepare("SELECT id FROM tasks WHERE commission_id = ?")?;
                    let ids: Vec<i64> = st.query_map([id], |r| r.get(0))?.collect::<Result<_, _>>()?;
                    created = ids.len();
                    undos.extend(ids.into_iter().map(|t| json!({"op": "create", "entity": "tasks", "id": t})));
                }
            }
            let note = s(a, "suggest_new_category").map(|n| format!("Sugerencia de categoría nueva «{n}» (no se creó; créala en Configuración si la quieres)."));
            out(json!({"updated": id, "tasks_created": created, "note": note}), Some(batch(undos)))
        }
        "create_task" => {
            let cid = i(a, "commission_id").unwrap();
            row(conn, "commissions", cid)?;
            let title = s(a, "title").unwrap();
            let parent = i(a, "parent_task_id");
            let dup: Option<i64> = conn
                .query_row(
                    "SELECT id FROM tasks WHERE commission_id = ?1 AND lower(title) = lower(?2) AND parent_id IS ?3",
                    rusqlite::params![cid, title, parent],
                    |r| r.get(0),
                )
                .ok();
            if let Some(id) = dup {
                return out(json!({"task_id": id, "existed": true}), None);
            }
            let mut m = copy(a, &["commission_id", "title", "hours", "skill", "member_id", "depends_on", "due_date", "notes", "done"]);
            m.insert("parent_id".into(), json!(parent));
            let n: i64 = conn.query_row("SELECT COUNT(*) FROM tasks WHERE commission_id = ?", [cid], |r| r.get(0))?;
            m.insert("sort".into(), json!(n));
            let (id, u) = create(conn, "tasks", m)?;
            out(json!({"task_id": id}), Some(u))
        }
        "update_task" => {
            let id = i(a, "task_id").unwrap();
            let mut m = copy(a, &["title", "hours", "skill", "depends_on", "due_date"]);
            if let Some(n) = s(a, "notes_append") {
                let old = row(conn, "tasks", id)?["notes"].as_str().unwrap_or("").to_string();
                m.insert("notes".into(), json!(format!("{old}\n{n}").trim().to_string()));
            }
            let u = update(conn, "tasks", id, m)?;
            out(json!({"updated": id}), Some(u))
        }
        "complete_task" => {
            let id = i(a, "task_id").unwrap();
            let done = b(a, "done").unwrap_or(true);
            let mut undos = vec![update(conn, "tasks", id, json!({"done": done}).as_object().unwrap().clone())?];
            if done {
                let mut st = conn.prepare("SELECT id FROM tasks WHERE parent_id = ? AND done = 0")?;
                let subs: Vec<i64> = st.query_map([id], |r| r.get(0))?.collect::<Result<_, _>>()?;
                for sid in subs {
                    undos.push(update(conn, "tasks", sid, json!({"done": true}).as_object().unwrap().clone())?);
                }
            }
            let t = row(conn, "tasks", id)?;
            let p: i64 = conn.query_row("SELECT progress FROM commissions WHERE id = ?", [t["commission_id"].as_i64().unwrap_or(0)], |r| r.get(0))?;
            out(json!({"task_id": id, "title": t["title"], "done": done, "commission_progress": p}), Some(batch(undos)))
        }
        "assign_team_member" => assign(conn, a),
        "get_team_availability" => out(team(conn)?, None),
        "set_availability" => {
            let m = copy(a, &["member_id", "start_date", "end_date", "hours_per_day", "note"]);
            let (id, u) = create(conn, "availability", m)?;
            out(json!({"availability_id": id, "note": "El planificador ya usa esta disponibilidad."}), Some(u))
        }
        "update_member" => {
            let id = i(a, "member_id").unwrap();
            let mut m = copy(a, &["max_week_hours", "skills"]);
            if let Some(w) = a.get("weekday_hours").filter(|v| !v.is_null()) {
                m.insert("weekday_hours".into(), w.clone());
            }
            let u = update(conn, "members", id, m)?;
            out(json!({"updated": id}), Some(u))
        }
        "schedule_task" | "reschedule_task" => {
            let id = i(a, "task_id").unwrap();
            let date = s(a, "date").unwrap();
            let mut m = Map::new();
            m.insert("scheduled_date".into(), json!(date));
            if let Some(mid) = i(a, "member_id") {
                m.insert("member_id".into(), json!(mid));
            }
            let u = update(conn, "tasks", id, m)?;
            let t = row(conn, "tasks", id)?;
            let due: Option<String> = conn.query_row("SELECT due_date FROM commissions WHERE id = ?", [t["commission_id"].as_i64().unwrap_or(0)], |r| r.get(0))?;
            let warning = due.filter(|d| date > d.as_str()).map(|d| format!("Ojo: queda después de la entrega prometida ({d})."));
            out(json!({"task_id": id, "scheduled_date": date, "warning": warning}), Some(u))
        }
        "check_new_commission_fit" => {
            let h = a["hours"].as_f64().unwrap_or(0.0);
            if !(0.0..=2000.0).contains(&h) {
                return err("Horas fuera de rango.");
            }
            let p = match s(a, "priority") {
                Some("urgent") => 0,
                Some("high") => 1,
                Some("low") => 3,
                _ => 2,
            };
            out(production::can_accept(conn, schema::today(), h, s(a, "due_date").and_then(schema::parse_date), p, s(a, "skill").map(String::from))?, None)
        }
        "get_workload" => out(workload(conn)?, None),
        "organize_schedule" => organize(conn, s(a, "target_date")),
        "get_pending_payments" => out(pending_payments(conn)?, None),
        "register_payment_claim" => {
            let cid = i(a, "commission_id").unwrap();
            row(conn, "commissions", cid)?;
            let mut m = copy(a, &["commission_id", "currency", "method", "kind"]);
            m.insert("gross".into(), json!(s(a, "amount").unwrap()));
            m.insert("date".into(), json!(s(a, "date").map(String::from).unwrap_or_else(today)));
            m.insert("confirmed".into(), json!(false));
            m.insert("notes".into(), json!(format!("Pago declarado por el cliente, SIN VERIFICAR. {}", s(a, "evidence").unwrap_or(""))));
            let (id, u) = create(conn, "payments", m)?;
            out(json!({"payment_id": id, "confirmed": false, "note": "Queda como estimado hasta que el usuario lo verifique."}), Some(u))
        }
        "create_reminder" => {
            let title = s(a, "title").unwrap();
            let due = s(a, "due_at").unwrap();
            let due_n = schema::parse_dt(due).map(schema::fmt_dt).ok_or("due_at inválido")?;
            let dup: Option<i64> = conn.query_row("SELECT id FROM reminders WHERE lower(title) = lower(?) AND due_at = ? AND deleted_at IS NULL", [title, due_n.as_str()], |r| r.get(0)).ok();
            if let Some(id) = dup {
                return out(json!({"reminder_id": id, "existed": true}), None);
            }
            let (id, u) = create(conn, "reminders", copy(a, &["title", "due_at", "commission_id", "member_id", "notes"]))?;
            out(json!({"reminder_id": id}), Some(u))
        }
        "calculate_project_estimate" => {
            let e = stats::estimate(conn, i(a, "category_id"), i(a, "video_seconds"), s(a, "complexity"))?;
            let buf = settings::get(conn, "buffer_pct").and_then(|v| v.as_f64()).unwrap_or(20.0);
            out(json!({"estimate": e, "planning_buffer_pct": buf}), None)
        }
        "generate_daily_summary" => out(crate::brief::daily(conn, schema::today())?, None),
        "generate_weekly_summary" => out(crate::brief::weekly(conn, schema::today())?, None),
        "detect_deadline_conflicts" => {
            let (p, members) = production::plan(conn, schema::today())?;
            let cap = planner::capacity(conn, schema::today())?;
            out(json!({
                "late": p.commissions.iter().filter(|c| c.late).collect::<Vec<_>>(),
                "at_risk": p.commissions.iter().filter(|c| !c.late && c.slack_days.is_some_and(|d| d <= 1)).collect::<Vec<_>>(),
                "calendar": planner::conflicts(conn, schema::today(), &cap)?,
                "proposals": production::proposals(&p, &members),
            }), None)
        }
        "get_project_history" => out(history(conn, i(a, "client_id"), i(a, "category_id"), i(a, "limit").unwrap_or(10))?, None),
        "record_change_request" => change_request(conn, a),
        "link_discord_ticket" => out(crate::tickets::link(conn, a)?, None),
        "get_discord_tickets" => {
            let f = s(a, "filter").unwrap_or("all");
            let all = crate::tickets::view(conn, settings::get(conn, "discord_unanswered_hours").and_then(|v| v.as_f64()).unwrap_or(12.0))?;
            let list: Vec<Value> = all
                .into_iter()
                .filter(|t| t["status"] != "ignored" && t["status"] != "deleted")
                .filter(|t| match f {
                    "unanswered" => t["unanswered"] == true,
                    "without_commission" => t["commission_id"].is_null() && t["finished"] != true,
                    "attention" => ["intervention", "partial", "recoverable"].contains(&t["state"].as_str().unwrap_or("")),
                    _ => true,
                })
                .take(40)
                .map(|t| json!({"ticket_id": t["id"], "channel": t["name"], "client": t["client"].as_str().or(t["opener"].as_str()), "commission_id": t["commission_id"],
                    "commission": t["commission_title"], "processing": t["state_label"], "last_client_message": t["last_client_at"], "unanswered": t["unanswered"], "summary": t["summary"]}))
                .collect();
            out(json!({"filter": f, "count": list.len(), "tickets": list}), None)
        }
        _ => err(format!("Herramienta sin implementar: {name}")),
    }
}

fn find_client(conn: &Connection, q: &str) -> R<Vec<Value>> {
    let mut ids: Vec<i64> = Vec::new();
    let (rows, _) = schema::list(conn, ent("clients"), &ListQuery { search: Some(q.into()), limit: Some(5), ..Default::default() })?;
    ids.extend(rows.iter().filter_map(|r| r["id"].as_i64()));
    for d in domain::find_duplicates(conn, None, q, q, q, q)? {
        if let Some(id) = d["id"].as_i64() {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    let mut out = Vec::new();
    for id in ids.into_iter().take(6) {
        let r = row(conn, "clients", id)?;
        let st = domain::client_stats(conn, id)?;
        out.push(json!({"id": id, "name": r["name"], "discord": r["discord"], "email": r["email"], "vgen": r["vgen"],
            "commissions": st["commissions"], "active": st["active"], "balance": st["balance"], "currency": st["currency"]}));
    }
    Ok(out)
}

fn create_client(conn: &Connection, a: &Value) -> R<Outcome> {
    let name = s(a, "name").unwrap();
    let dups = domain::find_duplicates(conn, None, name, s(a, "discord").unwrap_or(""), s(a, "email").unwrap_or(""), s(a, "vgen").unwrap_or(""))?;
    if let Some(d) = dups.first() {
        let id = d["id"].as_i64().unwrap_or(0);
        // Completa datos de contacto que faltaban en el perfil existente, sin duplicarlo.
        let cur = row(conn, "clients", id)?;
        let mut m = Map::new();
        for k in ["discord", "email", "vgen"] {
            if let (Some(v), true) = (s(a, k), cur[k].is_null()) {
                m.insert(k.into(), json!(v));
            }
        }
        let u = if m.is_empty() { None } else { Some(update(conn, "clients", id, m)?) };
        return out(json!({"client_id": id, "existed": true, "matched_by": d["reasons"]}), u);
    }
    let m = copy(a, &["name", "discord", "email", "vgen", "country", "timezone", "currency", "payment_method", "notes"]);
    let (id, u) = create(conn, "clients", m)?;
    out(json!({"client_id": id, "existed": false}), Some(u))
}

fn status_group(g: &str) -> Option<Vec<&'static str>> {
    match g {
        "open" => Some(vec!["received", "pending_confirmation", "awaiting_payment", "queued", "in_progress", "in_review", "changes_requested", "paused"]),
        "finished" => Some(vec!["finished", "delivered"]),
        "cancelled" => Some(vec!["cancelled"]),
        _ => None,
    }
}

pub fn find_commissions(conn: &Connection, q: Option<&str>, client: Option<i64>, group: &str) -> R<Vec<Value>> {
    let mut filters = Map::new();
    if let Some(sg) = status_group(group) {
        filters.insert("status".into(), json!(sg));
    }
    if let Some(c) = client {
        filters.insert("client_id".into(), json!(c));
    }
    let e = ent("commissions");
    let mut score: BTreeMap<i64, i64> = BTreeMap::new();
    let toks: Vec<String> = q.unwrap_or("").split(|c: char| !c.is_alphanumeric()).filter(|t| t.chars().count() >= 3).map(|t| t.to_lowercase()).take(8).collect();
    if toks.is_empty() {
        let (rows, _) = schema::list(conn, e, &ListQuery { filters: filters.clone(), order: Some("updated_at".into()), desc: Some(true), limit: Some(10), ..Default::default() })?;
        for r in rows {
            score.insert(r["id"].as_i64().unwrap_or(0), 1);
        }
    }
    for tk in &toks {
        let (rows, _) = schema::list(conn, e, &ListQuery { filters: filters.clone(), search: Some(tk.clone()), limit: Some(20), ..Default::default() })?;
        for r in rows {
            *score.entry(r["id"].as_i64().unwrap_or(0)).or_default() += 3;
        }
        let pat = format!("%{tk}%");
        let mut st = conn.prepare(
            "SELECT DISTINCT c.id FROM commissions c LEFT JOIN clients cl ON cl.id = c.client_id LEFT JOIN tasks t ON t.commission_id = c.id
             WHERE c.deleted_at IS NULL AND (lower(cl.name) LIKE ?1 OR lower(cl.discord) LIKE ?1 OR lower(t.title) LIKE ?1)",
        )?;
        let hits: Vec<i64> = st.query_map([&pat], |r| r.get(0))?.collect::<Result<_, _>>()?;
        for id in hits {
            *score.entry(id).or_default() += 2;
        }
    }
    let mut ranked: Vec<(i64, i64)> = score.into_iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then(b.0.cmp(&a.0)));
    let mut outv = Vec::new();
    let sg = status_group(group);
    for (id, sc) in ranked.into_iter().take(8) {
        let Some(r) = schema::get(conn, e, id)? else { continue };
        if !r["deleted_at"].is_null() || sg.as_ref().is_some_and(|g| !g.contains(&r["status"].as_str().unwrap_or(""))) || client.is_some_and(|c| r["client_id"].as_i64() != Some(c)) {
            continue;
        }
        let client: Option<String> = r["client_id"].as_i64().and_then(|c| conn.query_row("SELECT name FROM clients WHERE id = ?", [c], |x| x.get(0)).ok());
        outv.push(json!({"id": id, "code": r["code"], "title": r["title"], "client": client, "status": r["status"], "due_date": r["due_date"],
            "price": r["price"], "currency": r["currency"], "progress": r["progress"], "match_score": sc}));
    }
    Ok(outv)
}

fn trunc(v: &Value, n: usize) -> Value {
    match v.as_str() {
        Some(s) if s.chars().count() > n => json!(format!("{}…", s.chars().take(n).collect::<String>())),
        _ => v.clone(),
    }
}

pub fn commission_detail(conn: &Connection, id: i64) -> R<Value> {
    let mut rows = vec![row(conn, "commissions", id)?];
    domain::enrich(conn, ent("commissions"), &mut rows)?;
    let c = &rows[0];
    let mut st = conn.prepare(
        "SELECT t.id, t.title, t.done, t.hours, t.parent_id, m.name, t.scheduled_date, t.skill, t.depends_on FROM tasks t
         LEFT JOIN members m ON m.id = t.member_id WHERE t.commission_id = ? ORDER BY t.parent_id IS NOT NULL, t.sort, t.id LIMIT 80",
    )?;
    let tasks: Vec<Value> = st
        .query_map([id], |r| {
            Ok(json!({"id": r.get::<_, i64>(0)?, "title": r.get::<_, String>(1)?, "done": r.get::<_, i64>(2)? != 0, "hours": r.get::<_, Option<String>>(3)?,
                "parent": r.get::<_, Option<i64>>(4)?, "member": r.get::<_, Option<String>>(5)?, "scheduled": r.get::<_, Option<String>>(6)?,
                "skill": r.get::<_, Option<String>>(7)?, "depends_on": r.get::<_, Option<i64>>(8)?}))
        })?
        .collect::<Result<_, _>>()?;
    let member: Option<String> = c["member_id"].as_i64().and_then(|m| conn.query_row("SELECT name FROM members WHERE id = ?", [m], |r| r.get(0)).ok());
    Ok(json!({
        "id": id, "code": c["code"], "title": c["title"], "client_id": c["client_id"], "client": c["client_name"], "category_id": c["category_id"], "category": c["category_name"],
        "subcategory": c["subcategory"], "status": c["status"], "priority": c["priority"], "price": c["price"], "currency": c["currency"], "deposit": c["deposit"],
        "due_date": c["due_date"], "start_date": c["start_date"], "est_hours": c["est_hours"], "worked_hours": (c["worked_seconds"].as_f64().unwrap_or(0.0) / 360.0).round() / 10.0,
        "video_seconds": c["video_seconds"], "complexity": c["complexity"], "materials": c["materials"], "awaiting_client": c["awaiting_client"],
        "pending_info": c["pending_info"], "revisions_included": c["revisions_included"], "revisions_used": c["revisions_used"], "progress": c["progress"],
        "member": member, "finance": {"status": c["fin"]["status_label"], "paid": c["fin"]["paid"], "balance": c["fin"]["balance"], "unconfirmed": c["fin"]["unconfirmed"]},
        "description": trunc(&c["description"], 900), "notes": trunc(&c["notes"], 700), "refs": c["refs"], "tasks": tasks,
    }))
}

fn create_commission(conn: &Connection, a: &Value) -> R<Outcome> {
    let title = s(a, "title").unwrap();
    let client = i(a, "client_id");
    // Duplicado: misma persona y mismo título entre comisiones abiertas.
    let open = find_commissions(conn, Some(title), client, "open")?;
    if let Some(dup) = open.iter().find(|c| norm(c["title"].as_str().unwrap_or("")) == norm(title) && (client.is_none() || c["client"].is_string())) {
        return out(json!({"commission_id": dup["id"], "existed": true, "hint": "Ya existe; usa update_commission para cambios."}), None);
    }
    let mut m = copy(a, &[
        "title", "client_id", "category_id", "subcategory", "description", "price", "currency", "deposit", "due_date", "start_date", "est_hours", "video_seconds",
        "complexity", "priority", "status", "revisions_included", "materials", "awaiting_client", "member_id", "notes",
    ]);
    for k in ["refs", "pending_info"] {
        if !list(a, k).is_empty() {
            m.insert(k.into(), json!(list(a, k)));
        }
    }
    let mut estimate = Value::Null;
    if !m.contains_key("est_hours") {
        let e = stats::estimate(conn, i(a, "category_id"), i(a, "video_seconds"), s(a, "complexity"))?;
        if let Some(h) = e.hours {
            m.insert("est_hours".into(), json!(h.to_string()));
        }
        estimate = json!(e);
    }
    let custom: Vec<&Value> = a.get("tasks").and_then(Value::as_array).map(|v| v.iter().collect()).unwrap_or_default();
    let cat = if custom.is_empty() { None } else { m.remove("category_id") };
    let (id, u) = create(conn, "commissions", m)?;
    let mut undos = vec![u];
    if let Some(cat) = cat {
        undos.push(update(conn, "commissions", id, json!({"category_id": cat}).as_object().unwrap().clone())?);
    }
    for (k, t) in custom.iter().enumerate() {
        let mut tm = copy(t, &["title", "hours", "skill", "member_id"]);
        tm.insert("commission_id".into(), json!(id));
        tm.insert("sort".into(), json!(k));
        undos.push(create(conn, "tasks", tm)?.1);
    }
    let c = row(conn, "commissions", id)?;
    let tasks: i64 = conn.query_row("SELECT COUNT(*) FROM tasks WHERE commission_id = ?", [id], |r| r.get(0))?;
    let hint = c["est_hours"].is_null().then_some("Sin historial para estimar: fija est_hours con update_commission (estimación provisional).");
    out(json!({"commission_id": id, "code": c["code"], "tasks_created": tasks, "est_hours": c["est_hours"], "estimate": estimate, "hint": hint}), Some(batch(undos)))
}

fn update_commission(conn: &Connection, a: &Value) -> R<Outcome> {
    let id = i(a, "commission_id").unwrap();
    let cur = row(conn, "commissions", id)?;
    let mut m = copy(a, &[
        "title", "category_id", "subcategory", "description", "price", "currency", "deposit", "due_date", "start_date", "est_hours", "video_seconds", "complexity",
        "priority", "status", "revisions_included", "revisions_used", "materials", "awaiting_client", "member_id",
    ]);
    if let Some(n) = s(a, "notes_append") {
        let old = cur["notes"].as_str().unwrap_or("");
        m.insert("notes".into(), json!(format!("{old}\n[{}] {n}", today()).trim().to_string()));
    }
    let mut pend: Vec<String> = cur["pending_info"].as_array().map(|v| v.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    let (add, rem) = (list(a, "pending_info_add"), list(a, "pending_info_remove"));
    if !add.is_empty() || !rem.is_empty() {
        pend.retain(|p| !rem.iter().any(|r| norm(p).contains(&norm(r)) || norm(r).contains(&norm(p))));
        for x in add {
            if !pend.iter().any(|p| norm(p) == norm(&x)) {
                pend.push(x);
            }
        }
        m.insert("pending_info".into(), json!(pend));
    }
    let refs_add = list(a, "refs_add");
    if !refs_add.is_empty() {
        let mut refs: Vec<String> = cur["refs"].as_array().map(|v| v.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
        for r in refs_add {
            if !refs.contains(&r) {
                refs.push(r);
            }
        }
        m.insert("refs".into(), json!(refs));
    }
    if m.is_empty() {
        return out(json!({"updated": id, "changed": false}), None);
    }
    let u = update(conn, "commissions", id, m)?;
    out(json!({"updated": id, "changed": u["after"]}), Some(u))
}

fn assign(conn: &Connection, a: &Value) -> R<Outcome> {
    let mid = i(a, "member_id").unwrap();
    let mname: String = conn.query_row("SELECT name FROM members WHERE id = ? AND deleted_at IS NULL", [mid], |r| r.get(0)).map_err(|_| AppError(format!("No existe el integrante {mid}.")))?;
    let mut ids: Vec<i64> = a.get("task_ids").and_then(Value::as_array).map(|v| v.iter().filter_map(Value::as_i64).collect()).unwrap_or_default();
    let cid = i(a, "commission_id");
    let mut undos = Vec::new();
    if let (Some(c), Some(q)) = (cid, s(a, "title_contains")) {
        let mut st = conn.prepare("SELECT id FROM tasks WHERE commission_id = ? AND lower(title) LIKE ? AND done = 0")?;
        let found: Vec<i64> = st.query_map(rusqlite::params![c, format!("%{}%", q.to_lowercase())], |r| r.get(0))?.collect::<Result<_, _>>()?;
        if found.is_empty() {
            return err(format!("No hay tareas abiertas que contengan «{q}» en la comisión {c}. Créala con create_task si hace falta."));
        }
        ids.extend(found);
    } else if let (Some(c), true) = (cid, ids.is_empty()) {
        undos.push(update(conn, "commissions", c, json!({"member_id": mid}).as_object().unwrap().clone())?);
        let mut st = conn.prepare("SELECT id FROM tasks WHERE commission_id = ? AND done = 0 AND parent_id IS NULL")?;
        ids = st.query_map([c], |r| r.get(0))?.collect::<Result<_, _>>()?;
    }
    if ids.is_empty() && undos.is_empty() {
        return err("Indica task_ids, commission_id o commission_id + title_contains.");
    }
    for t in &ids {
        undos.push(update(conn, "tasks", *t, json!({"member_id": mid}).as_object().unwrap().clone())?);
    }
    out(json!({"member": mname, "tasks_assigned": ids}), Some(batch(undos)))
}

fn team(conn: &Connection) -> R<Value> {
    let (p, members) = production::plan(conn, schema::today())?;
    let mut st = conn.prepare("SELECT member_id, start_date, end_date, hours_per_day, note FROM availability WHERE deleted_at IS NULL AND end_date >= ?")?;
    let av: Vec<Value> = st
        .query_map([today()], |r| Ok(json!({"member_id": r.get::<_, Option<i64>>(0)?, "from": r.get::<_, String>(1)?, "to": r.get::<_, String>(2)?, "hours_per_day": r.get::<_, String>(3)?, "note": r.get::<_, Option<String>>(4)?})))?
        .collect::<Result<_, _>>()?;
    Ok(json!({
        "members": members.iter().map(|m| {
            let l = p.members.iter().find(|x| x.id == m.id);
            json!({"id": m.id, "name": m.name, "skills": m.skills, "weekday_hours_mon_sun": m.weekday, "max_week_hours": m.max_week,
                "today_capacity": l.map(|l| l.today_capacity), "assigned_open_hours": l.map(|l| l.assigned_hours),
                "weeks_planned_vs_capacity": l.map(|l| l.weeks.clone())})
        }).collect::<Vec<_>>(),
        "temporary_availability": av,
    }))
}

fn without_estimate(conn: &Connection) -> R<Vec<Value>> {
    let mut st = conn.prepare(
        "SELECT c.id, c.title FROM commissions c LEFT JOIN categories cat ON cat.id = c.category_id WHERE c.deleted_at IS NULL AND c.archived = 0
         AND c.status NOT IN ('finished','delivered','cancelled','paused') AND c.est_hours IS NULL AND cat.est_hours IS NULL
         AND NOT EXISTS (SELECT 1 FROM tasks t WHERE t.commission_id = c.id AND t.hours IS NOT NULL)",
    )?;
    let v = st.query_map([], |r| Ok(json!({"id": r.get::<_, i64>(0)?, "title": r.get::<_, String>(1)?})))?.collect::<Result<_, _>>()?;
    Ok(v)
}

fn workload(conn: &Connection) -> R<Value> {
    let (p, members) = production::plan(conn, schema::today())?;
    Ok(json!({
        "today": p.today,
        "commissions": p.commissions,
        "members": p.members.iter().map(|m| json!({"id": m.id, "name": m.name, "assigned_hours": m.assigned_hours, "today_capacity": m.today_capacity, "today": m.today, "weeks": m.weeks})).collect::<Vec<_>>(),
        "unschedulable_tasks": p.unschedulable.len(),
        "proposals": production::proposals(&p, &members),
        "without_estimate": without_estimate(conn)?,
        "note": "Las horas incluyen el margen de imprevistos/render configurado. Las comisiones sin estimación no se pueden planificar: fija est_hours.",
    }))
}

fn organize(conn: &Connection, target: Option<&str>) -> R<Outcome> {
    let (p, members) = production::plan(conn, schema::today())?;
    let mut undos = Vec::new();
    for t in p.tasks.iter().filter(|t| t.id > 0) {
        let cur = row(conn, "tasks", t.id)?;
        let mut m = Map::new();
        if cur["member_id"].is_null() && t.member_id.is_some() {
            m.insert("member_id".into(), json!(t.member_id));
        }
        let sd = t.start.map(|d| d.to_string());
        if cur["scheduled_date"].as_str().map(String::from) != sd {
            m.insert("scheduled_date".into(), json!(sd));
        }
        if !m.is_empty() {
            undos.push(update(conn, "tasks", t.id, m)?);
        }
    }
    let target = target.and_then(schema::parse_date);
    let miss: Vec<Value> = match target {
        Some(td) => p.commissions.iter().filter(|c| c.projected_finish.is_none_or(|f| f > td)).map(|c| json!({"id": c.id, "title": c.title, "projected_finish": c.projected_finish})).collect(),
        None => vec![],
    };
    let mname = |id: Option<i64>| id.and_then(|i| members.iter().find(|m| m.id == i)).map(|m| m.name.clone());
    out(
        json!({
            "tasks_updated": undos.len(),
            "commissions": p.commissions,
            "assignments": p.tasks.iter().filter(|t| t.auto_assigned).map(|t| json!({"task": t.title, "commission": t.commission, "member": mname(t.member_id)})).collect::<Vec<_>>(),
            "not_finishing_by_target": miss,
            "without_estimate": without_estimate(conn)?,
            "proposals": production::proposals(&p, &members),
        }),
        Some(batch(undos)),
    )
}

pub fn pending_payments(conn: &Connection) -> R<Value> {
    let display = settings::display_ccy(conn);
    let rate = crate::fx::effective(conn)?;
    let mut st = conn.prepare("SELECT c.id, c.code, c.title, cl.name, c.due_date, c.status FROM commissions c LEFT JOIN clients cl ON cl.id = c.client_id WHERE c.deleted_at IS NULL AND c.status != 'cancelled'")?;
    let rows: Vec<(i64, String, String, Option<String>, Option<String>, String)> =
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?.collect::<Result<_, _>>()?;
    let mut items = Vec::new();
    let (mut total, mut unconfirmed) = (rust_decimal::Decimal::ZERO, rust_decimal::Decimal::ZERO);
    for (id, code, title, client, due, status) in rows {
        let f = finance::commission_summary(conn, id)?;
        if f.balance.is_zero() && f.unconfirmed.is_zero() {
            continue;
        }
        // Sin tipo de cambio registrado solo se pueden sumar los importes que ya están en la moneda de visualización.
        if f.currency == display || rate.is_some() {
            let r = rate.unwrap_or(rust_decimal::Decimal::ONE);
            total += money::convert(f.balance, f.currency, display, r)?;
            unconfirmed += money::convert(f.unconfirmed, f.currency, display, r)?;
        }
        items.push(json!({"commission_id": id, "code": code, "title": title, "client": client, "status": status, "due_date": due,
            "balance": money::s2(f.balance), "unverified_claims": money::s2(f.unconfirmed), "currency": f.currency, "financial_status": f.status_label}));
    }
    Ok(json!({
        "display_currency": display,
        "total_to_collect": money::s2(total),
        "of_which_client_says_paid_unverified": money::s2(unconfirmed),
        "to_collect_if_claims_are_verified": money::s2(total - unconfirmed),
        "note": "total_to_collect ya excluye solo lo confirmado; los pagos declarados no cuentan hasta verificarlos.",
        "items": items,
    }))
}

fn history(conn: &Connection, client: Option<i64>, cat: Option<i64>, limit: i64) -> R<Value> {
    let mut filters = Map::new();
    filters.insert("status".into(), json!(["finished", "delivered"]));
    if let Some(c) = client {
        filters.insert("client_id".into(), json!(c));
    }
    if let Some(c) = cat {
        filters.insert("category_id".into(), json!(c));
    }
    let (mut rows, _) = schema::list(conn, ent("commissions"), &ListQuery { filters, order: Some("updated_at".into()), desc: Some(true), limit: Some(limit.clamp(1, 30)), ..Default::default() })?;
    domain::enrich(conn, ent("commissions"), &mut rows)?;
    let items: Vec<Value> = rows
        .iter()
        .map(|c| json!({"id": c["id"], "title": c["title"], "client": c["client_name"], "category": c["category_name"], "price": c["price"], "currency": c["currency"],
            "worked_hours": (c["worked_seconds"].as_f64().unwrap_or(0.0) / 360.0).round() / 10.0, "est_hours": c["est_hours"], "revisions": c["revisions_used"], "delivered": c["updated_at"]}))
        .collect();
    Ok(json!({"projects": items, "stats": stats::history(conn)?}))
}

fn change_request(conn: &Connection, a: &Value) -> R<Outcome> {
    let id = i(a, "commission_id").unwrap();
    let c = row(conn, "commissions", id)?;
    let summary = s(a, "summary").unwrap();
    let extra = b(a, "extra_work") == Some(true);
    let mut m = Map::new();
    let tag = if extra { "Cambio FUERA del presupuesto original" } else { "Cambio solicitado" };
    m.insert("notes".into(), json!(format!("{}\n[{}] {tag}: {summary}", c["notes"].as_str().unwrap_or(""), today()).trim().to_string()));
    if b(a, "is_revision") == Some(true) {
        m.insert("revisions_used".into(), json!(c["revisions_used"].as_i64().unwrap_or(0) + 1));
    }
    if ["in_review", "finished", "delivered"].contains(&c["status"].as_str().unwrap_or("")) {
        m.insert("status".into(), json!("changes_requested"));
    }
    let refs = list(a, "new_references");
    if !refs.is_empty() {
        let mut cur: Vec<String> = c["refs"].as_array().map(|v| v.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
        cur.extend(refs.into_iter().filter(|r| r.starts_with("http")));
        cur.dedup();
        m.insert("refs".into(), json!(cur));
    }
    let mut undos = vec![update(conn, "commissions", id, m)?];
    let mut created = Vec::new();
    for t in list(a, "new_tasks") {
        let o = execute(conn, "create_task", &json!({"commission_id": id, "title": t}))?;
        if let Some(u) = o.undo {
            undos.push(u);
        }
        created.push(o.result["task_id"].clone());
    }
    let mut warning = Value::Null;
    if extra {
        let due = schema::fmt_dt((schema::today() + chrono::Duration::days(1)).and_hms_opt(10, 0, 0).unwrap());
        let (rid, u) = create(conn, "reminders", json!({"title": format!("Enviar cotización adicional: {}", c["title"].as_str().unwrap_or("")), "due_at": due, "commission_id": id, "notes": summary}).as_object().unwrap().clone())?;
        undos.push(u);
        warning = json!(format!("Trabajo adicional fuera del presupuesto original: sugiere al usuario enviar una cotización adicional (recordatorio {rid})."));
    }
    let revs = (c["revisions_included"].as_i64(), c["revisions_used"].as_i64().unwrap_or(0) + i64::from(b(a, "is_revision") == Some(true)));
    let over = matches!(revs, (Some(inc), used) if used > inc);
    out(json!({"commission_id": id, "tasks_created": created, "warning": warning, "revisions_exceeded": over}), Some(batch(undos)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    fn setup() -> Connection {
        let c = db::open_memory().unwrap();
        crate::fx::record(&c, rust_decimal::Decimal::from(20), "manual", None, "2026-11-01").unwrap();
        c
    }
    fn run(c: &Connection, name: &str, a: Value) -> Value {
        execute(c, name, &a).unwrap_or_else(|e| panic!("{name}: {e}")).result
    }

    #[test]
    fn every_tool_has_valid_schema_and_is_implemented() {
        let ds = defs();
        assert!(ds.len() >= 22);
        for d in &ds {
            assert_eq!(d.params["type"], "object", "{}", d.name);
            assert_eq!(d.params["additionalProperties"], false);
        }
        let c = setup();
        c.execute("INSERT INTO discord_tickets (channel_id, guild_id, name, created_at, updated_at) VALUES ('1', '1', 't', 'x', 'x')", []).unwrap();
        for d in ds.iter().filter(|d| !d.write) {
            let args = match d.name { "find_client" => json!({"query": "x"}), "check_new_commission_fit" => json!({"hours": 5}), "link_discord_ticket" => json!({"ticket_id": 1, "summary": "x"}), _ => json!({}) };
            assert!(execute(&c, d.name, &args).is_ok(), "{} falla", d.name);
        }
    }

    #[test]
    fn validation_rejects_bad_args() {
        let c = setup();
        assert!(execute(&c, "create_client", &json!({})).unwrap_err().0.contains("falta «name»"));
        assert!(execute(&c, "create_client", &json!({"name": "x", "sql": "DROP"})).unwrap_err().0.contains("desconocido"));
        assert!(execute(&c, "create_commission", &json!({"title": "x", "priority": "asap"})).is_err());
        assert!(execute(&c, "create_commission", &json!({"title": "x", "due_date": "mañana"})).is_err(), "Rust valida fechas");
        assert!(execute(&c, "delete_everything", &json!({})).is_err());
    }

    #[test]
    fn client_and_commission_are_not_duplicated() {
        let c = setup();
        let a = run(&c, "create_client", json!({"name": "Luna VT", "discord": "@luna_vt"}));
        let b2 = run(&c, "create_client", json!({"name": "luna", "discord": "luna_vt", "email": "luna@x.com"}));
        assert_eq!(a["client_id"], b2["client_id"]);
        assert_eq!(b2["existed"], true);
        assert_eq!(row(&c, "clients", a["client_id"].as_i64().unwrap()).unwrap()["email"], "luna@x.com", "completa datos faltantes");
        let cat: i64 = c.query_row("SELECT id FROM categories WHERE name = 'Lyric Video básico'", [], |r| r.get(0)).unwrap();
        let x = run(&c, "create_commission", json!({"title": "Lyric video Starlight", "client_id": a["client_id"], "category_id": cat, "price": "80", "currency": "USD", "due_date": "2026-12-20", "video_seconds": 180}));
        assert_eq!(x["tasks_created"], 8);
        let y = run(&c, "create_commission", json!({"title": "Lyric Video - Starlight", "client_id": a["client_id"]}));
        assert_eq!((y["existed"].clone(), y["commission_id"].clone()), (json!(true), x["commission_id"].clone()));
    }

    #[test]
    fn sensitive_changes_and_undo() {
        let c = setup();
        let x = run(&c, "create_commission", json!({"title": "MV", "price": "100", "currency": "USD", "due_date": "2026-12-20"}));
        let id = x["commission_id"].as_i64().unwrap();
        assert!(sensitive(&c, "update_commission", &json!({"commission_id": id, "price": "120"})).unwrap().is_some());
        assert!(sensitive(&c, "update_commission", &json!({"commission_id": id, "price": "100.00"})).unwrap().is_none());
        assert!(sensitive(&c, "update_commission", &json!({"commission_id": id, "due_date": "2026-12-24"})).unwrap().is_some());
        assert!(sensitive(&c, "update_commission", &json!({"commission_id": id, "status": "cancelled"})).unwrap().is_some());
        assert!(sensitive(&c, "update_commission", &json!({"commission_id": id, "priority": "high", "notes_append": "x"})).unwrap().is_none());
        let o = execute(&c, "update_commission", &json!({"commission_id": id, "priority": "high", "pending_info_add": ["letra final"]})).unwrap();
        assert_eq!(row(&c, "commissions", id).unwrap()["priority"], "high");
        undo(&c, o.undo.as_ref().unwrap()).unwrap();
        let r = row(&c, "commissions", id).unwrap();
        assert_eq!((r["priority"].as_str(), r["pending_info"].as_array().unwrap().len()), (Some("normal"), 0));
        // Si el usuario lo cambió después, no se pisa.
        let o = execute(&c, "update_commission", &json!({"commission_id": id, "priority": "urgent"})).unwrap();
        schema::save(&c, ent("commissions"), json!({"id": id, "priority": "low"}).as_object().unwrap()).unwrap();
        assert!(undo(&c, o.undo.as_ref().unwrap()).is_err());
        // Deshacer una creación la manda a la papelera.
        undo(&c, &x["commission_id"].as_i64().map(|_| json!({"op": "create", "entity": "commissions", "id": id})).unwrap()).unwrap();
        assert!(!row(&c, "commissions", id).unwrap()["deleted_at"].is_null());
    }

    #[test]
    fn tasks_assignment_completion_and_scope() {
        let c = setup();
        let cat: i64 = c.query_row("SELECT id FROM categories WHERE name = 'Minecraft Cinematic'", [], |r| r.get(0)).unwrap();
        let x = run(&c, "create_commission", json!({"title": "Clematis", "category_id": cat, "due_date": "2026-12-23", "est_hours": 30, "revisions_included": 1}));
        let id = x["commission_id"].as_i64().unwrap();
        let f = run(&c, "find_commission", json!({"query": "ya terminé de animar a clematis"}));
        assert_eq!(f["commissions"][0]["id"], id, "encuentra por palabras sueltas");
        let partner: i64 = c.query_row("SELECT id FROM members WHERE is_owner = 0 LIMIT 1", [], |r| r.get(0)).unwrap();
        let asg = run(&c, "assign_team_member", json!({"member_id": partner, "commission_id": id, "title_contains": "cámaras"}));
        assert_eq!(asg["tasks_assigned"].as_array().unwrap().len(), 1);
        let task: i64 = c.query_row("SELECT id FROM tasks WHERE commission_id = ? AND title = 'Animación'", [id], |r| r.get(0)).unwrap();
        run(&c, "create_task", json!({"commission_id": id, "title": "Cabello", "parent_task_id": task}));
        let done = run(&c, "complete_task", json!({"task_id": task}));
        assert!(done["commission_progress"].as_i64().unwrap() > 0);
        let open_subs: i64 = c.query_row("SELECT COUNT(*) FROM tasks WHERE parent_id = ? AND done = 0", [task], |r| r.get(0)).unwrap();
        assert_eq!(open_subs, 0);
        let ch = run(&c, "record_change_request", json!({"commission_id": id, "summary": "Cambiar la escena final por un atardecer", "is_revision": true, "extra_work": true, "new_tasks": ["Rehacer escena final"]}));
        assert!(ch["warning"].as_str().unwrap().contains("cotización adicional"));
        let rem: i64 = c.query_row("SELECT COUNT(*) FROM reminders", [], |r| r.get(0)).unwrap();
        assert_eq!(rem, 1);
        let detail = run(&c, "find_commission", json!({"commission_id": id}));
        assert!(detail["notes"].as_str().unwrap().contains("FUERA del presupuesto"));
    }

    #[test]
    fn new_job_fit_is_split_across_the_team() {
        let c = setup();
        let mon = schema::parse_date("2026-11-30").unwrap();
        let dec4 = schema::parse_date("2026-12-04");
        // 30 h + 20% = 36 h → 18 h por persona a 4 h/día → termina el viernes 4.
        let ok = production::can_accept(&c, mon, 30.0, dec4, 2, None).unwrap();
        assert_eq!(ok["feasible"], true, "{ok}");
        assert_eq!(ok["split_between"].as_array().unwrap().len(), 2);
        let no = production::can_accept(&c, mon, 50.0, dec4, 2, None).unwrap();
        assert_eq!(no["feasible"], false);
    }

    #[test]
    fn pending_in_display_currency_without_any_rate() {
        let c = db::open_memory().unwrap();
        run(&c, "create_commission", json!({"title": "Neon Rain", "price": "7000", "currency": "MXN"}));
        assert_eq!(pending_payments(&c).unwrap()["total_to_collect"], "7000.00");
    }

    #[test]
    fn payment_claim_is_never_confirmed_and_schedule_respects_due_dates() {
        let c = setup();
        let x = run(&c, "create_commission", json!({"title": "VTuber rig", "category_id": c.query_row("SELECT id FROM categories WHERE name = 'Rigging'", [], |r| r.get::<_, i64>(0)).unwrap(), "price": "200", "currency": "USD", "due_date": "2026-12-05", "est_hours": 10}));
        let id = x["commission_id"].as_i64().unwrap();
        run(&c, "register_payment_claim", json!({"commission_id": id, "amount": "100", "currency": "USD", "method": "paypal", "evidence": "ya te pagué"}));
        let f = finance::commission_summary(&c, id).unwrap();
        assert_eq!((f.status, money::s2(f.unconfirmed)), ("unverified", "100.00".to_string()));
        let p = run(&c, "get_pending_payments", json!({}));
        assert_eq!(p["items"][0]["unverified_claims"], "100.00");
        let before = row(&c, "commissions", id).unwrap()["due_date"].clone();
        let o = execute(&c, "organize_schedule", &json!({"target_date": "2026-12-24"})).unwrap();
        assert!(o.result["tasks_updated"].as_u64().unwrap() > 0);
        assert_eq!(row(&c, "commissions", id).unwrap()["due_date"], before, "nunca cambia la fecha prometida");
        let unassigned: i64 = c.query_row("SELECT COUNT(*) FROM tasks WHERE commission_id = ? AND parent_id IS NULL AND member_id IS NULL", [id], |r| r.get(0)).unwrap();
        assert_eq!(unassigned, 0);
        undo(&c, o.undo.as_ref().unwrap()).unwrap();
        let scheduled: i64 = c.query_row("SELECT COUNT(*) FROM tasks WHERE commission_id = ? AND scheduled_date IS NOT NULL", [id], |r| r.get(0)).unwrap();
        assert_eq!(scheduled, 0);
        let av = run(&c, "set_availability", json!({"start_date": "2026-11-30", "end_date": "2026-12-06", "hours_per_day": 1, "note": "solo 1 h"}));
        assert!(av["availability_id"].is_i64());
    }
}
