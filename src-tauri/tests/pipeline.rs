//! Canalización de tickets por fases contra un Gemini simulado: tickets de 6 a 3000 mensajes, finalizados por
//! emoji, cuota agotada (429), reinicio a mitad de proceso, reconciliación sin duplicados y canales que no son tickets.
//! Datos sintéticos; nada sale a internet.
use mister_commissions_lib::{db, discord::Msg, pipeline, settings, state::AppState, tickets};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const BASE_ID: u64 = 1_000;

/// Gemini simulado: /models lista un Flash-Lite; /chat/completions devuelve el análisis o, en modo 1, un 429 diario.
struct Mock {
    base: String,
    chats: Arc<AtomicUsize>,
    bodies: Arc<Mutex<Vec<String>>>,
    mode: Arc<AtomicU8>,
}

async fn mock(analysis: Value) -> Mock {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1beta/openai", l.local_addr().unwrap());
    let (chats, bodies, mode) = (Arc::new(AtomicUsize::new(0)), Arc::new(Mutex::new(Vec::new())), Arc::new(AtomicU8::new(0)));
    let (c2, b2, m2) = (chats.clone(), bodies.clone(), mode.clone());
    tokio::spawn(async move {
        loop {
            let (mut s, _) = l.accept().await.unwrap();
            let (c3, b3, m3, a3) = (c2.clone(), b2.clone(), m2.clone(), analysis.clone());
            tokio::spawn(async move {
                let mut buf = vec![0u8; 1 << 16];
                let mut got = Vec::new();
                loop {
                    let n = s.read(&mut buf).await.unwrap_or(0);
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
                let req = String::from_utf8_lossy(&got).to_string();
                let (status, body) = if req.starts_with("GET") && req.contains("/models") {
                    (200, json!({"models": [{"name": "models/gemini-3.1-flash-lite", "supportedGenerationMethods": ["generateContent"], "inputTokenLimit": 1048576}]}).to_string())
                } else if m3.load(Ordering::SeqCst) == 1 {
                    c3.fetch_add(1, Ordering::SeqCst);
                    (429, json!([{"error": {"code": 429, "status": "RESOURCE_EXHAUSTED", "message": "quota", "details": [{"violations": [{"quotaId": "GenerateRequestsPerDayPerProjectPerModel-FreeTier"}]}]}}]).to_string())
                } else {
                    c3.fetch_add(1, Ordering::SeqCst);
                    b3.lock().unwrap().push(req.clone());
                    (200, json!({"choices": [{"message": {"content": a3.to_string()}, "finish_reason": "stop"}], "usage": {"prompt_tokens": 5000, "completion_tokens": 700, "prompt_tokens_details": {"cached_tokens": 1000}}}).to_string())
                };
                let resp = format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let _ = s.write_all(resp.as_bytes()).await;
                let _ = s.shutdown().await;
            });
        }
    });
    Mock { base, chats, bodies, mode }
}

fn ev(n: u64) -> Value {
    json!([format!("m:{}", BASE_ID + n)])
}

/// Análisis válido (TicketAnalysisV2) que el modelo simulado devuelve.
fn analysis() -> Value {
    let unknown = json!({"value": null, "certainty": "unknown", "evidence": []});
    json!({
        "schema_version": "2.0", "is_commission_request": true,
        "client": {"display_name": "Luna", "discord_handle": "luna_vt"},
        "title": {"value": "Lyric video «Starlight»", "certainty": "confirmed", "evidence": ev(0)},
        "category_id": {"value": 1, "certainty": "confirmed", "evidence": ev(0)},
        "production_status": {"value": "in_progress", "certainty": "inferred", "evidence": ev(1)},
        "agreed_price": {"value": {"amount": "80.00", "currency": "USD"}, "certainty": "confirmed", "evidence": ev(1)},
        "budget_mentioned": {"value": {"amount": "100", "currency": "USD"}, "certainty": "suggested", "evidence": ev(0)},
        "deposit": unknown,
        "due_date": {"value": "2026-12-20", "certainty": "confirmed", "evidence": ev(1)},
        "start_date": unknown,
        "video_seconds": {"value": 180, "certainty": "confirmed", "evidence": ev(0)},
        "complexity": {"value": "medium", "certainty": "inferred", "evidence": []},
        "description": "Lyric video de 3 minutos para la canción Starlight.",
        "requirements": [{"text": "1920x1080, 30 fps", "certainty": "confirmed", "evidence": ev(0)}, {"text": "Tipografía manuscrita", "certainty": "suggested", "evidence": []}],
        "materials": {"status": "partial", "received": ["portada"], "missing": ["letra final"]},
        "references": [{"url": "https://example.com/ref.png", "note": "estilo", "evidence": ev(0)}],
        "tasks": [
            {"title": "Storyboard", "skill": "lyric video", "hours": 2, "done": true, "evidence": ev(3)},
            {"title": "Animación de letras", "skill": "lyric video", "hours": 6, "done": false, "evidence": []},
            {"title": "Render final", "skill": "edición", "hours": null, "done": true, "evidence": []}
        ],
        "payments": [{"kind": "deposit", "amount": "40.00", "currency": "USD", "status": "claimed_by_client", "method": "PayPal", "date": "2026-11-20", "evidence": ev(2)}],
        "change_requests": [],
        "agreements": [{"text": "Entrega el 20 de diciembre", "current": true, "evidence": ev(1)}],
        "missing_info": ["letra final"], "conflicts": [], "waiting_on": "client",
        "summary": "Luna pidió un lyric video de 3 min por 80 USD con entrega el 20 de diciembre; dice haber pagado 40 USD de anticipo."
    })
}

fn state() -> Arc<AppState> {
    let c = db::open_memory().unwrap();
    mister_commissions_lib::fx::record(&c, rust_decimal::Decimal::new(195, 1), "manual", Some("prueba"), "2026-11-01").unwrap();
    for (k, v) in [("ai_privacy_ack", json!(true)), ("ai_rpm", json!(60)), ("ai_rpd", json!(1000)), ("discord_ai_notice", json!(false)), ("discord_guild", json!("111111111111111111"))] {
        settings::set_internal(&c, k, &v).unwrap();
    }
    Arc::new(AppState::new(Some(c), std::env::temp_dir(), None))
}

fn msg(channel: &str, i: u64, author: &str, role_team: bool, text: &str) -> Msg {
    Msg {
        id: BASE_ID + i,
        channel_id: channel.into(),
        author_id: author.into(),
        author: if role_team { "Hyun".into() } else { "Luna".into() },
        handle: if role_team { "hyun".into() } else { "luna_vt".into() },
        roles: if role_team { vec!["9".into()] } else { vec![] },
        content: text.into(),
        at: "2026-11-20T10:00:00".into(),
        ..Default::default()
    }
}

/// Ticket sintético con `n` mensajes (los primeros cuatro con los datos clave; el resto, conversación de relleno).
fn ticket(st: &AppState, channel: &str, name: &str, n: u64) -> i64 {
    let c = st.conn().unwrap();
    c.execute("UPDATE settings SET value = '[\"9\"]' WHERE key = 'discord_team_roles'", []).unwrap();
    let cfg = tickets::Cfg::load(&c);
    let (t, _) = tickets::upsert(&c, &cfg, &tickets::Chan { id: channel.into(), name: name.into(), parent: Some("100".into()), ..Default::default() }).unwrap();
    c.execute("UPDATE discord_tickets SET opener_id = '555', notice_sent = 1 WHERE id = ?", [t]).unwrap();
    let key = [
        "Hola, quiero un lyric video de 3 minutos para Starlight, 1920x1080 30 fps. Presupuesto ~100 USD. Mi correo es luna@mail.com",
        "Perfecto: 80 USD y entrega el 20 de diciembre. ¿Te parece?",
        "¡Sí! Te mandé 40 USD de anticipo por PayPal.",
        "Ya terminé el storyboard.",
    ];
    for i in 0..n {
        let team = i % 2 == 1;
        let text = if (i as usize) < key.len() { key[i as usize].to_string() } else { format!("Mensaje {i}: comentario sobre colores, tipografías, ritmo de la letra y ajustes de la escena número {}.", i % 17) };
        let m = msg(channel, i, if team { "42" } else { "555" }, team, &text);
        tickets::store(&c, &cfg, "999", t, &m).unwrap();
    }
    c.execute("UPDATE discord_tickets SET due_at = '2000-01-01T00:00:00' WHERE id = ?", [t]).unwrap();
    t
}

fn count(st: &AppState, sql: &str) -> i64 {
    st.conn().unwrap().query_row(sql, [], |r| r.get(0)).unwrap()
}

#[tokio::test]
async fn phased_pipeline_end_to_end() {
    let m = mock(analysis()).await;
    std::env::set_var("MC_GEMINI_BASE", &m.base);
    std::env::set_var("MC_SECRET_GEMINI_API_KEY", "AIza-clave-de-prueba-0000000000000");

    // ---- Tickets de distintos tamaños: una llamada por bloque, nunca una por registro ----
    for n in [6u64, 66, 164, 637, 3000] {
        let st = state();
        let ch = format!("c{n}");
        let t = ticket(&st, &ch, &format!("ticket-{n}"), n);
        let before = m.chats.load(Ordering::SeqCst);
        assert_eq!(pipeline::next(&st.conn().unwrap()).unwrap(), Some(t));
        let state = pipeline::process(&st, t).await.unwrap();
        let calls = m.chats.load(Ordering::SeqCst) - before;
        let err: Option<String> = st.conn().unwrap().query_row("SELECT proc_error FROM discord_tickets WHERE id = ?", [t], |r| r.get(0)).unwrap();
        assert_eq!(state, "processed", "ticket de {n} mensajes: {err:?}");
        let chunks_max = (n as usize).div_ceil(400).max(n as usize * 110 / 60_000 + 1);
        assert!(calls >= 1 && calls <= chunks_max + 1, "{n} mensajes → {calls} llamadas");
        if n == 3000 {
            assert!(calls >= 2, "los tickets enormes se dividen en bloques");
        }
        let cid: i64 = st.conn().unwrap().query_row("SELECT id FROM commissions WHERE discord_channel_id = ?", [&ch], |r| r.get(0)).unwrap();
        let (price, due, status, refs, pend): (String, String, String, String, String) = st
            .conn()
            .unwrap()
            .query_row("SELECT price, due_date, status, refs, pending_info FROM commissions WHERE id = ?", [cid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
            .unwrap();
        assert_eq!((price.as_str(), due.as_str(), status.as_str()), ("80.00", "2026-12-20", "queued"), "solo datos confirmados; sin emoji = pendiente");
        assert!(refs.contains("example.com") && pend.contains("letra final"));
        assert_eq!(count(&st, "SELECT COUNT(*) FROM commissions"), 1);
        assert_eq!(count(&st, "SELECT COUNT(*) FROM clients WHERE discord_user_id = '555'"), 1, "cliente por ID estable de Discord");
        assert_eq!(count(&st, "SELECT COUNT(*) FROM tasks WHERE title = 'Storyboard' AND done = 1"), 1, "terminada con evidencia");
        assert_eq!(count(&st, "SELECT COUNT(*) FROM tasks WHERE title = 'Render final' AND done = 1"), 0, "sin evidencia no se marca terminada");
        assert_eq!(count(&st, "SELECT COUNT(*) FROM payments WHERE confirmed = 0 AND gross = '40.00'"), 1, "pago declarado, sin verificar");
        assert_eq!(count(&st, "SELECT COUNT(*) FROM payments WHERE confirmed = 1"), 0);
        assert_eq!(count(&st, &format!("SELECT COUNT(*) FROM discord_messages WHERE channel_id = '{ch}' AND processed = 0")), 0);
        assert_eq!(count(&st, "SELECT COUNT(*) FROM ai_requests WHERE action = 'ticket' AND cached_tokens = 1000"), calls as i64, "cada solicitud queda contabilizada");
        let tasks = count(&st, "SELECT COUNT(*) FROM tasks");
        // Reconciliar (sin IA) y repetir no duplica nada.
        pipeline::action(&st, t, "reconcile").unwrap();
        assert_eq!((count(&st, "SELECT COUNT(*) FROM commissions"), count(&st, "SELECT COUNT(*) FROM payments"), count(&st, "SELECT COUNT(*) FROM tasks")), (1, 1, tasks));
        assert_eq!(m.chats.load(Ordering::SeqCst) - before, calls, "reconciliar no llama a la IA");
        // Mensaje nuevo: solo se analiza lo nuevo (una llamada).
        {
            let c = st.conn().unwrap();
            let cfg = tickets::Cfg::load(&c);
            tickets::store(&c, &cfg, "999", t, &msg(&ch, n + 10, "555", false, "¿Podemos añadir una escena final con fuegos artificiales?")).unwrap();
            c.execute("UPDATE discord_tickets SET due_at = '2000-01-01T00:00:00' WHERE id = ?", [t]).unwrap();
        }
        let b2 = m.chats.load(Ordering::SeqCst);
        assert_eq!(pipeline::process(&st, t).await.unwrap(), "processed");
        assert_eq!(m.chats.load(Ordering::SeqCst) - b2, 1);
        assert_eq!(count(&st, "SELECT COUNT(*) FROM commissions"), 1);
    }
    // Privacidad: correos y teléfonos nunca llegan al proveedor.
    assert!(m.bodies.lock().unwrap().iter().all(|b| !b.contains("luna@mail.com")));
    assert!(m.bodies.lock().unwrap().iter().any(|b| b.contains("[correo]")));

    // ---- Finalizado por emoji: historial, sin plantilla ni planificación de producción ----
    let st = state();
    let t = ticket(&st, "cfin", "✅ticket-77", 6);
    assert_eq!(pipeline::process(&st, t).await.unwrap(), "processed");
    let (status, ntasks): (String, i64) = st.conn().unwrap().query_row("SELECT status, (SELECT COUNT(*) FROM tasks) FROM commissions", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!((status.as_str(), ntasks), ("finished", 0));
    let v = tickets::view(&st.conn().unwrap(), 0.0).unwrap();
    assert_eq!((v[0]["finished"].as_bool(), v[0]["unanswered"].as_bool()), (Some(true), Some(false)));
    // Contradicción entre el emoji y la conversación queda explicada (aquí la conversación no lo confirma: sin conflicto).
    assert_eq!(v[0]["state"], "processed");

    // ---- Cuota agotada (429 diario) y reanudación sin duplicar ----
    let st = state();
    let t = ticket(&st, "cq", "ticket-q", 66);
    m.mode.store(1, Ordering::SeqCst);
    assert_eq!(pipeline::process(&st, t).await.unwrap(), "quota");
    let (ps, retry): (String, Option<String>) = st.conn().unwrap().query_row("SELECT proc_state, proc_retry_at FROM discord_tickets WHERE id = ?", [t], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert!(ps == "quota" && retry.is_some(), "en espera de cuota con hora de reintento");
    assert_eq!(count(&st, "SELECT COUNT(*) FROM commissions"), 0, "nada a medias");
    assert_eq!(count(&st, "SELECT COUNT(*) FROM discord_messages WHERE processed = 0"), 66, "los mensajes siguen guardados para después");
    assert!(pipeline::next(&st.conn().unwrap()).unwrap().is_none(), "no se reintenta antes de tiempo");
    m.mode.store(0, Ordering::SeqCst);
    pipeline::action(&st, t, "resume").unwrap();
    // spawn() lo procesaría en segundo plano; aquí se espera a que termine.
    for _ in 0..100 {
        if !st.pipeline_busy.load(Ordering::SeqCst) && count(&st, "SELECT COUNT(*) FROM commissions") == 1 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(count(&st, "SELECT COUNT(*) FROM commissions"), 1);

    // ---- Reinicio del servidor a mitad del análisis: se reanuda desde lo guardado ----
    let st = state();
    let t = ticket(&st, "cr", "ticket-r", 164);
    st.conn().unwrap().execute("UPDATE discord_tickets SET proc_state = 'analyzing', pending = 0 WHERE id = ?", [t]).unwrap();
    assert_eq!(pipeline::next(&st.conn().unwrap()).unwrap(), Some(t), "un proceso interrumpido se retoma");
    assert_eq!(pipeline::process(&st, t).await.unwrap(), "processed");
    assert_eq!(count(&st, "SELECT COUNT(*) FROM commissions"), 1);

    // ---- Canal que no es un ticket (varios clientes distintos): se archiva sin gastar cuota ----
    let st = state();
    let c = st.conn().unwrap();
    let cfg = tickets::Cfg::load(&c);
    let (t, _) = tickets::upsert(&c, &cfg, &tickets::Chan { id: "cpanel".into(), name: "abre-tu-ticket".into(), parent: Some("100".into()), ..Default::default() }).unwrap();
    for (i, a) in ["1", "2", "3"].iter().enumerate() {
        tickets::store(&c, &cfg, "999", t, &msg("cpanel", i as u64, a, false, "¿cómo abro un ticket?")).unwrap();
    }
    drop(c);
    let b = m.chats.load(Ordering::SeqCst);
    assert_eq!(pipeline::process(&st, t).await.unwrap(), "ignored");
    assert_eq!(m.chats.load(Ordering::SeqCst), b);
    assert_eq!(count(&st, "SELECT COUNT(*) FROM discord_tickets WHERE status = 'ignored'"), 1);
    assert_eq!(count(&st, "SELECT COUNT(*) FROM discord_messages WHERE channel_id = 'cpanel'"), 3, "no se borra ninguna conversación");
}

#[test]
fn validation_downgrades_unsupported_facts() {
    let mut a: pipeline::Analysis = serde_json::from_value(analysis()).unwrap();
    a.agreed_price.evidence = vec!["m:999999".into()];
    a.due_date.value = Some("20/12/2026".into());
    a.payments[0].evidence.clear();
    a.tasks[0].evidence = vec!["m:inventado".into()];
    let exists = |id: &str| id == "m:1000" || id == "m:1001";
    let cats = [1i64].into_iter().collect();
    let problems = pipeline::validate(&mut a, &exists, &cats);
    assert_eq!(a.agreed_price.certainty, "inferred", "sin evidencia real no es confirmado");
    assert!(a.due_date.value.is_none() && problems.iter().any(|p| p.contains("fecha")));
    assert!(a.payments.is_empty(), "un pago sin evidencia se descarta");
    assert!(!a.tasks[0].done, "terminada solo con evidencia");
    let merged = pipeline::merge(a.clone(), pipeline::Analysis { summary: "nuevo".into(), ..Default::default() });
    assert_eq!(merged.title, a.title, "un bloque sin datos no borra lo anterior");
    assert_eq!(merged.summary, "nuevo");
    let s = pipeline::schema_json().to_string();
    assert!(s.contains("is_commission_request") && s.contains("certainty"));
}
