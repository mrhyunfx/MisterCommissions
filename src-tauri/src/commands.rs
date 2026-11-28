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
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, State};

pub struct AppState {
    pub db: Mutex<Option<Connection>>,
    pub dir: PathBuf,
    pub init_error: Mutex<Option<String>>,
    pub model: Mutex<Option<(ai::ModelInfo, Instant)>>,
    pub agent_busy: std::sync::atomic::AtomicBool,
    pub inbox_busy: std::sync::atomic::AtomicBool,
}

pub struct Guard<'a>(MutexGuard<'a, Option<Connection>>);
impl std::ops::Deref for Guard<'_> {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        self.0.as_ref().unwrap()
    }
}
impl std::ops::DerefMut for Guard<'_> {
    fn deref_mut(&mut self) -> &mut Connection {
        self.0.as_mut().unwrap()
    }
}

impl AppState {
    pub fn conn(&self) -> R<Guard<'_>> {
        let g = self.db.lock().map_err(|_| AppError("Base de datos bloqueada.".into()))?;
        if g.is_none() {
            return err("La base de datos no está disponible. Restaura una copia de seguridad desde la pantalla de recuperación.");
        }
        Ok(Guard(g))
    }
    pub fn db_path(&self) -> PathBuf {
        self.dir.join("mistercommissions.db")
    }
    pub fn backups(&self) -> PathBuf {
        self.dir.join("backups")
    }
}

type St<'a> = State<'a, AppState>;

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

#[tauri::command]
pub fn app_info(app: AppHandle, st: St) -> R<Value> {
    let err = st.init_error.lock().ok().and_then(|e| e.clone());
    let size = std::fs::metadata(st.db_path()).map(|m| m.len()).unwrap_or(0);
    let ver = st.conn().ok().and_then(|c| db::version(&c).ok());
    Ok(json!({
        "version": app.package_info().version.to_string(), "data_dir": st.dir.to_string_lossy(), "db_size": size, "db_version": ver,
        "init_error": err, "platform": std::env::consts::OS,
    }))
}

#[tauri::command]
pub fn schema_get() -> Value {
    json!({ "entities": schema::ENTITIES, "fin_status": finance::FIN_STATUS })
}

#[tauri::command]
pub fn entity_list(st: St, entity: String, query: Option<ListQuery>) -> R<Value> {
    let c = st.conn()?;
    listed(&c, schema::entity(&entity)?, &query.unwrap_or_default())
}

#[tauri::command]
pub fn entity_get(st: St, entity: String, id: i64) -> R<Value> {
    let c = st.conn()?;
    one(&c, schema::entity(&entity)?, id)
}

#[tauri::command]
pub fn entity_save(st: St, entity: String, data: Map<String, Value>) -> R<Value> {
    let c = st.conn()?;
    let e = schema::entity(&entity)?;
    let tx = c.unchecked_transaction()?;
    let id = schema::save(&tx, e, &data)?;
    tx.commit()?;
    one(&c, e, id)
}

#[tauri::command]
pub fn entity_delete(st: St, entity: String, id: i64) -> R<()> {
    let c = st.conn()?;
    let tx = c.unchecked_transaction()?;
    schema::delete(&tx, schema::entity(&entity)?, id)?;
    tx.commit()?;
    Ok(())
}

#[tauri::command]
pub fn entity_restore(st: St, entity: String, id: i64) -> R<()> {
    let c = st.conn()?;
    schema::restore(&c, schema::entity(&entity)?, id)
}

#[tauri::command]
pub fn entity_purge(st: St, entity: String, id: i64) -> R<()> {
    let c = st.conn()?;
    let tx = c.unchecked_transaction()?;
    schema::purge(&tx, schema::entity(&entity)?, id)?;
    tx.commit()?;
    Ok(())
}

#[tauri::command]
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

#[tauri::command]
pub fn commission_duplicate(st: St, id: i64) -> R<i64> {
    let c = st.conn()?;
    domain::duplicate_commission(&c, id)
}

#[tauri::command]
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

#[tauri::command]
pub fn client_duplicates(st: St, id: Option<i64>, name: Option<String>, discord: Option<String>, email: Option<String>, vgen: Option<String>) -> R<Vec<Value>> {
    let c = st.conn()?;
    let s = |o: &Option<String>| o.clone().unwrap_or_default();
    domain::find_duplicates(&c, id, &s(&name), &s(&discord), &s(&email), &s(&vgen))
}

// ---------- Dashboard y finanzas ----------

#[tauri::command]
pub fn dashboard(st: St, period: Option<String>) -> R<Value> {
    let c = st.conn()?;
    let mut d = finance::dashboard(&c, settings::display_ccy(&c), period.as_deref().unwrap_or("month"), schema::today())?;
    let ov = planner::overview(&c, schema::today())?;
    d["planner"] = ov;
    Ok(d)
}

#[tauri::command]
pub fn finance_stats(st: St, from: String, to: String, period: Option<String>) -> R<Value> {
    let c = st.conn()?;
    let f = schema::parse_date(&from).ok_or("Fecha inicial inválida.")?;
    let t = schema::parse_date(&to).ok_or("Fecha final inválida.")?;
    finance::stats(&c, f, t, settings::display_ccy(&c), period.as_deref().unwrap_or("month"))
}

#[tauri::command]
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

#[tauri::command]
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

#[tauri::command]
pub fn fx_status(st: St) -> R<Value> {
    fx_status_of(&*st.conn()?)
}

#[tauri::command]
pub async fn fx_refresh(st: St<'_>) -> R<Value> {
    let (rate, date) = fx::fetch(fx::API_URL).await?;
    let c = st.conn()?;
    fx::store_reference(&c, rate, &date)?;
    fx_status_of(&c)
}

#[tauri::command]
pub fn fx_set(st: St, rate: String, kind: String, date: Option<String>) -> R<Value> {
    let c = st.conn()?;
    let d = date.unwrap_or_else(|| schema::today().to_string());
    fx::record(&c, money::parse_dec(&rate)?, &kind, Some(if kind == "paypal" { "PayPal (observado)" } else { "Manual" }), &d)?;
    fx_status_of(&c)
}

#[tauri::command]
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

#[tauri::command]
pub fn planner_overview(st: St) -> R<Value> {
    planner::overview(&*st.conn()?, schema::today())
}

#[tauri::command]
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

#[tauri::command]
pub fn calendar(st: St, from: String, to: String) -> R<Value> {
    let c = st.conn()?;
    planner::calendar(&c, schema::parse_date(&from).ok_or("Fecha inválida.")?, schema::parse_date(&to).ok_or("Fecha inválida.")?)
}

#[tauri::command]
pub fn ics_export(st: St, path: String) -> R<()> {
    let s = planner::ics(&*st.conn()?)?;
    std::fs::write(path, s)?;
    Ok(())
}

// ---------- Tiempo ----------

#[tauri::command]
pub fn timer_running(st: St) -> R<Vec<Value>> {
    timer::running(&*st.conn()?)
}

#[tauri::command]
pub fn timer_start(st: St, commission_id: i64, task_id: Option<i64>, member: Option<String>) -> R<i64> {
    timer::start(&*st.conn()?, commission_id, task_id, member)
}

#[tauri::command]
pub fn timer_stop(st: St, id: i64, at: Option<String>) -> R<()> {
    timer::stop(&*st.conn()?, id, at)
}

#[tauri::command]
pub fn time_overlaps(st: St, member: Option<String>, start: String, end: Option<String>, exclude: Option<i64>) -> R<Vec<Value>> {
    timer::overlaps(&*st.conn()?, member.as_deref(), &start, end.as_deref(), exclude)
}

#[tauri::command]
pub fn time_report(st: St, from: String, to: String) -> R<Value> {
    let c = st.conn()?;
    timer::report(&c, &from, &to, settings::display_ccy(&c))
}

// ---------- Cotizaciones ----------

#[tauri::command]
pub fn quote_view(st: St, id: i64) -> R<Value> {
    quotes::view(&*st.conn()?, id)
}

#[tauri::command]
pub fn quote_convert(st: St, id: i64) -> R<i64> {
    quotes::convert(&*st.conn()?, id)
}

// ---------- Configuración, copias y archivos ----------

#[tauri::command]
pub fn settings_get(st: St) -> R<Map<String, Value>> {
    settings::all(&*st.conn()?)
}

#[tauri::command]
pub fn settings_set(st: St, key: String, value: Value) -> R<()> {
    settings::set(&*st.conn()?, &key, &value)
}

#[tauri::command]
pub fn backup_now(st: St) -> R<String> {
    let c = st.conn()?;
    Ok(db::snapshot(&c, &st.backups(), "manual")?.to_string_lossy().into())
}

#[tauri::command]
pub fn backup_list(st: St) -> R<Vec<Value>> {
    db::list_backups(&st.backups())
}

#[tauri::command]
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

#[tauri::command]
pub fn export_csv(st: St, entity: String, path: String) -> R<()> {
    let s = export::csv(&*st.conn()?, &entity)?;
    std::fs::write(path, s)?;
    Ok(())
}

#[tauri::command]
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
#[tauri::command]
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

#[tauri::command]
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

/// Abre con la aplicación predeterminada solo archivos dentro de la carpeta de datos.
#[tauri::command]
pub fn open_path(app: AppHandle, st: St, path: String) -> R<()> {
    use tauri_plugin_opener::OpenerExt;
    let p = std::fs::canonicalize(&path).map_err(|_| AppError("El archivo ya no existe.".into()))?;
    let base = std::fs::canonicalize(&st.dir)?;
    if !p.starts_with(&base) {
        return err("Ruta no permitida.");
    }
    app.opener().open_path(p.to_string_lossy(), None::<&str>).map_err(|e| AppError(format!("No se pudo abrir: {e}")))
}

#[tauri::command]
pub fn open_url(app: AppHandle, url: String) -> R<()> {
    use tauri_plugin_opener::OpenerExt;
    let u = url.trim();
    if !(u.starts_with("https://") || u.starts_with("http://")) || u.len() > 4000 {
        return err("Solo se pueden abrir enlaces http(s).");
    }
    app.opener().open_url(u, None::<&str>).map_err(|e| AppError(format!("No se pudo abrir el enlace: {e}")))
}

#[tauri::command]
pub fn open_data_dir(app: AppHandle, st: St) -> R<()> {
    use tauri_plugin_opener::OpenerExt;
    app.opener().open_path(st.dir.to_string_lossy(), None::<&str>).map_err(|e| AppError(e.to_string()))
}

// ---------- IA ----------

pub fn ai_settings(c: &Connection) -> (String, Decimal) {
    let model = settings::get_str(c, "ai_model").unwrap_or_else(|| ai::DEFAULT_MODEL.into());
    let limit = settings::get_str(c, "ai_limit_usd").and_then(|s| money::parse_dec(&s).ok()).unwrap_or(Decimal::new(2, 0));
    (model, limit)
}

pub async fn model_info(st: &AppState, client: &ai::Client, model: &str, force: bool) -> R<ai::ModelInfo> {
    if !force {
        if let Some((m, t)) = st.model.lock().ok().and_then(|g| g.clone()) {
            if m.id == model && t.elapsed() < Duration::from_secs(6 * 3600) {
                return Ok(m);
            }
        }
    }
    let m = client.model_info(model).await?;
    if let Ok(mut g) = st.model.lock() {
        *g = Some((m.clone(), Instant::now()));
    }
    Ok(m)
}

pub fn key() -> R<String> {
    secrets::get()?.ok_or_else(|| AppError("Configura tu API key de OpenRouter en Configuración › Inteligencia artificial. El resto de la app funciona sin ella.".into()))
}

#[tauri::command]
pub fn ai_status(st: St) -> R<Value> {
    let c = st.conn()?;
    let (model, limit) = ai_settings(&c);
    let (spent, n) = ai::month_spent(&c)?;
    let has_key = secrets::get().map(|k| k.is_some()).unwrap_or(false);
    let info = st.model.lock().ok().and_then(|g| g.as_ref().map(|m| m.0.clone()));
    Ok(json!({"has_key": has_key, "model": model, "limit": money::s2(limit), "month_spent": spent.round_dp(6).to_string(), "month_requests": n, "model_info": info}))
}

#[tauri::command]
pub fn ai_set_key(key: String) -> R<()> {
    secrets::set(&key)
}

#[tauri::command]
pub fn ai_clear_key() -> R<()> {
    secrets::clear()
}

#[tauri::command]
pub async fn ai_check(st: St<'_>) -> R<Value> {
    let model = ai_settings(&*st.conn()?).0;
    let client = ai::Client::new(ai::BASE_URL, &secrets::get()?.unwrap_or_default())?;
    let m = model_info(&st, &client, &model, true).await?;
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

#[tauri::command]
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
    let key = key()?;
    let (model, limit, cats) = {
        let c = st.conn()?;
        let (m, l) = ai_settings(&c);
        (m, l, categories(&c)?)
    };
    let catset: HashSet<i64> = cats.iter().map(|c| c.0).collect();
    let client = ai::Client::new(ai::BASE_URL, &key)?;
    let info = model_info(&st, &client, &model, false).await?;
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
#[tauri::command]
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

#[tauri::command]
pub async fn ai_assist(st: St<'_>, action: String, commission_id: Option<i64>, text: Option<String>, lang: Option<String>) -> R<Value> {
    let (instr, max_tokens, with_money) = ai::assist_task(&action)?;
    let text = text.unwrap_or_default();
    if commission_id.is_none() && text.trim().is_empty() {
        return err("Elige una comisión o escribe un texto.");
    }
    if ["translate", "reply", "scope"].contains(&action.as_str()) && text.trim().is_empty() {
        return err("Esta acción necesita el texto del cliente.");
    }
    let key = key()?;
    let lang = if lang.as_deref() == Some("en") { "inglés" } else { "español" };
    let (model, limit, user) = {
        let c = st.conn()?;
        let (m, l) = ai_settings(&c);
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
    let client = ai::Client::new(ai::BASE_URL, &key)?;
    let info = model_info(&st, &client, &model, false).await?;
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
#[tauri::command]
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

/// Deja listo el ayudante que reabre la app cuando el instalador termine (Windows).
#[tauri::command]
pub fn prepare_update_relaunch() -> R<()> {
    crate::relaunch::prepare().map_err(AppError)
}

// ---------- Recordatorios ----------

/// Revisa entregas próximas y atrasadas cada 30 minutos; notifica una vez por comisión y día.
pub fn spawn_reminders(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(15)).await;
        loop {
            if let Err(e) = check_reminders(&app) {
                eprintln!("recordatorios: {e}");
            }
            tokio::time::sleep(Duration::from_secs(300)).await;
        }
    });
}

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

fn check_reminders(app: &AppHandle) -> R<()> {
    use tauri_plugin_notification::NotificationExt;
    let st = app.state::<AppState>();
    let today = schema::today();
    let alerts = {
        let c = st.conn()?;
        if settings::get(&c, "notify").and_then(|v| v.as_bool()) == Some(false) {
            return Ok(());
        }
        let hours = settings::get(&c, "reminder_hours").and_then(|v| v.as_f64()).unwrap_or(24.0);
        let mut seen: HashSet<String> = settings::get(&c, "notified").and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
        seen.retain(|k| k.ends_with(&today.to_string()));
        let fresh: Vec<_> = due_alerts(&c, today, hours)?.into_iter().filter(|a| !seen.contains(&a.0)).collect();
        for a in &fresh {
            seen.insert(a.0.clone());
        }
        settings::set_internal(&c, "notified", &json!(seen))?;
        fresh
    };
    for (_, title, body) in alerts.iter().take(5) {
        let _ = app.notification().builder().title(title).body(body).show();
    }
    if alerts.len() > 5 {
        let _ = app.notification().builder().title("MisterCommissions").body(format!("Y {} entregas más requieren atención.", alerts.len() - 5)).show();
    }
    // Recordatorios programados (por el usuario o el agente) que ya vencieron.
    let due: Vec<(i64, String)> = {
        let c = st.conn()?;
        let mut q = c.prepare("SELECT id, title FROM reminders WHERE deleted_at IS NULL AND done = 0 AND notified = 0 AND due_at <= ?")?;
        let v: Vec<(i64, String)> = q.query_map([schema::now()], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
        for (id, _) in &v {
            c.execute("UPDATE reminders SET notified = 1 WHERE id = ?", [id])?;
        }
        v
    };
    for (_, t) in due.iter().take(5) {
        let _ = app.notification().builder().title("Recordatorio").body(t).show();
    }
    Ok(())
}
