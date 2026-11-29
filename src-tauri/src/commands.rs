//! Comandos expuestos a la interfaz. Toda la lógica vive en los módulos; aquí solo se orquesta.
use crate::ai;
use crate::error::*;
use crate::money::{self, Ccy};
use crate::schema::{self, ListQuery};
use crate::{db, domain, export, finance, fx, paypal, planner, quotes, secrets, settings, timer};
use rusqlite::Connection;
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub use crate::state::AppState;

pub type St<'a> = &'a AppState;

fn listed(conn: &Connection, e: &schema::Entity, q: &ListQuery) -> R<Value> {
    let (mut rows, total) = schema::list(conn, e, q)?;
    domain::enrich(conn, e, &mut rows)?;
    Ok(json!({ "rows": rows, "total": total }))
}

fn one(conn: &Connection, e: &schema::Entity, id: i64) -> R<Value> {
    let mut rows = vec![schema::get(conn, e, id)?.ok_or("El registro no existe.")?];
    domain::enrich(conn, e, &mut rows)?;
    Ok(rows.remove(0))
}

// ---------- Genéricos ----------


pub fn schema_get() -> Value {
    json!({ "entities": schema::ENTITIES, "fin_status": finance::FIN_STATUS })
}

pub fn entity_list(st: St, entity: String, query: Option<ListQuery>) -> R<Value> {
    let c = st.conn()?;
    listed(&c, schema::entity(&entity)?, &query.unwrap_or_default())
}

pub fn entity_get(st: St, entity: String, id: i64) -> R<Value> {
    let c = st.conn()?;
    one(&c, schema::entity(&entity)?, id)
}

pub fn entity_save(st: St, entity: String, data: Map<String, Value>) -> R<Value> {
    let c = st.conn()?;
    let e = schema::entity(&entity)?;
    let tx = c.unchecked_transaction()?;
    let id = schema::save(&tx, e, &data)?;
    tx.commit()?;
    one(&c, e, id)
}

pub fn entity_delete(st: St, entity: String, id: i64) -> R<()> {
    let c = st.conn()?;
    let tx = c.unchecked_transaction()?;
    schema::delete(&tx, schema::entity(&entity)?, id)?;
    tx.commit()?;
    Ok(())
}

pub fn entity_restore(st: St, entity: String, id: i64) -> R<()> {
    let c = st.conn()?;
    schema::restore(&c, schema::entity(&entity)?, id)
}

pub fn entity_purge(st: St, entity: String, id: i64) -> R<()> {
    let c = st.conn()?;
    let tx = c.unchecked_transaction()?;
    schema::purge(&tx, schema::entity(&entity)?, id)?;
    tx.commit()?;
    Ok(())
}

pub fn search(st: St, q: String) -> R<Value> {
    let c = st.conn()?;
    let mut out = Map::new();
    for name in ["commissions", "clients", "quotes"] {
        let e = schema::entity(name)?;
        let lq = ListQuery { search: Some(q.clone()), limit: Some(8), ..Default::default() };
        let (rows, _) = schema::list(&c, e, &lq)?;
        out.insert(name.into(), Value::Array(rows));
    }
    Ok(Value::Object(out))
}

// ---------- Comisiones y clientes ----------

pub fn commission_duplicate(st: St, id: i64) -> R<i64> {
    let c = st.conn()?;
    domain::duplicate_commission(&c, id)
}

/// El equipo confirma que las tareas pendientes de una comisión finalizada sí se hicieron (queda en el historial).
pub fn commission_confirm_tasks(st: St, id: i64) -> R<i64> {
    let c = st.conn()?;
    let tx = c.unchecked_transaction()?;
    let n = tx.execute("UPDATE tasks SET done = 1, updated_at = ? WHERE commission_id = ? AND done = 0", rusqlite::params![schema::now(), id])?;
    schema::log(&tx, "commissions", id, "tareas confirmadas por el equipo", json!({"tasks_completed": n}))?;
    domain::recompute_progress(&tx, id)?;
    tx.commit()?;
    Ok(n as i64)
}

pub fn commission_apply_template(st: St, id: i64) -> R<()> {
    let c = st.conn()?;
    let (cat, n): (Option<i64>, i64) =
        c.query_row("SELECT category_id, (SELECT COUNT(*) FROM tasks WHERE commission_id = ?1) FROM commissions WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let cat = cat.ok_or("Asigna primero una categoría.")?;
    if n > 0 {
        return err("La comisión ya tiene tareas.");
    }
    let tx = c.unchecked_transaction()?;
    domain::apply_template(&tx, id, cat)?;
    tx.commit()?;
    Ok(())
}

pub fn client_duplicates(st: St, id: Option<i64>, name: Option<String>, discord: Option<String>, email: Option<String>, vgen: Option<String>) -> R<Vec<Value>> {
    let c = st.conn()?;
    let s = |o: &Option<String>| o.clone().unwrap_or_default();
    domain::find_duplicates(&c, id, &s(&name), &s(&discord), &s(&email), &s(&vgen))
}

// ---------- Dashboard y finanzas ----------

pub fn dashboard(st: St, period: Option<String>) -> R<Value> {
    let c = st.conn()?;
    let mut d = finance::dashboard(&c, settings::display_ccy(&c), period.as_deref().unwrap_or("month"), schema::today())?;
    let ov = planner::overview(&c, schema::today())?;
    d["planner"] = ov;
    Ok(d)
}

pub fn finance_stats(st: St, from: String, to: String, period: Option<String>) -> R<Value> {
    let c = st.conn()?;
    let f = schema::parse_date(&from).ok_or("Fecha inicial inválida.")?;
    let t = schema::parse_date(&to).ok_or("Fecha final inválida.")?;
    finance::stats(&c, f, t, settings::display_ccy(&c), period.as_deref().unwrap_or("month"))
}

pub fn commission_finance(st: St, id: i64) -> R<Value> {
    let c = st.conn()?;
    Ok(serde_json::to_value(finance::commission_summary(&c, id)?)?)
}

fn load_profile(c: &Connection, id: i64) -> R<paypal::Profile> {
    let e = schema::entity("fee_profiles")?;
    let r = schema::get(c, e, id)?.ok_or("Perfil de tarifas inexistente.")?;
    let d = |k: &str| money::col(r[k].as_str().map(String::from));
    Ok(paypal::Profile {
        id,
        name: r["name"].as_str().unwrap_or("").into(),
        method: r["method"].as_str().unwrap_or("").into(),
        pct: d("pct"),
        fixed_mxn: d("fixed_mxn"),
        fixed_usd: d("fixed_usd"),
        intl_pct: d("intl_pct"),
        fx_pct: d("fx_pct"),
        vat_pct: d("vat_pct"),
        source_url: r["source_url"].as_str().map(String::from),
        source_date: r["source_date"].as_str().map(String::from),
    })
}

#[derive(Deserialize)]
pub struct CalcReq {
    pub mode: String,
    pub profile_id: Option<i64>,
    pub amount: String,
    pub currency: String,
    #[serde(default)]
    pub international: bool,
    #[serde(default)]
    pub convert: bool,
    pub rate: Option<String>,
    pub deposit_pct: Option<String>,
    pub observed_rate: Option<String>,
}

pub fn paypal_calc(st: St, req: CalcReq) -> R<Value> {
    let c = st.conn()?;
    let amount = money::parse_dec(&req.amount)?;
    let ccy = Ccy::parse(&req.currency)?;
    let rate = match req.rate.as_deref().filter(|s| !s.trim().is_empty()) {
        Some(r) => Some(money::parse_dec(r)?),
        None => fx::effective(&c)?,
    };
    let other = if ccy == Ccy::USD { Ccy::MXN } else { Ccy::USD };
    let conv = if req.convert {
        Some((other, rate.ok_or("No hay tipo de cambio: escríbelo o actualízalo en Divisas.")?))
    } else {
        None
    };
    let profile = |c: &Connection| -> R<paypal::Profile> { load_profile(c, req.profile_id.ok_or("Elige un perfil de tarifas.")?) };
    let v = match req.mode.as_str() {
        "receive" => serde_json::to_value(paypal::forward(&profile(&c)?, amount, ccy, req.international, conv)?)?,
        "charge" => serde_json::to_value(paypal::inverse(&profile(&c)?, amount, ccy, req.international, conv)?)?,
        "split" => {
            let pct = money::parse_dec(req.deposit_pct.as_deref().unwrap_or("50"))?;
            serde_json::to_value(paypal::split(&profile(&c)?, amount, ccy, req.international, pct, conv)?)?
        }
        "compare" => {
            let e = schema::entity("fee_profiles")?;
            let (rows, _) = schema::list(&c, e, &ListQuery { limit: Some(100), ..Default::default() })?;
            let mut out = Vec::new();
            for r in rows {
                let p = load_profile(&c, r["id"].as_i64().unwrap_or(0))?;
                let b = paypal::forward(&p, amount, ccy, req.international, conv)?;
                out.push(json!({"profile": p, "result": b}));
            }
            json!(out)
        }
        "fx" => {
            let r = rate.ok_or("No hay tipo de cambio de referencia.")?;
            let observed = req.observed_rate.as_deref().filter(|s| !s.trim().is_empty()).map(money::parse_dec).transpose()?;
            serde_json::to_value(paypal::fx_impact(&profile(&c)?, amount, ccy, r, observed)?)?
        }
        m => return err(format!("Modo desconocido: {m}")),
    };
    Ok(json!({"mode": req.mode, "result": v, "rate_used": rate.map(|r| r.normalize().to_string()), "estimated": true}))
}

// ---------- Divisas ----------

fn fx_status_of(c: &Connection) -> R<Value> {
    Ok(json!({
        "effective": fx::latest(c, &["reference", "manual"])?,
        "reference": fx::latest(c, &["reference"])?,
        "manual": fx::latest(c, &["manual"])?,
        "paypal": fx::latest(c, &["paypal"])?,
    }))
}

pub fn fx_status(st: St) -> R<Value> {
    fx_status_of(&*st.conn()?)
}

pub async fn fx_refresh(st: St<'_>) -> R<Value> {
    let (rate, date) = fx::fetch(fx::API_URL).await?;
    let c = st.conn()?;
    fx::store_reference(&c, rate, &date)?;
    fx_status_of(&c)
}

pub fn fx_set(st: St, rate: String, kind: String, date: Option<String>) -> R<Value> {
    let c = st.conn()?;
    let d = date.unwrap_or_else(|| schema::today().to_string());
    fx::record(&c, money::parse_dec(&rate)?, &kind, Some(if kind == "paypal" { "PayPal (observado)" } else { "Manual" }), &d)?;
    fx_status_of(&c)
}

pub fn fx_convert(st: St, amount: String, from: String, rate: Option<String>) -> R<Value> {
    let c = st.conn()?;
    let a = money::parse_dec(&amount)?;
    let from = Ccy::parse(&from)?;
    let r = match rate.filter(|s| !s.trim().is_empty()) {
        Some(r) => money::parse_dec(&r)?,
        None => fx::effective(&c)?.ok_or("No hay tipo de cambio registrado.")?,
    };
    let to = if from == Ccy::USD { Ccy::MXN } else { Ccy::USD };
    Ok(json!({"amount": money::s2(a), "from": from, "to": to, "rate": r.normalize().to_string(), "result": money::s2(money::convert(a, from, to, r)?)}))
}

// ---------- Planificación y calendario ----------

pub fn planner_overview(st: St) -> R<Value> {
    planner::overview(&*st.conn()?, schema::today())
}

pub fn planner_accept(st: St, hours: f64, due: Option<String>, priority: Option<String>) -> R<Value> {
    if !(0.0..=10_000.0).contains(&hours) || !hours.is_finite() {
        return err("Horas inválidas.");
    }
    let c = st.conn()?;
    let today = schema::today();
    let due = match due.filter(|d| !d.is_empty()) {
        Some(d) => Some(schema::parse_date(&d).ok_or("Fecha inválida.")?),
        None => None,
    };
    let p = match priority.as_deref() {
        Some("urgent") => 0,
        Some("high") => 1,
        Some("low") => 3,
        _ => 2,
    };
    crate::production::can_accept(&c, today, hours, due, p, None)
}

pub fn calendar(st: St, from: String, to: String) -> R<Value> {
    let c = st.conn()?;
    planner::calendar(&c, schema::parse_date(&from).ok_or("Fecha inválida.")?, schema::parse_date(&to).ok_or("Fecha inválida.")?)
}

pub fn ics_export(st: St, path: String) -> R<()> {
    let s = planner::ics(&*st.conn()?)?;
    std::fs::write(path, s)?;
    Ok(())
}

// ---------- Tiempo ----------

pub fn timer_running(st: St) -> R<Vec<Value>> {
    timer::running(&*st.conn()?)
}

pub fn timer_start(st: St, commission_id: i64, task_id: Option<i64>, member: Option<String>) -> R<i64> {
    timer::start(&*st.conn()?, commission_id, task_id, member)
}

pub fn timer_stop(st: St, id: i64, at: Option<String>) -> R<()> {
    timer::stop(&*st.conn()?, id, at)
}

pub fn time_overlaps(st: St, member: Option<String>, start: String, end: Option<String>, exclude: Option<i64>) -> R<Vec<Value>> {
    timer::overlaps(&*st.conn()?, member.as_deref(), &start, end.as_deref(), exclude)
}

pub fn time_report(st: St, from: String, to: String) -> R<Value> {
    let c = st.conn()?;
    timer::report(&c, &from, &to, settings::display_ccy(&c))
}

// ---------- Cotizaciones ----------

pub fn quote_view(st: St, id: i64) -> R<Value> {
    quotes::view(&*st.conn()?, id)
}

pub fn quote_convert(st: St, id: i64) -> R<i64> {
    quotes::convert(&*st.conn()?, id)
}

// ---------- Configuración, copias y archivos ----------

pub fn settings_get(st: St) -> R<Map<String, Value>> {
    settings::all(&*st.conn()?)
}

pub fn settings_set(st: St, key: String, value: Value) -> R<()> {
    settings::set(&*st.conn()?, &key, &value)
}

pub fn backup_now(st: St) -> R<String> {
    let c = st.conn()?;
    Ok(db::snapshot(&c, &st.backups(), "manual")?.to_string_lossy().into())
}

pub fn backup_list(st: St) -> R<Vec<Value>> {
    db::list_backups(&st.backups())
}

pub fn backup_restore(st: St, path: String) -> R<String> {
    let src = PathBuf::from(&path);
    let mut g = st.db.lock().map_err(|_| AppError("Base de datos bloqueada.".into()))?;
    match g.as_mut() {
        Some(c) => Ok(db::restore(c, &src, &st.backups())?.to_string_lossy().into()),
        None => {
            // Recuperación: la base actual no abre; se aparta y se copia la seleccionada.
            db::validate_backup(&src)?;
            let dbp = st.db_path();
            if dbp.exists() {
                let aside = st.dir.join(format!("mistercommissions-danada-{}.db", chrono::Local::now().format("%Y%m%d-%H%M%S")));
                std::fs::rename(&dbp, &aside)?;
                for ext in ["db-wal", "db-shm"] {
                    let _ = std::fs::remove_file(dbp.with_extension(ext));
                }
            }
            std::fs::copy(&src, &dbp)?;
            *g = Some(db::open(&dbp, &st.backups())?);
            if let Ok(mut e) = st.init_error.lock() {
                *e = None;
            }
            Ok(String::new())
        }
    }
}

pub fn export_csv(st: St, entity: String, path: String) -> R<()> {
    let s = export::csv(&*st.conn()?, &entity)?;
    std::fs::write(path, s)?;
    Ok(())
}

pub fn export_json(st: St, path: String) -> R<()> {
    let v = export::json_all(&*st.conn()?)?;
    std::fs::write(path, serde_json::to_string_pretty(&v)?)?;
    Ok(())
}

fn safe_name(name: &str) -> String {
    let n: String = name.chars().map(|c| if c.is_alphanumeric() || ".-_ ".contains(c) { c } else { '_' }).take(120).collect();
    if n.trim().is_empty() { "archivo".into() } else { n }
}

fn copy_in(st: &AppState, sub: &str, src: &Path) -> R<(PathBuf, String, u64)> {
    let md = std::fs::metadata(src).map_err(|_| AppError("No se encontró el archivo.".into()))?;
    if !md.is_file() {
        return err("Selecciona un archivo.");
    }
    if md.len() > 2 * 1024 * 1024 * 1024 {
        return err("El archivo supera 2 GB.");
    }
    let name = safe_name(&src.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
    let dir = st.dir.join(sub);
    std::fs::create_dir_all(&dir)?;
    let dst = dir.join(format!("{}-{name}", chrono::Local::now().format("%Y%m%d%H%M%S%3f")));
    std::fs::copy(src, &dst)?;
    Ok((dst, name, md.len()))
}

fn mime(name: &str) -> &'static str {
    match name.rsplit('.').next().map(|e| e.to_ascii_lowercase()).as_deref() {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        Some("pdf") => "application/pdf",
        Some("mp4") => "video/mp4",
        Some("mov") => "video/quicktime",
        Some("zip") => "application/zip",
        _ => "application/octet-stream",
    }
}

/// Copia el archivo dentro de los datos de la app (no del directorio de instalación) y lo registra.
pub fn attachment_add(st: St, commission_id: i64, path: String) -> R<Value> {
    let (dst, name, size) = copy_in(&st, &format!("attachments/{commission_id}"), Path::new(&path))?;
    let c = st.conn()?;
    let mut m = Map::new();
    m.insert("commission_id".into(), json!(commission_id));
    m.insert("name".into(), json!(name));
    m.insert("path".into(), json!(dst.to_string_lossy()));
    m.insert("size".into(), json!(size));
    m.insert("mime".into(), json!(mime(&name)));
    let e = schema::entity("attachments")?;
    let id = schema::save(&c, e, &m).inspect_err(|_| {
        let _ = std::fs::remove_file(&dst);
    })?;
    one(&c, e, id)
}

pub fn receipt_add(st: St, payment_id: i64, path: String) -> R<Value> {
    let (dst, _, _) = copy_in(&st, "receipts", Path::new(&path))?;
    let c = st.conn()?;
    let mut m = Map::new();
    m.insert("id".into(), json!(payment_id));
    m.insert("receipt".into(), json!(dst.to_string_lossy()));
    let e = schema::entity("payments")?;
    schema::save(&c, e, &m)?;
    one(&c, e, payment_id)
}




// ---------- IA ----------

/// Proveedor elegido: Gemini (API oficial, nivel gratuito; por defecto) u OpenRouter.
pub fn provider(c: &Connection) -> ai::Provider {
    if settings::get_str(c, "ai_provider").as_deref() == Some("openrouter") {
        ai::Provider::OpenRouter
    } else {
        ai::Provider::Gemini
    }
}

/// (modelo configurado del proveedor activo, límite mensual en USD).
pub fn ai_settings(c: &Connection) -> (String, Decimal) {
    let model = match provider(c) {
        ai::Provider::Gemini => settings::get_str(c, "gemini_model").unwrap_or_else(|| "auto".into()),
        ai::Provider::OpenRouter => settings::get_str(c, "ai_model").unwrap_or_else(|| ai::DEFAULT_MODEL.into()),
    };
    let limit = settings::get_str(c, "ai_limit_usd").and_then(|s| money::parse_dec(&s).ok()).unwrap_or(Decimal::new(2, 0));
    (model, limit)
}

fn bool_setting(c: &Connection, k: &str, default: bool) -> bool {
    settings::get(c, k).and_then(|v| v.as_bool()).unwrap_or(default)
}
fn num_setting(c: &Connection, k: &str, default: f64) -> f64 {
    settings::get(c, k).and_then(|v| v.as_f64()).unwrap_or(default)
}

pub async fn model_info(st: &AppState, client: &ai::Client, model: &str, force: bool) -> R<ai::ModelInfo> {
    let tag = format!("{:?}:{model}", client.provider);
    if !force {
        if let Some((m, t)) = st.model.lock().ok().and_then(|g| g.clone()) {
            if let Some(resolved) = m.id.strip_prefix(&format!("{tag}=>")).map(String::from) {
                if t.elapsed() < Duration::from_secs(6 * 3600) {
                    return Ok(ai::ModelInfo { id: resolved, ..m });
                }
            }
        }
    }
    let m = client.model_info(model).await?;
    if let Ok(mut g) = st.model.lock() {
        // Caché por proveedor y modelo pedido («auto» incluido) → modelo resuelto.
        *g = Some((ai::ModelInfo { id: format!("{tag}=>{}", m.id), ..m.clone() }, Instant::now()));
    }
    Ok(m)
}

fn key_for(p: ai::Provider) -> R<String> {
    match p {
        ai::Provider::Gemini => secrets::get_named(secrets::GEMINI)?.ok_or_else(|| AppError("Configura tu API key gratuita de Google Gemini en Configuración › Inteligencia artificial. El resto de la app funciona sin ella.".into())),
        ai::Provider::OpenRouter => secrets::get()?.ok_or_else(|| AppError("Configura tu API key de OpenRouter en Configuración › Inteligencia artificial.".into())),
    }
}

pub fn key() -> R<String> {
    key_for(ai::Provider::OpenRouter)
}

/// ¿Hay API key para el proveedor activo?
pub fn has_ai_key(c: &Connection) -> bool {
    key_for(provider(c)).is_ok()
}

/// Solicitudes reales (no en caché) hechas hoy a Gemini.
pub fn gemini_requests_today(c: &Connection) -> R<i64> {
    Ok(c.query_row("SELECT COUNT(*) FROM ai_requests WHERE cached = 0 AND model LIKE 'gemini%' AND created_at >= ?", [format!("{}T00:00:00", schema::today())], |r| r.get(0))?)
}

/// Para qué es la solicitud: la automatización (tickets, bandeja) usa como máximo su parte de la cuota diaria y
/// el resto queda reservado a las instrucciones directas del equipo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Purpose {
    Auto,
    Direct,
}

/// Acciones registradas en ai_requests que cuentan como automatización.
pub const AUTO_ACTIONS: &str = "('ticket', 'agent-auto')";

pub fn auto_requests_today(c: &Connection) -> R<i64> {
    Ok(c.query_row(
        &format!("SELECT COUNT(*) FROM ai_requests WHERE cached = 0 AND model LIKE 'gemini%' AND action IN {AUTO_ACTIONS} AND created_at >= ?"),
        [format!("{}T00:00:00", schema::today())],
        |r| r.get(0),
    )?)
}

pub async fn ai_ready(st: &AppState, force: bool) -> R<ai::Client> {
    ai_ready_for(st, force, Purpose::Direct).await
}

/// Cliente listo para usar: proveedor y modelo verificados, modo «solo gratis», consentimiento de privacidad
/// y límites de solicitudes (con reserva para el equipo). Toda llamada a la IA pasa por aquí.
pub async fn ai_ready_for(st: &AppState, force: bool, purpose: Purpose) -> R<ai::Client> {
    let (p, model, free_only, ack, rpm, rpd, used, auto_used, reserve) = {
        let c = st.conn()?;
        let p = provider(&c);
        (
            p,
            ai_settings(&c).0,
            bool_setting(&c, "ai_free_only", true),
            bool_setting(&c, "ai_privacy_ack", false),
            num_setting(&c, "ai_rpm", 5.0) as u32,
            num_setting(&c, "ai_rpd", 50.0) as i64,
            gemini_requests_today(&c)?,
            auto_requests_today(&c)?,
            num_setting(&c, "ai_reserve_pct", 30.0),
        )
    };
    let auto_cap = ((rpd as f64) * (100.0 - reserve) / 100.0).floor() as i64;
    if p == ai::Provider::Gemini && purpose == Purpose::Auto && auto_used >= auto_cap && used < rpd {
        return err(format!("[cuota-diaria] La automatización usó su parte de la cuota diaria ({auto_cap} de {rpd}); el {reserve:.0} % restante queda para vuestras instrucciones. Los tickets siguen guardándose y se procesan al restablecerse."));
    }
    let key = key_for(p)?;
    let mut client = match p {
        ai::Provider::Gemini => {
            if !ack {
                return err("Antes de enviar datos a Gemini acepta su política de datos en Configuración › Inteligencia artificial (en el nivel gratuito Google puede usar el contenido para mejorar sus productos y revisarlo manualmente).");
            }
            if used >= rpd {
                return err(format!("[cuota-diaria] Se alcanzó el límite diario configurado ({rpd} solicitudes a Gemini). Lo pendiente queda en cola hasta mañana."));
            }
            // MC_GEMINI_BASE solo para pruebas con un servidor simulado.
            let base = std::env::var("MC_GEMINI_BASE").unwrap_or_else(|_| ai::GEMINI_BASE.into());
            let mut c = ai::Client::gemini(&base, &key)?;
            c.rpm = rpm;
            c
        }
        ai::Provider::OpenRouter => ai::Client::new(ai::BASE_URL, &key)?,
    };
    let info = model_info(st, &client, &model, force).await?;
    if free_only {
        ai::guard_free(p, &info)?;
    }
    client.model = info.id.clone();
    client.info = Some(info);
    Ok(client)
}

/// Monitor de cuota: solo datos reales registrados por MisterCommissions (ai_requests, centralizado en el servidor).
/// No llama a Gemini. La cuota restante oficial de Google no se puede consultar con la API, así que se informa la
/// cuota interna configurada y el consumo propio; el de otras apps del mismo proyecto es desconocido.
pub fn ai_quota(st: St) -> R<Value> {
    let c = st.conn()?;
    let p = provider(&c);
    let (model, _) = ai_settings(&c);
    let resolved = st.model.lock().ok().and_then(|g| g.as_ref().map(|m| m.0.id.clone())).and_then(|id| id.split_once("=>").map(|x| x.1.to_string()));
    let rpd = num_setting(&c, "ai_rpd", 50.0) as i64;
    let rpm = num_setting(&c, "ai_rpm", 5.0) as i64;
    let reserve = num_setting(&c, "ai_reserve_pct", 30.0);
    let day = format!("{}T00:00:00", schema::today());
    let gem = "cached = 0 AND model LIKE 'gemini%' AND created_at >= ?";
    let (used, ok_n, tin, tout, tcached): (i64, i64, i64, i64, i64) = c.query_row(
        &format!("SELECT COUNT(*), COALESCE(SUM(ok), 0), COALESCE(SUM(prompt_tokens), 0), COALESCE(SUM(completion_tokens), 0), COALESCE(SUM(cached_tokens), 0) FROM ai_requests WHERE {gem}"),
        [&day],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
    )?;
    let auto_used = auto_requests_today(&c)?;
    let minute_ago = (chrono::Local::now().naive_local() - chrono::Duration::seconds(60)).format("%Y-%m-%dT%H:%M:%S").to_string();
    let (last_minute, oldest): (i64, Option<String>) = c.query_row(
        "SELECT COUNT(*), MIN(created_at) FROM ai_requests WHERE cached = 0 AND model LIKE 'gemini%' AND created_at >= ?",
        [&minute_ago],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let last_quota: Option<String> = c.query_row("SELECT MAX(created_at) FROM ai_requests WHERE ok = 0 AND error LIKE '[cuota%' AND created_at >= ?", [&day], |r| r.get(0))?;
    let (spent, _) = ai::month_spent(&c)?;
    let remaining = (rpd - used).max(0);
    let has_key = has_ai_key(&c);
    let ack = bool_setting(&c, "ai_privacy_ack", false);
    let status = if !has_key {
        "unavailable"
    } else if p == ai::Provider::Gemini && !ack {
        "paused"
    } else if remaining == 0 || last_quota.as_deref().is_some_and(|q| q >= minute_ago.as_str()) {
        "exhausted"
    } else {
        "ok"
    };
    let next_reset = ai::quota_retry_at("[cuota-diaria]");
    let window_reset = oldest.as_deref().and_then(schema::parse_dt).filter(|_| last_minute >= rpm).map(|t| schema::fmt_dt(t + chrono::Duration::seconds(60)));
    let inbox_q: i64 = c.query_row("SELECT COUNT(*) FROM inbox WHERE status = 'pending' AND deleted_at IS NULL", [], |r| r.get(0))?;
    Ok(json!({
        "provider": if p == ai::Provider::Gemini { "gemini" } else { "openrouter" }, "model": resolved.unwrap_or(model),
        "free_only": bool_setting(&c, "ai_free_only", true), "status": status, "has_key": has_key, "privacy_ack": ack,
        "internal": {"rpd": rpd, "rpm": rpm, "reserve_pct": reserve, "auto_cap": ((rpd as f64) * (100.0 - reserve) / 100.0).floor() as i64},
        "used_today": used, "auto_used": auto_used, "direct_used": used - auto_used, "failed_today": used - ok_n, "remaining": remaining,
        "pct_available": if rpd > 0 { (remaining as f64 * 100.0 / rpd as f64).round() as i64 } else { 0 },
        "last_minute": last_minute, "tokens_in": tin, "tokens_out": tout, "tokens_cached": tcached,
        "queue_tickets": crate::pipeline::queued(&c)?, "queue_inbox": inbox_q,
        "active": st.pipeline_busy.load(std::sync::atomic::Ordering::SeqCst) || st.agent_busy.load(std::sync::atomic::Ordering::SeqCst) || st.inbox_busy.load(std::sync::atomic::Ordering::SeqCst),
        "next_reset": next_reset, "window_reset": window_reset, "last_quota_error": last_quota, "month_cost": spent.round_dp(4).to_string(),
        "official_note": "Google no ofrece una API para consultar la cuota restante: se muestra la cuota interna de MisterCommissions y su consumo registrado. El uso de otras apps con el mismo proyecto no se ve aquí.",
    }))
}

pub fn ai_status(st: St) -> R<Value> {
    let c = st.conn()?;
    let (model, limit) = ai_settings(&c);
    let (spent, n) = ai::month_spent(&c)?;
    let p = provider(&c);
    let has_key = key_for(p).is_ok();
    let info = st.model.lock().ok().and_then(|g| g.as_ref().map(|m| m.0.clone())).map(|mut m| {
        m.id = m.id.split_once("=>").map(|x| x.1.to_string()).unwrap_or(m.id);
        m
    });
    Ok(json!({
        "provider": if p == ai::Provider::Gemini { "gemini" } else { "openrouter" }, "has_key": has_key,
        "has_gemini_key": key_for(ai::Provider::Gemini).is_ok(), "has_openrouter_key": key_for(ai::Provider::OpenRouter).is_ok(),
        "model": model, "limit": money::s2(limit), "month_spent": spent.round_dp(6).to_string(), "month_requests": n, "model_info": info,
        "free_only": bool_setting(&c, "ai_free_only", true), "privacy_ack": bool_setting(&c, "ai_privacy_ack", false),
        "rpm": num_setting(&c, "ai_rpm", 10.0), "rpd": num_setting(&c, "ai_rpd", 200.0), "gemini_today": gemini_requests_today(&c)?,
        "queued": c.query_row("SELECT COUNT(*) FROM inbox WHERE status = 'pending' AND deleted_at IS NULL", [], |r| r.get::<_, i64>(0))?,
        "retry_at": c.query_row("SELECT MIN(retry_at) FROM inbox WHERE status = 'pending' AND retry_at IS NOT NULL AND deleted_at IS NULL", [], |r| r.get::<_, Option<String>>(0))?,
    }))
}

pub fn ai_set_key(key: String, provider: Option<String>) -> R<()> {
    match provider.as_deref() {
        Some("gemini") => secrets::set_named(secrets::GEMINI, &key),
        _ => secrets::set(&key),
    }
}

pub fn ai_clear_key(provider: Option<String>) -> R<()> {
    match provider.as_deref() {
        Some("gemini") => secrets::clear_named(secrets::GEMINI),
        _ => secrets::clear(),
    }
}

pub async fn ai_check(st: St<'_>) -> R<Value> {
    let client = ai_ready(st, true).await?;
    let m = client.info.clone().ok_or("Sin información del modelo.")?;
    let mut issues = Vec::new();
    if !m.structured_outputs || !m.response_format {
        issues.push("El modelo no admite salidas estructuradas (json_schema estricto); Smart Commission Import no funcionará.");
    }
    if !m.images {
        issues.push("El modelo no admite imágenes; solo se podrá importar texto.");
    }
    if !m.tools {
        issues.push("El modelo no admite herramientas (tool calling): el agente administrador queda desactivado.");
    }
    Ok(json!({"model": m, "ok": issues.is_empty() || m.structured_outputs, "issues": issues}))
}

fn categories(c: &Connection) -> R<Vec<(i64, String)>> {
    let mut s = c.prepare("SELECT id, name FROM categories WHERE deleted_at IS NULL ORDER BY sort, name")?;
    let v = s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
    Ok(v)
}

pub async fn ai_extract(st: St<'_>, text: String, image: Option<String>) -> R<Value> {
    if text.trim().is_empty() && image.is_none() {
        return err("Pega una conversación, solicitud o brief.");
    }
    if let Some(img) = &image {
        let ok = ["data:image/png;base64,", "data:image/jpeg;base64,", "data:image/webp;base64,"].iter().any(|p| img.starts_with(p));
        if !ok || img.len() > 7_000_000 {
            return err("La imagen debe ser PNG, JPG o WebP de menos de 5 MB.");
        }
    }
    let client = ai_ready(st, false).await?;
    let (model, info) = (client.model.clone(), client.info.clone().ok_or("Sin información del modelo.")?);
    let (limit, cats) = {
        let c = st.conn()?;
        (ai_settings(&c).1, categories(&c)?)
    };
    let catset: HashSet<i64> = cats.iter().map(|c| c.0).collect();
    if !(info.structured_outputs && info.response_format) {
        return err(format!("El modelo «{model}» no admite JSON Schema estricto; elige otro en Configuración › IA."));
    }
    if image.is_some() && !info.images {
        return err(format!("El modelo «{model}» no admite imágenes."));
    }
    let user_text = ai::extract_user_message(&text, &cats, schema::today());
    let img_hash = image.as_deref().map(|i| ai::hash(&[i])).unwrap_or_default();
    let h = ai::hash(&["extract", ai::SCHEMA_VERSION, &model, &user_text, &img_hash]);
    let est = ai::estimate_cost(user_text.len() + ai::EXTRACT_SYSTEM.len() + 3000 + if image.is_some() { 3000 } else { 0 }, 2500, &info);
    {
        let c = st.conn()?;
        if let Some(resp) = ai::cache_get(&c, &h)? {
            let (x, w) = ai::validate(&resp, &catset)?;
            ai::record(&c, "extract", &model, &h, None, Decimal::ZERO, true, None, None)?;
            return Ok(json!({"data": x, "warnings": w, "usage": {"cached": true, "prompt_tokens": 0, "completion_tokens": 0, "cost": "0"}}));
        }
        ai::check_budget(&c, limit, est)?;
    }
    let content = match &image {
        Some(img) => json!([{"type": "text", "text": user_text}, {"type": "image_url", "image_url": {"url": img}}]),
        None => json!(user_text),
    };
    let res = client.chat(&ai::extraction_body(&model, content)).await;
    let c = st.conn()?;
    match res {
        Ok(out) => match ai::validate(&out.content, &catset) {
            Ok((x, w)) => {
                ai::record(&c, "extract", &model, &h, Some(&out), est, false, None, Some(&out.content))?;
                Ok(json!({"data": x, "warnings": w, "usage": {"cached": false, "prompt_tokens": out.prompt_tokens, "completion_tokens": out.completion_tokens,
                    "cost": out.cost.unwrap_or(est).round_dp(6).to_string(), "cost_estimated": out.cost.is_none()}}))
            }
            Err(e) => {
                ai::record(&c, "extract", &model, &h, Some(&out), est, false, Some(&e.0), None)?;
                Err(e)
            }
        },
        Err(e) => {
            ai::record(&c, "extract", &model, &h, None, est, false, Some(&e.0), None)?;
            Err(e)
        }
    }
}

/// Guarda lo revisado en el formulario de importación. Nunca crea pagos.
pub fn ai_import_commit(st: St, payload: Map<String, Value>) -> R<i64> {
    let c = st.conn()?;
    let tx = c.unchecked_transaction()?;
    let client_id = match payload.get("client_id").and_then(Value::as_i64) {
        Some(id) => Some(id),
        None => match payload.get("client").and_then(Value::as_object) {
            Some(cl) if cl.get("name").and_then(Value::as_str).is_some_and(|n| !n.trim().is_empty()) => Some(schema::save(&tx, schema::entity("clients")?, cl)?),
            _ => None,
        },
    };
    let mut cm = payload.get("commission").and_then(Value::as_object).cloned().ok_or("Faltan los datos de la comisión.")?;
    cm.remove("id");
    cm.insert("client_id".into(), json!(client_id));
    let tasks: Vec<String> = payload.get("tasks").and_then(Value::as_array).map(|a| a.iter().filter_map(|t| t.as_str().map(String::from)).collect()).unwrap_or_default();
    let use_template = payload.get("use_template").and_then(Value::as_bool).unwrap_or(true);
    let cat = if !use_template && !tasks.is_empty() { cm.remove("category_id") } else { None };
    let e = schema::entity("commissions")?;
    let id = schema::save(&tx, e, &cm)?;
    if let Some(cat) = cat.and_then(|c| c.as_i64()) {
        let mut m = Map::new();
        m.insert("id".into(), json!(id));
        m.insert("category_id".into(), json!(cat));
        schema::save(&tx, e, &m)?;
    }
    if !use_template {
        let te = schema::entity("tasks")?;
        for (i, t) in tasks.iter().enumerate().take(60) {
            let mut m = Map::new();
            m.insert("commission_id".into(), json!(id));
            m.insert("title".into(), json!(t));
            m.insert("sort".into(), json!(i));
            schema::save(&tx, te, &m)?;
        }
    }
    schema::log(&tx, "commissions", id, "ai_import", json!({}))?;
    tx.commit()?;
    Ok(id)
}

pub async fn ai_assist(st: St<'_>, action: String, commission_id: Option<i64>, text: Option<String>, lang: Option<String>) -> R<Value> {
    let (instr, max_tokens, with_money) = ai::assist_task(&action)?;
    let text = text.unwrap_or_default();
    if commission_id.is_none() && text.trim().is_empty() {
        return err("Elige una comisión o escribe un texto.");
    }
    if ["translate", "reply", "scope"].contains(&action.as_str()) && text.trim().is_empty() {
        return err("Esta acción necesita el texto del cliente.");
    }
    let client = ai_ready(st, false).await?;
    let lang = if lang.as_deref() == Some("en") { "inglés" } else { "español" };
    let (model, limit, user) = {
        let c = st.conn()?;
        let (m, l) = (client.model.clone(), ai_settings(&c).1);
        let mut ctx = match commission_id {
            Some(id) => ai::commission_context(&c, id, with_money)?,
            None => json!({}),
        };
        if let Some(id) = commission_id {
            if action == "delays" {
                let ov = planner::overview(&c, schema::today())?;
                ctx["capacity_projection"] = ov["plan"]["jobs"].as_array().and_then(|a| a.iter().find(|j| j["id"] == id).cloned()).unwrap_or(Value::Null);
                ctx["weekly_capacity_hours"] = ov["plan"]["weekly_capacity"].clone();
                ctx["today"] = json!(schema::today());
            }
            if action == "estimate" {
                let hist: (i64, f64) = c.query_row(
                    "SELECT COUNT(*), COALESCE(AVG(secs), 0) / 3600.0 FROM (SELECT c2.id, SUM(strftime('%s', t.ended_at) - strftime('%s', t.started_at)) secs
                     FROM commissions c2 JOIN time_entries t ON t.commission_id = c2.id AND t.ended_at IS NOT NULL AND t.deleted_at IS NULL
                     WHERE c2.category_id = (SELECT category_id FROM commissions WHERE id = ?) AND c2.status IN ('finished','delivered') GROUP BY c2.id)",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )?;
                ctx["history_same_category"] = json!({"finished_projects": hist.0, "avg_hours": (hist.1 * 10.0).round() / 10.0});
            }
        }
        let t: String = text.chars().take(12_000).collect::<String>().replace("</data>", "</ data>");
        let mut u = format!("Tarea: {instr}\nResponde en {lang}.\nContexto:\n<data>{ctx}</data>");
        if !t.trim().is_empty() {
            u += &format!("\nTexto:\n<data>{t}</data>");
        }
        (m, l, u)
    };
    let info = client.info.clone().ok_or("Sin información del modelo.")?;
    let est = ai::estimate_cost(user.len() + ai::ASSIST_SYSTEM.len(), max_tokens, &info);
    let h = ai::hash(&["assist", &action, &model, &user]);
    {
        let c = st.conn()?;
        if let Some(resp) = ai::cache_get(&c, &h)? {
            ai::record(&c, &action, &model, &h, None, Decimal::ZERO, true, None, None)?;
            return Ok(json!({"text": resp, "usage": {"cached": true, "prompt_tokens": 0, "completion_tokens": 0, "cost": "0"}}));
        }
        ai::check_budget(&c, limit, est)?;
    }
    let res = client.chat(&ai::text_body(&model, ai::ASSIST_SYSTEM, &user, max_tokens)).await;
    let c = st.conn()?;
    match res {
        Ok(out) => {
            ai::record(&c, &action, &model, &h, Some(&out), est, false, None, Some(&out.content))?;
            Ok(json!({"text": out.content, "usage": {"cached": false, "prompt_tokens": out.prompt_tokens, "completion_tokens": out.completion_tokens,
                "cost": out.cost.unwrap_or(est).round_dp(6).to_string(), "cost_estimated": out.cost.is_none()}}))
        }
        Err(e) => {
            ai::record(&c, &action, &model, &h, None, est, false, Some(&e.0), None)?;
            Err(e)
        }
    }
}

// ---------- Actualizaciones ----------

/// Historial de versiones publicadas (notas de cada release) desde la API pública de GitHub.
pub async fn releases_history() -> R<Value> {
    let client = reqwest::Client::builder().timeout(Duration::from_secs(15)).user_agent("MisterCommissions").build()?;
    let resp = client
        .get("https://api.github.com/repos/mrhyunfx/MisterCommissions/releases?per_page=20")
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| AppError(format!("Sin conexión con GitHub ({e}).")))?;
    if !resp.status().is_success() {
        return err(format!("GitHub respondió {}.", resp.status()));
    }
    let v: Value = resp.json().await?;
    let list: Vec<Value> = v
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| r["draft"] != true)
        .map(|r| json!({"version": r["tag_name"], "name": r["name"], "date": r["published_at"], "notes": r["body"], "prerelease": r["prerelease"]}))
        .collect();
    Ok(json!(list))
}

// ---------- Recordatorios ----------


pub fn due_alerts(c: &Connection, today: chrono::NaiveDate, hours: f64) -> R<Vec<(String, String, String)>> {
    let limit = today + chrono::Duration::days((hours / 24.0).ceil().max(1.0) as i64);
    let mut s = c.prepare(
        "SELECT id, title, due_date FROM commissions WHERE deleted_at IS NULL AND archived = 0 AND due_date IS NOT NULL AND due_date <= ?
         AND status NOT IN ('finished','delivered','cancelled')",
    )?;
    let rows: Vec<(i64, String, String)> = s.query_map([limit.to_string()], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?;
    Ok(rows
        .into_iter()
        .filter_map(|(id, title, due)| {
            let d = schema::parse_date(&due)?;
            let (kind, body) = if d < today {
                ("late", format!("«{title}» está atrasada ({} día(s)).", (today - d).num_days()))
            } else if d == today {
                ("today", format!("«{title}» se entrega hoy."))
            } else {
                ("soon", format!("«{title}» se entrega el {due}."))
            };
            Some((format!("{id}:{kind}:{today}"), if kind == "late" { "Entrega atrasada".into() } else { "Entrega próxima".into() }, body))
        })
        .collect())
}

