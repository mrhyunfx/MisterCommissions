//! Pruebas de integración: base de datos real (archivo temporal), flujo financiero completo, copias de seguridad,
//! recuperación tras cierre inesperado, clientes duplicados y cliente de OpenRouter contra un servidor simulado.
use mister_commissions_lib::{ai, db, domain, finance, fx, planner, quotes, schema, timer};
use rust_decimal::Decimal;
use serde_json::{json, Map, Value};
use std::str::FromStr;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn m(v: Value) -> Map<String, Value> {
    schema::obj(v)
}
fn save(c: &rusqlite::Connection, e: &str, v: Value) -> Result<i64, String> {
    schema::save(c, schema::entity(e).unwrap(), &m(v)).map_err(|e| e.0)
}
fn d(s: &str) -> Decimal {
    Decimal::from_str(s).unwrap()
}

fn setup() -> rusqlite::Connection {
    let c = db::open_memory().unwrap();
    fx::record(&c, d("20"), "manual", Some("test"), "2026-11-01").unwrap();
    c
}

#[test]
fn seeds_categories_templates_and_fee_profile() {
    let c = setup();
    let n: i64 = c.query_row("SELECT COUNT(*) FROM categories WHERE builtin = 1", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 17);
    let (pct, fixed): (String, String) = c.query_row("SELECT pct, fixed_mxn FROM fee_profiles", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!((pct.as_str(), fixed.as_str()), ("3.95", "4.00"));
}

#[test]
fn commission_lifecycle_payments_refunds() {
    let c = setup();
    let client = save(&c, "clients", json!({"name": "Luna VT", "discord": "@luna"})).unwrap();
    let mv: i64 = c.query_row("SELECT id FROM categories WHERE name = 'Music Video'", [], |r| r.get(0)).unwrap();
    let id = save(&c, "commissions", json!({"title": "MV Starlight", "client_id": client, "category_id": mv, "price": "400", "currency": "USD", "due_date": "2026-12-20"})).unwrap();
    // Folio, plantilla de 12 tareas y estado inicial.
    let (code, status): (String, String) = c.query_row("SELECT code, status FROM commissions WHERE id = ?", [id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert!(code.starts_with("MC-") && code.ends_with("-0001"));
    assert_eq!(status, "received");
    let tasks: i64 = c.query_row("SELECT COUNT(*) FROM tasks WHERE commission_id = ?", [id], |r| r.get(0)).unwrap();
    assert_eq!(tasks, 12);

    // Anticipo en MXN (con tipo histórico 20) y neto calculado en Rust.
    let p1 = save(&c, "payments", json!({"commission_id": id, "kind": "deposit", "gross": "4000", "currency": "MXN", "method": "paypal", "date": "2026-11-20", "platform_fee": "162.00", "tax": "25.92"})).unwrap();
    let (net, fx_rate): (String, String) = c.query_row("SELECT net, fx_rate FROM payments WHERE id = ?", [p1], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!((net.as_str(), fx_rate.as_str()), ("3812.08", "20"));
    let s = finance::commission_summary(&c, id).unwrap();
    assert_eq!((s.status, s.paid, s.balance), ("deposit", d("200"), d("200")));

    // El tipo de cambio actual cambia; el histórico no se recalcula.
    fx::record(&c, d("10"), "manual", None, "2026-11-25").unwrap();
    let s = finance::commission_summary(&c, id).unwrap();
    assert_eq!(s.paid, d("200"));

    // Pago no confirmado: proyectado, no recibido.
    save(&c, "payments", json!({"commission_id": id, "gross": "200", "currency": "USD", "method": "paypal", "date": "2026-11-26", "confirmed": false})).unwrap();
    let s = finance::commission_summary(&c, id).unwrap();
    assert_eq!((s.status, s.unconfirmed, s.balance), ("deposit", d("200"), d("200")));

    // Liquidación y reembolso parcial.
    save(&c, "payments", json!({"commission_id": id, "kind": "final", "gross": "200", "currency": "USD", "method": "paypal", "date": "2026-12-01", "fx_rate": "18"})).unwrap();
    assert_eq!(finance::commission_summary(&c, id).unwrap().status, "paid");
    save(&c, "refunds", json!({"commission_id": id, "amount": "50", "currency": "USD", "date": "2026-12-02"})).unwrap();
    let s = finance::commission_summary(&c, id).unwrap();
    assert_eq!((s.status, s.refunded, s.balance), ("partial_refund", d("50"), d("50")));

    // Estadísticas en MXN: 4000 (tipo 20) + 200 USD a 18 = 7600 bruto.
    let st = finance::stats(&c, schema::parse_date("2026-11-01").unwrap(), schema::parse_date("2026-12-31").unwrap(), mister_commissions_lib::money::Ccy::MXN, "month").unwrap();
    assert_eq!(st["gross"], "7600.00");
    assert_eq!(st["estimated_unconfirmed"], "2000.00"); // 200 USD a su tipo guardado (10)
    // Reembolso de 50 USD guardado con el tipo vigente entonces (10) = 500 MXN.
    assert_eq!(st["refunds"], "500.00");

    // Historial de actividad registrado.
    let n: i64 = c.query_row("SELECT COUNT(*) FROM activity_log WHERE entity = 'payments'", [], |r| r.get(0)).unwrap();
    assert!(n >= 3);
}

#[test]
fn validations_reject_bad_data() {
    let c = setup();
    assert!(save(&c, "commissions", json!({"title": ""})).unwrap_err().contains("obligatorio"));
    assert!(save(&c, "commissions", json!({"title": "x", "price": "-5"})).is_err());
    assert!(save(&c, "commissions", json!({"title": "x", "currency": "EUR"})).is_err());
    assert!(save(&c, "commissions", json!({"title": "x", "due_date": "31/12/2026"})).is_err());
    assert!(save(&c, "commissions", json!({"title": "x", "client_id": 999})).is_err());
    assert!(save(&c, "commissions", json!({"title": "x", "status": "hacked"})).is_err());
    assert!(save(&c, "commissions", json!({"title": "x", "start_date": "2026-12-10", "due_date": "2026-12-01"})).is_err());
    let id = save(&c, "commissions", json!({"title": "ok"})).unwrap();
    assert!(save(&c, "payments", json!({"commission_id": id, "gross": "10", "currency": "USD", "method": "paypal", "date": "2026-01-01", "platform_fee": "11"})).is_err());
    assert!(save(&c, "time_entries", json!({"commission_id": id, "started_at": "2026-01-01T10:00", "ended_at": "2026-01-01T09:00"})).is_err());
}

#[test]
fn payment_without_any_rate_requires_manual_rate() {
    let c = db::open_memory().unwrap();
    let id = save(&c, "commissions", json!({"title": "x"})).unwrap();
    let e = save(&c, "payments", json!({"commission_id": id, "gross": "10", "currency": "USD", "method": "paypal", "date": "2026-01-01"})).unwrap_err();
    assert!(e.contains("tipo de cambio"));
    assert!(save(&c, "payments", json!({"commission_id": id, "gross": "10", "currency": "USD", "method": "paypal", "date": "2026-01-01", "fx_rate": "19.5"})).is_ok());
}

#[test]
fn trash_restore_and_purge_rules() {
    let c = setup();
    let e = schema::entity("commissions").unwrap();
    let id = save(&c, "commissions", json!({"title": "borrar"})).unwrap();
    save(&c, "payments", json!({"commission_id": id, "gross": "10", "currency": "USD", "method": "paypal", "date": "2026-01-01"})).unwrap();
    assert!(schema::purge(&c, e, id).is_err(), "solo desde la papelera");
    schema::delete(&c, e, id).unwrap();
    let (rows, _) = schema::list(&c, e, &schema::ListQuery::default()).unwrap();
    assert!(rows.is_empty());
    let (trash, _) = schema::list(&c, e, &schema::ListQuery { trash: true, ..Default::default() }).unwrap();
    assert_eq!(trash.len(), 1);
    assert!(schema::purge(&c, e, id).unwrap_err().0.contains("pagos"), "protege registros financieros");
    schema::restore(&c, e, id).unwrap();
    assert_eq!(schema::list(&c, e, &schema::ListQuery::default()).unwrap().1, 1);
}

#[test]
fn list_filters_search_and_pagination() {
    let c = setup();
    for i in 0..25 {
        save(&c, "commissions", json!({"title": format!("Proyecto {i}"), "status": if i % 2 == 0 { "in_progress" } else { "queued" }})).unwrap();
    }
    let e = schema::entity("commissions").unwrap();
    let q: schema::ListQuery = serde_json::from_value(json!({"filters": {"status": "in_progress"}, "limit": 5, "offset": 5})).unwrap();
    let (rows, total) = schema::list(&c, e, &q).unwrap();
    assert_eq!((rows.len(), total), (5, 13));
    save(&c, "commissions", json!({"title": "Starlight MV", "description": "lyric 100% neón"})).unwrap();
    let q: schema::ListQuery = serde_json::from_value(json!({"search": "starlight MV", "limit": 50})).unwrap();
    assert_eq!(schema::list(&c, e, &q).unwrap().1, 1);
    let q: schema::ListQuery = serde_json::from_value(json!({"search": "100%"})).unwrap();
    assert_eq!(schema::list(&c, e, &q).unwrap().1, 1, "comodines escapados");
    let q: schema::ListQuery = serde_json::from_value(json!({"filters": {"status": {"not": ["queued"]}}})).unwrap();
    assert_eq!(schema::list(&c, e, &q).unwrap().1, 14);
    let bad: schema::ListQuery = serde_json::from_value(json!({"filters": {"1=1; DROP TABLE x": 1}})).unwrap();
    assert!(schema::list(&c, e, &bad).is_err(), "columnas fuera de la lista blanca");
    let bad: schema::ListQuery = serde_json::from_value(json!({"order": "title; DROP"})).unwrap();
    assert!(schema::list(&c, e, &bad).is_err());
}

#[test]
fn duplicate_clients_detected() {
    let c = setup();
    save(&c, "clients", json!({"name": "Luna VT", "discord": "@Luna_VT", "email": "Luna@Mail.com", "vgen": "lunavt"})).unwrap();
    let f = |n: &str, dc: &str, em: &str, vg: &str| domain::find_duplicates(&c, None, n, dc, em, vg).unwrap();
    assert_eq!(f("luna vt", "", "", "").len(), 1);
    assert_eq!(f("Otra", "luna_vt", "", "").len(), 1);
    assert_eq!(f("Otra", "", "luna@mail.com ", "").len(), 1);
    assert_eq!(f("Otra", "", "", "@LunaVT").len(), 1);
    assert!(f("Sol", "sol", "sol@x.com", "sol").is_empty());
    assert!(f("", "", "", "").is_empty());
}

#[test]
fn duplicate_commission_copies_tasks_not_money() {
    let c = setup();
    let cat: i64 = c.query_row("SELECT id FROM categories WHERE name = 'Rigging'", [], |r| r.get(0)).unwrap();
    let id = save(&c, "commissions", json!({"title": "Rig", "category_id": cat, "price": "100"})).unwrap();
    c.execute("UPDATE tasks SET done = 1 WHERE commission_id = ? AND sort = 0", [id]).unwrap();
    save(&c, "payments", json!({"commission_id": id, "gross": "100", "currency": "USD", "method": "paypal", "date": "2026-01-01"})).unwrap();
    let copy = domain::duplicate_commission(&c, id).unwrap();
    let n: i64 = c.query_row("SELECT COUNT(*) FROM tasks WHERE commission_id = ?", [copy], |r| r.get(0)).unwrap();
    assert_eq!(n, 7);
    let pays: i64 = c.query_row("SELECT COUNT(*) FROM payments WHERE commission_id = ?", [copy], |r| r.get(0)).unwrap();
    assert_eq!(pays, 0);
}

#[test]
fn task_progress_updates_commission() {
    let c = setup();
    let id = save(&c, "commissions", json!({"title": "P"})).unwrap();
    let t1 = save(&c, "tasks", json!({"commission_id": id, "title": "A", "weight": "3"})).unwrap();
    save(&c, "tasks", json!({"commission_id": id, "title": "B", "weight": "1"})).unwrap();
    save(&c, "tasks", json!({"id": t1, "done": true})).unwrap();
    let p: i64 = c.query_row("SELECT progress FROM commissions WHERE id = ?", [id], |r| r.get(0)).unwrap();
    assert_eq!(p, 75);
}

#[test]
fn quote_converts_to_commission_once() {
    let c = setup();
    let cat: i64 = c.query_row("SELECT id FROM categories WHERE name = 'Motion Graphics'", [], |r| r.get(0)).unwrap();
    let svc = save(&c, "services", json!({"name": "Intro 15s", "category_id": cat, "currency": "USD", "revisions": 2, "est_hours": "6"})).unwrap();
    let q = save(&c, "quotes", json!({"title": "Intro canal", "service_id": svc, "currency": "USD", "deposit_pct": "50",
        "items": [{"label": "Intro 15s", "qty": 1, "price": "120"}, {"label": "Render 4K", "qty": 1, "price": "30"}]})).unwrap();
    let v = quotes::view(&c, q).unwrap();
    assert_eq!((v["total"].as_str(), v["deposit"].as_str()), (Some("150.00"), Some("75.00")));
    assert!(v["text_en"].as_str().unwrap().contains("Total: $150.00 USD"));
    assert!(v["text_es"].as_str().unwrap().contains("Anticipo requerido"));
    let cid = quotes::convert(&c, q).unwrap();
    let (price, rev, tasks): (String, i64, i64) = c
        .query_row("SELECT price, revisions_included, (SELECT COUNT(*) FROM tasks WHERE commission_id = c.id) FROM commissions c WHERE id = ?", [cid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap();
    assert_eq!((price.as_str(), rev, tasks), ("150.00", 2, 8));
    assert!(quotes::convert(&c, q).is_err());
}

#[test]
fn file_persistence_backup_and_restore() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mc.db");
    let backups = dir.path().join("backups");
    {
        let c = db::open(&path, &backups).unwrap();
        save(&c, "clients", json!({"name": "Persistente"})).unwrap();
    }
    let mut c = db::open(&path, &backups).unwrap();
    let n: i64 = c.query_row("SELECT COUNT(*) FROM clients", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 1, "los datos sobreviven al reinicio");
    let b = db::snapshot(&c, &backups, "manual").unwrap();
    save(&c, "clients", json!({"name": "Después"})).unwrap();
    let safety = db::restore(&mut c, &b, &backups).unwrap();
    assert!(safety.exists());
    let n: i64 = c.query_row("SELECT COUNT(*) FROM clients", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 1, "restaurado al estado de la copia");
    // La copia de seguridad previa a la restauración conserva el estado posterior.
    let mut c2 = db::open(&dir.path().join("other.db"), &backups).unwrap();
    db::restore(&mut c2, &safety, &backups).unwrap();
    let n: i64 = c2.query_row("SELECT COUNT(*) FROM clients", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 2);
    // Archivos que no son copias válidas se rechazan.
    let junk = dir.path().join("junk.db");
    std::fs::write(&junk, b"not sqlite").unwrap();
    assert!(db::restore(&mut c, &junk, &backups).is_err());
    assert!(db::auto_backup(&c, &backups).unwrap().is_some());
    assert!(db::auto_backup(&c, &backups).unwrap().is_none(), "una automática por día");
    assert!(db::list_backups(&backups).unwrap().len() >= 3);
}

#[test]
fn newer_schema_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mc.db");
    {
        let c = db::open(&path, dir.path()).unwrap();
        c.pragma_update(None, "user_version", 99).unwrap();
    }
    assert!(db::open(&path, dir.path()).unwrap_err().0.contains("más reciente"));
}

#[test]
fn open_timer_survives_unexpected_close() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mc.db");
    let tid;
    {
        let c = db::open(&path, dir.path()).unwrap();
        let id = save(&c, "commissions", json!({"title": "Animación"})).unwrap();
        tid = timer::start(&c, id, None, None).unwrap();
        assert!(timer::start(&c, id, None, None).is_err(), "un temporizador por integrante");
        assert!(timer::start(&c, id, None, Some("Ana".into())).is_ok());
        // Se cierra sin detener (simula un cierre inesperado).
    }
    let c = db::open(&path, dir.path()).unwrap();
    let running = timer::running(&c).unwrap();
    assert_eq!(running.len(), 2);
    assert!(running.iter().any(|r| r["id"] == tid));
    let end = schema::fmt_dt(chrono::Local::now().naive_local() + chrono::Duration::seconds(5));
    timer::stop(&c, tid, Some(end)).unwrap();
    assert_eq!(timer::running(&c).unwrap().len(), 1);
}

#[test]
fn time_overlaps_and_report() {
    let c = setup();
    let id = save(&c, "commissions", json!({"title": "T", "price": "100", "currency": "USD"})).unwrap();
    save(&c, "time_entries", json!({"commission_id": id, "started_at": "2026-11-02T10:00", "ended_at": "2026-11-02T12:00"})).unwrap();
    save(&c, "time_entries", json!({"commission_id": id, "member": "Ana", "started_at": "2026-11-02T11:00", "ended_at": "2026-11-02T13:00"})).unwrap();
    assert_eq!(timer::overlaps(&c, None, "2026-11-02T11:30", Some("2026-11-02T12:30"), None).unwrap().len(), 1);
    assert_eq!(timer::overlaps(&c, Some("Ana"), "2026-11-02T09:00", Some("2026-11-02T10:30"), None).unwrap().len(), 0);
    save(&c, "payments", json!({"commission_id": id, "gross": "100", "net": "90", "currency": "USD", "method": "paypal", "date": "2026-11-03"})).unwrap();
    let r = timer::report(&c, "2026-11-01", "2026-11-30", mister_commissions_lib::money::Ccy::USD).unwrap();
    assert_eq!(r["total_seconds"], 4 * 3600);
    let cm = &r["commissions"][0];
    assert_eq!(cm["hourly"], "22.50"); // 90 / 4 h
    let shares: Vec<&str> = r["members"].as_array().unwrap().iter().map(|m| m["share"].as_str().unwrap()).collect();
    assert_eq!(shares, vec!["45.00", "45.00"]);
}

#[test]
fn planner_reads_schedule_and_blocks() {
    let c = setup();
    let today = schema::parse_date("2026-11-30").unwrap(); // lunes
    c.execute("UPDATE settings SET value = '[4,4,4,4,4,0,0]' WHERE key = 'work_hours'", []).unwrap();
    save(&c, "calendar_events", json!({"title": "Universidad", "kind": "university", "start_at": "2026-12-01T00:00", "all_day": true})).unwrap();
    save(&c, "commissions", json!({"title": "Lyric", "est_hours": "8", "due_date": "2026-12-02", "status": "in_progress"})).unwrap();
    let cap = planner::capacity(&c, today).unwrap();
    assert_eq!(cap.day(schema::parse_date("2026-12-01").unwrap()), 0.0);
    let plan = planner::schedule(&planner::load_jobs(&c).unwrap(), &cap, today);
    // Capacidad del equipo de dos (4 h + 4 h): 8 h el lunes.
    assert_eq!(cap.day(today), 8.0);
    assert_eq!(plan.jobs[0].projected_finish, schema::parse_date("2026-11-30"));
    assert!(!plan.jobs[0].late);
    // Planificador por integrante: una persona (4 h/día), martes bloqueado y 20% de margen → 9.6 h, termina el jueves: no llega.
    let (p, _) = mister_commissions_lib::production::plan(&c, today).unwrap();
    assert_eq!(p.commissions[0].remaining_hours, 9.6, "incluye el 20% de margen");
    assert_eq!(p.commissions[0].projected_finish, schema::parse_date("2026-12-03"));
    assert!(p.commissions[0].late);
    let ics = planner::ics(&c).unwrap();
    assert!(ics.contains("BEGIN:VCALENDAR") && ics.contains("SUMMARY:Entrega: Lyric") && ics.contains("DTSTART;VALUE=DATE:20261202"));
}

// ---------- OpenRouter simulado ----------

/// Servidor HTTP mínimo que responde en orden con (estado, cuerpo). Cuenta solicitudes recibidas.
async fn mock(responses: Vec<(u16, String)>) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    let hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let h2 = hits.clone();
    tokio::spawn(async move {
        for (status, body) in responses {
            let (mut s, _) = l.accept().await.unwrap();
            let mut buf = vec![0u8; 65536];
            let mut got = Vec::new();
            // Lee cabeceras y cuerpo completos según Content-Length.
            loop {
                let n = s.read(&mut buf).await.unwrap();
                if n == 0 {
                    break;
                }
                got.extend_from_slice(&buf[..n]);
                if let Some(p) = got.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&got[..p]).to_lowercase();
                    let len = head.lines().find_map(|l| l.strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0))).unwrap_or(0);
                    if got.len() >= p + 4 + len {
                        break;
                    }
                }
            }
            h2.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let resp = format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            s.write_all(resp.as_bytes()).await.unwrap();
            let _ = s.shutdown().await;
        }
    });
    (format!("http://{addr}"), hits)
}

fn chat_ok(content: &str) -> String {
    json!({"choices": [{"message": {"content": content}, "finish_reason": "stop"}], "usage": {"prompt_tokens": 900, "completion_tokens": 300, "cost": 0.000285}}).to_string()
}

fn valid_extraction() -> String {
    json!({
        "schema_version": "1.0",
        "client": {"name": "Kai", "discord": "kai#1", "email": null, "platform": "discord"},
        "commission": {"title": "Lyric video", "category_id": 1, "subcategory": null, "summary": "s", "description": null,
            "budget": {"amount": null, "currency": null}, "deadline": null, "duration_seconds": null, "resolution": null, "fps": null,
            "priority": null, "revision_count": null, "references": [], "deliverables": [], "tasks": []},
        "payment": {"method": null, "deposit_mentioned": null, "payment_claimed": null, "evidence": null},
        "analysis": {"missing_fields": ["budget"], "questions": ["¿Presupuesto?"], "ambiguities": [], "inferred_fields": [],
            "suggested_category_id": null, "suggested_new_category": null, "confidence": 0.5}
    })
    .to_string()
}

fn fast(base: &str) -> ai::Client {
    let mut c = ai::Client::new(base, "sk-or-test-key-000000000000").unwrap();
    c.backoff_ms = 5;
    c
}

#[tokio::test]
async fn openrouter_retries_transient_errors_then_succeeds() {
    let (base, hits) = mock(vec![(503, "{}".into()), (429, r#"{"error":{"code":429,"message":"rate"}}"#.into()), (200, chat_ok(&valid_extraction()))]).await;
    let out = fast(&base).chat(&json!({})).await.unwrap();
    assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 3);
    let cats = (1..=17).collect();
    let (x, _) = ai::validate(&out.content, &cats).unwrap();
    assert_eq!(x.client.name.as_deref(), Some("Kai"));
    assert_eq!(out.cost.unwrap(), d("0.000285"));
}

#[tokio::test]
async fn openrouter_gives_up_after_limited_attempts() {
    let (base, hits) = mock(vec![(500, "{}".into()), (502, "<html>".into()), (500, "{}".into()), (200, chat_ok("x"))]).await;
    let e = fast(&base).chat(&json!({})).await.unwrap_err();
    assert!(e.0.contains("3 intentos"), "{e}");
    assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 3);
}

#[tokio::test]
async fn openrouter_does_not_retry_client_errors() {
    let (base, hits) = mock(vec![(401, r#"{"error":{"code":401,"message":"No auth"}}"#.into()), (200, chat_ok("x"))]).await;
    let e = fast(&base).chat(&json!({})).await.unwrap_err();
    assert!(e.0.contains("API key"));
    assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1);
}

#[tokio::test]
async fn openrouter_error_inside_200_and_invalid_content() {
    let (base, _) = mock(vec![(200, r#"{"error":{"code":400,"message":"schema unsupported"}}"#.into())]).await;
    assert!(fast(&base).chat(&json!({})).await.unwrap_err().0.contains("schema unsupported"));
    let (base, _) = mock(vec![(200, chat_ok("Claro, aquí tienes: {not json"))]).await;
    let out = fast(&base).chat(&json!({})).await.unwrap();
    assert!(ai::validate(&out.content, &(1..=3).collect()).is_err(), "contenido inválido se rechaza");
}

#[tokio::test]
async fn offline_network_fails_cleanly() {
    // Puerto cerrado: simula sin internet.
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    drop(l);
    let e = fast(&base).chat(&json!({})).await.unwrap_err();
    assert!(e.0.contains("intentos"));
    assert!(fx::fetch(&format!("{base}/latest")).await.is_err());
    // Sin internet se sigue usando el último tipo guardado.
    let c = setup();
    assert_eq!(fx::effective(&c).unwrap(), Some(d("20")));
}

#[test]
fn ai_cache_and_monthly_budget() {
    let c = setup();
    let info = ai::ModelInfo {
        id: "m".into(),
        structured_outputs: true,
        response_format: true,
        tools: true,
        images: false,
        prompt_price: d("0.00000015"),
        completion_price: d("0.0000005"),
        context_length: None,
    };
    let h = ai::hash(&["extract", "x"]);
    assert!(ai::cache_get(&c, &h).unwrap().is_none());
    let out = ai::ChatOut { content: "{}".into(), prompt_tokens: 10, completion_tokens: 5, cost: Some(d("1.50")), cached_tokens: 0 };
    ai::record(&c, "extract", "m", &h, Some(&out), Decimal::ZERO, false, None, Some("{\"ok\":1}")).unwrap();
    assert_eq!(ai::cache_get(&c, &h).unwrap().as_deref(), Some("{\"ok\":1}"));
    // Fallidas no se cachean.
    let h2 = ai::hash(&["extract", "y"]);
    ai::record(&c, "extract", "m", &h2, None, Decimal::ZERO, false, Some("boom"), None).unwrap();
    assert!(ai::cache_get(&c, &h2).unwrap().is_none());
    let (spent, n) = ai::month_spent(&c).unwrap();
    assert_eq!((spent, n), (d("1.50"), 2));
    let est = ai::estimate_cost(3000, 2500, &info);
    assert!(ai::check_budget(&c, d("2.00"), est).is_ok());
    assert!(ai::check_budget(&c, d("1.50"), est).unwrap_err().0.contains("Límite mensual"));
}

fn tool_call(id: &str, name: &str, args: Value) -> String {
    json!({"choices": [{"message": {"role": "assistant", "content": null, "tool_calls": [{"id": id, "type": "function", "function": {"name": name, "arguments": args.to_string()}}]}, "finish_reason": "tool_calls"}],
        "usage": {"prompt_tokens": 1200, "completion_tokens": 60, "cost": 0.0002}}).to_string()
}

#[tokio::test]
async fn agent_loop_runs_tools_and_summarizes() {
    use mister_commissions_lib::{agent, commands::AppState};
    let c = setup();
    let st = AppState::new(Some(c), std::env::temp_dir(), None);
    let (base, hits) = mock(vec![
        (200, tool_call("c1", "find_client", json!({"query": "Kai"}))),
        (200, tool_call("c2", "create_client", json!({"name": "Kai", "discord": "@kai"}))),
        (200, tool_call("c3", "create_commission", json!({"title": "Lyric video Nova", "client_id": 1, "price": "80", "currency": "USD", "due_date": "2026-12-20", "video_seconds": 180}))),
        (200, tool_call("c4", "create_commission", json!({"title": "x", "hacker": true}))),
        (200, chat_ok("- Registré a Kai y su lyric video (80 USD, entrega 20 dic).")),
    ])
    .await;
    let client = fast(&base);
    let r = agent::run(&st, &client, agent::RunInput { text: "Kai quiere un lyric video de 3 min para el 20 de diciembre por 80 USD".into(), image: None, source: "chat".into(), inbox_id: None, context: None }).await.unwrap();
    assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 5);
    assert_eq!(r["run"]["status"], "done");
    assert!(r["run"]["summary"].as_str().unwrap().contains("Kai"));
    assert_eq!(r["run"]["prompt_tokens"], 4 * 1200 + 900);
    let g = st.conn().unwrap();
    let (n, title, owner): (i64, String, i64) = g.query_row("SELECT COUNT(*), MAX(title), MAX(client_id) FROM commissions", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
    assert_eq!((n, title.as_str(), owner), (1, "Lyric video Nova", 1));
    assert_eq!(r["check"]["executed"], 3, "la llamada inválida no se ejecuta");
    // El consumo queda registrado para el límite mensual.
    let spent = mister_commissions_lib::ai::month_spent(&g).unwrap();
    assert_eq!(spent.1, 5);
    drop(g);
    // Una segunda ejecución mientras otra corre se rechaza.
    st.agent_busy.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(agent::run(&st, &client, agent::RunInput { text: "x".into(), image: None, source: "chat".into(), inbox_id: None, context: None }).await.is_err());
}

#[tokio::test]
async fn discord_rest_sync_respects_rate_limit_and_roles() {
    use mister_commissions_lib::{bot, discord, settings, state::AppState, tickets};
    let st = AppState::new(Some(setup()), std::env::temp_dir(), None);
    {
        let c = st.conn().unwrap();
        settings::set_internal(&c, "discord_guild", &json!("111111111111111111")).unwrap();
        settings::set_internal(&c, "discord_team_roles", &json!(["999999999999999999"])).unwrap();
        let cfg = tickets::Cfg::load(&c);
        tickets::upsert(&c, &cfg, &tickets::Chan { id: "500".into(), name: "ticket-0007".into(), ..Default::default() }).unwrap();
    }
    let page = json!([
        {"id": "11", "type": 0, "channel_id": "500", "content": "Te paso las ilustraciones", "timestamp": "2026-11-28T10:05:00.000+00:00", "author": {"id": "8", "username": "luna"},
         "attachments": [{"filename": "capa1.png", "url": "https://cdn.discordapp.com/x/capa1.png"}]},
        {"id": "10", "type": 0, "channel_id": "500", "content": "Hola Luna, ¿qué necesitas?", "timestamp": "2026-11-28T10:00:00.000+00:00", "author": {"id": "7", "username": "hyun"}}
    ]);
    let (base, hits) = mock(vec![
        (429, r#"{"message":"rate limited","retry_after":0.05}"#.into()),
        (200, page.to_string()),
        (200, r#"{"roles":["999999999999999999"]}"#.into()),
        (404, r#"{"message":"Unknown Member"}"#.into()),
    ])
    .await;
    let ctx = bot::Ctx::new(discord::Rest::new(&base, "token-de-prueba").unwrap());
    let n = bot::sync_channel(&st, &ctx, "500", true).await.unwrap();
    assert_eq!((n, hits.load(std::sync::atomic::Ordering::SeqCst)), (2, 4));
    let c = st.conn().unwrap();
    let roles: Vec<String> = c.prepare("SELECT role FROM discord_messages ORDER BY id").unwrap().query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect();
    assert_eq!(roles, vec!["team", "client"]);
    let (cursor, opener): (i64, String) = c.query_row("SELECT last_message_id, opener_handle FROM discord_tickets", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!((cursor, opener.as_str()), (11, "luna"));
    let t = tickets::ticket_id(&c, "500").unwrap();
    let iid = tickets::enqueue(&c, t).unwrap().unwrap();
    let content: String = c.query_row("SELECT content FROM inbox WHERE id = ?", [iid], |r| r.get(0)).unwrap();
    assert!(content.contains("capa1.png") && content.contains("hyun (equipo)") && content.contains("luna (cliente)"), "{content}");
}

#[tokio::test]
async fn gemini_daily_quota_keeps_inbox_item_queued() {
    use mister_commissions_lib::{agent, agent_cmds, state::AppState};
    let st = AppState::new(Some(setup()), std::env::temp_dir(), None);
    let iid = {
        let c = st.conn().unwrap();
        let mut m = serde_json::Map::new();
        m.insert("content".into(), json!("Hola, soy Kai (kai@mail.com, +52 55 1234 5678): quiero un lyric video"));
        m.insert("source".into(), json!("discord"));
        agent_cmds::inbox_insert(&c, &m).unwrap().0
    };
    let quota = json!([{"error": {"code": 429, "status": "RESOURCE_EXHAUSTED", "message": "You exceeded your current quota.",
        "details": [{"violations": [{"quotaId": "GenerateRequestsPerDayPerProjectPerModel-FreeTier"}]}]}}]);
    let (base, hits) = mock(vec![(429, quota.to_string())]).await;
    let mut client = ai::Client::gemini(&base, "clave-de-prueba").unwrap();
    client.model = "gemini-3.1-flash-lite".into();
    let r = agent::run(&st, &client, agent::RunInput { text: "Hola, soy Kai (kai@mail.com, +52 55 1234 5678): quiero un lyric video".into(), image: None, source: "discord".into(), inbox_id: Some(iid), context: None }).await.unwrap();
    assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1, "la cuota diaria no se reintenta en bucle");
    assert_eq!(r["run"]["status"], "error");
    let c = st.conn().unwrap();
    let (status, retry, input): (String, Option<String>, String) =
        c.query_row("SELECT i.status, i.retry_at, r.input FROM inbox i JOIN ai_runs r ON r.id = i.run_id WHERE i.id = ?", [iid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
    assert_eq!(status, "pending", "queda en la cola persistente");
    assert!(retry.is_some());
    assert!(input.contains("kai@mail.com"), "el registro local conserva el original");
}

#[test]
fn migration_6_repairs_tickets_cut_by_step_limit() {
    // Base en v5 con un ticket «procesado» por un agente que se cortó y otro procesado bien.
    let mut c = rusqlite::Connection::open_in_memory().unwrap();
    c.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
    for sql in &db::MIGRATIONS[..5] {
        c.execute_batch(sql).unwrap();
    }
    c.pragma_update(None, "user_version", 5).unwrap();
    let now = "2026-11-28T10:00:00";
    c.execute_batch(&format!(
        "INSERT INTO clients (id, name, created_at, updated_at) VALUES (1, 'Luna', '{now}', '{now}');
         INSERT INTO commissions (id, code, title, client_id, currency, status, created_at, updated_at) VALUES (1, 'MC-2026-0001', 'Lyric', 1, 'USD', 'queued', '{now}', '{now}');
         INSERT INTO ai_runs (id, source, input, mode, status, summary, created_at) VALUES (1, 'discord', 'x', 'automatic', 'done', 'Se alcanzó el límite de pasos del agente; revisa las acciones realizadas.', '{now}');
         INSERT INTO ai_runs (id, source, input, mode, status, summary, created_at) VALUES (2, 'discord', 'y', 'automatic', 'done', 'Todo bien', '{now}');
         INSERT INTO inbox (id, source, content, content_hash, status, summary, run_id, created_at, updated_at) VALUES (1, 'discord', 'a', 'h1', 'processed', 'Se alcanzó el límite de pasos del agente', 1, '{now}', '{now}');
         INSERT INTO inbox (id, source, content, content_hash, status, summary, run_id, created_at, updated_at) VALUES (2, 'discord', 'b', 'h2', 'processed', 'Todo bien', 2, '{now}', '{now}');
         INSERT INTO discord_tickets (id, channel_id, guild_id, name, inbox_id, client_id, commission_id, opener_id, summary, created_at, updated_at)
           VALUES (1, '500', '1', 'ticket-1', 1, 1, 1, '777', 'parcial', '{now}', '{now}'), (2, '600', '1', 'ticket-2', 2, NULL, NULL, NULL, 'ok', '{now}', '{now}');
         INSERT INTO discord_messages (id, channel_id, role, content, created_at, processed) VALUES (10, '500', 'client', 'hola', '{now}', 1), (20, '600', 'client', 'hola', '{now}', 1);"
    ))
    .unwrap();
    db::migrate(&mut c).unwrap();
    assert_eq!(db::version(&c).unwrap(), db::MIGRATIONS.len());
    let q = |sql: &str| -> String { c.query_row(sql, [], |r| r.get::<_, Option<String>>(0)).unwrap().unwrap_or_default() };
    assert_eq!(q("SELECT proc_state FROM discord_tickets WHERE id = 1"), "pending", "el cortado vuelve a la cola");
    assert!(q("SELECT proc_error FROM discord_tickets WHERE id = 1").starts_with("Reparación"));
    assert_eq!(q("SELECT CAST(processed AS TEXT) FROM discord_messages WHERE id = 10"), "0", "se reanaliza completo");
    assert_eq!(q("SELECT proc_state FROM discord_tickets WHERE id = 2"), "processed", "el correcto no se toca");
    assert_eq!(q("SELECT CAST(processed AS TEXT) FROM discord_messages WHERE id = 20"), "1");
    assert_eq!(q("SELECT status FROM ai_runs WHERE id = 1"), "partial", "ya no figura como terminado");
    assert_eq!(q("SELECT discord_channel_id FROM commissions WHERE id = 1"), "500", "vínculo estable con el canal");
    assert_eq!(q("SELECT discord_user_id FROM clients WHERE id = 1"), "777", "vínculo estable con el usuario de Discord");
    let n: i64 = c.query_row("SELECT COUNT(*) FROM commissions", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 1, "no se borra ni duplica nada");
}
