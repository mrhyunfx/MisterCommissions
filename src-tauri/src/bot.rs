//! Bot de Discord: Gateway en tiempo real (twilight-gateway: identificación, latido, reanudación y reconexión) +
//! REST oficial para historial, comandos slash y avisos. Corre en la app de escritorio o en el servidor (VPS).
//! Flujo: evento → caché local (SQLite) → lote por ticket con debounce → bandeja → agente GLM con herramientas.
//! Nunca responde a clientes por su cuenta: solo publica el aviso de IA y escribe en el canal administrativo.
use crate::discord::{self, Rest};
use crate::error::*;
use crate::state::AppState;
use crate::tickets::{self, Cfg, Chan};
use crate::{brief, schema, secrets, settings, tools};
use futures_util::StreamExt;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;
use twilight_gateway::{Intents, Message, Shard, ShardId, ShardState};

#[derive(Debug, Clone, Default, Serialize)]
pub struct Status {
    pub state: String,
    pub error: Option<String>,
    pub user: Option<String>,
    pub app_id: Option<String>,
    pub guild_name: Option<String>,
    pub connected_at: Option<String>,
    pub last_event_at: Option<String>,
    pub progress: Option<String>,
    pub log: Vec<String>,
}

#[derive(Debug, Clone)]
pub enum Job {
    Commands,
    Catchup,
    Import,
    Channel { id: String, from_start: bool },
}

pub struct Ctx {
    pub rest: Rest,
    pub me: Mutex<String>,
    pub app_id: Mutex<String>,
    pub chans: Mutex<HashMap<String, Chan>>,
    roles: Mutex<HashMap<String, Vec<String>>>,
}

impl Ctx {
    pub fn new(rest: Rest) -> Self {
        Ctx { rest, me: Default::default(), app_id: Default::default(), chans: Default::default(), roles: Default::default() }
    }
    fn me(&self) -> String {
        self.me.lock().map(|g| g.clone()).unwrap_or_default()
    }
}

fn log(st: &AppState, msg: impl Into<String>) {
    let msg = msg.into();
    eprintln!("discord: {msg}");
    if let Ok(mut s) = st.bot.lock() {
        s.log.insert(0, format!("{} · {msg}", schema::now().replace('T', " ")));
        s.log.truncate(40);
    }
}
fn set(st: &AppState, f: impl FnOnce(&mut Status)) {
    if let Ok(mut s) = st.bot.lock() {
        f(&mut s);
    }
}

fn token() -> Option<String> {
    secrets::get_named(secrets::DISCORD).ok().flatten()
}

// ---------- Comandos para la interfaz ----------

pub fn set_token(st: &AppState, token: String) -> R<()> {
    secrets::set_named(secrets::DISCORD, &token)?;
    st.bot_restart.notify_one();
    Ok(())
}

pub fn clear_token(st: &AppState) -> R<()> {
    secrets::clear_named(secrets::DISCORD)?;
    st.bot_restart.notify_one();
    Ok(())
}

pub fn status(st: &AppState) -> R<Value> {
    let c = st.conn()?;
    let s = st.bot.lock().map(|s| s.clone()).unwrap_or_default();
    let counts: (i64, i64, i64) = c.query_row(
        "SELECT COUNT(*), COALESCE(SUM(status = 'open'), 0), COALESCE(SUM(pending > 0), 0) FROM discord_tickets WHERE status != 'deleted'",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    Ok(json!({
        "has_token": token().is_some(),
        "bot": s,
        "invite": s.app_id.as_deref().map(discord::invite_url),
        "tickets": counts.0, "open": counts.1, "queued": counts.2,
        "runs_today": tickets::runs_today(&c)?,
        "running": st.bot_jobs.lock().map(|j| j.is_some()).unwrap_or(false),
    }))
}

/// Comprueba el token: bot, aplicación (para la invitación e intents) y servidores donde está.
pub async fn check(_st: &AppState) -> R<Value> {
    let rest = Rest::new(discord::API, &token().ok_or("Primero guarda el token del bot.")?)?;
    let me = rest.get("/users/@me").await?;
    let app = rest.get("/oauth2/applications/@me").await?;
    let guilds = rest.get("/users/@me/guilds").await?;
    let flags = app["flags"].as_u64().unwrap_or(0);
    let content_intent = flags & ((1 << 18) | (1 << 19)) != 0;
    let app_id = app["id"].as_str().unwrap_or("");
    Ok(json!({
        "user": me["username"], "id": me["id"], "app_id": app_id, "invite": discord::invite_url(app_id),
        "message_content_intent": content_intent,
        "guilds": guilds.as_array().into_iter().flatten().map(|g| json!({"id": g["id"], "name": g["name"]})).collect::<Vec<_>>(),
    }))
}

/// Categorías, canales de texto y roles de un servidor para elegirlos en Configuración.
pub async fn layout(_st: &AppState, guild: String) -> R<Value> {
    if guild.is_empty() || !guild.chars().all(|c| c.is_ascii_digit()) {
        return err("Elige un servidor.");
    }
    let rest = Rest::new(discord::API, &token().ok_or("Primero guarda el token del bot.")?)?;
    let chans = rest.get(&format!("/guilds/{guild}/channels")).await?;
    let roles = rest.get(&format!("/guilds/{guild}/roles")).await?;
    let mut list: Vec<Value> = chans.as_array().cloned().unwrap_or_default();
    list.sort_by_key(|c| c["position"].as_i64().unwrap_or(0));
    let pick = |kinds: &[i64]| -> Vec<Value> {
        list.iter().filter(|c| kinds.contains(&c["type"].as_i64().unwrap_or(-1))).map(|c| json!({"id": c["id"], "name": c["name"], "parent": c["parent_id"], "type": c["type"]})).collect()
    };
    Ok(json!({
        "categories": pick(&[4]),
        "channels": pick(&[0, 5, 15]),
        "roles": roles.as_array().into_iter().flatten().filter(|r| r["managed"] != true && r["name"] != "@everyone").map(|r| json!({"id": r["id"], "name": r["name"]})).collect::<Vec<_>>(),
    }))
}

pub fn tickets(st: &AppState) -> R<Value> {
    let c = st.conn()?;
    let cfg = Cfg::load(&c);
    Ok(json!({"tickets": tickets::view(&c, cfg.unanswered_hours)?, "guild": cfg.guild}))
}

pub fn request(st: &AppState, job: Job) -> R<Value> {
    let g = st.bot_jobs.lock().map_err(|_| AppError("Bot bloqueado.".into()))?;
    let tx = g.as_ref().ok_or("El bot de Discord no está conectado. Revisa el token, el servidor elegido y que la sincronización esté activada.")?;
    tx.send(job).map_err(|_| AppError("El bot de Discord se está reiniciando; inténtalo en unos segundos.".into()))?;
    Ok(json!({"ok": true}))
}

/// Sincronización manual: trae lo pendiente de Discord y procesa los lotes sin esperar el debounce.
pub fn sync_now(st: &AppState, ticket_id: Option<i64>) -> R<Value> {
    let channel: Option<String> = {
        let c = st.conn()?;
        match ticket_id {
            Some(t) => {
                c.execute("UPDATE discord_tickets SET due_at = ? WHERE id = ?", params![schema::now(), t])?;
                c.query_row("SELECT channel_id FROM discord_tickets WHERE id = ?", [t], |r| r.get(0)).optional()?
            }
            None => {
                c.execute("UPDATE discord_tickets SET due_at = ? WHERE pending > 0", [schema::now()])?;
                None
            }
        }
    };
    match channel {
        Some(id) => request(st, Job::Channel { id, from_start: false }),
        None => request(st, Job::Catchup),
    }
}

// ---------- Ejecución ----------

/// Arranca el bot (se reinicia solo al cambiar la configuración). Debe llamarse dentro de tokio.
pub fn spawn(st: Arc<AppState>) {
    tokio::spawn(async move {
        loop {
            let (cfg, tok) = match st.conn() {
                Ok(c) => (Cfg::load(&c), token()),
                Err(_) => (Cfg::default(), None),
            };
            let missing = if st.remote_mode.load(std::sync::atomic::Ordering::SeqCst) {
                Some("Modo remoto: el bot de Discord se ejecuta en el servidor")
            } else if !cfg.enabled {
                Some("Sincronización desactivada")
            } else if tok.is_none() {
                Some("Falta el token del bot")
            } else if cfg.guild.is_empty() {
                Some("Falta elegir el servidor")
            } else {
                None
            };
            if let Some(m) = missing {
                set(&st, |s| {
                    s.state = "off".into();
                    s.error = (m.starts_with("Falta")).then(|| m.to_string());
                    s.progress = m.starts_with("Modo remoto").then(|| m.to_string());
                });
                let _ = tokio::time::timeout(Duration::from_secs(120), st.bot_restart.notified()).await;
                continue;
            }
            if cfg.since.is_empty() {
                if let Ok(c) = st.conn() {
                    let _ = settings::set_internal(&c, "discord_since", &json!(schema::now()));
                }
            }
            let ctx = match Rest::new(discord::API, tok.as_deref().unwrap_or("")) {
                Ok(r) => Arc::new(Ctx::new(r)),
                Err(e) => {
                    log(&st, e.0);
                    tokio::time::sleep(Duration::from_secs(60)).await;
                    continue;
                }
            };
            let (tx, rx) = mpsc::unbounded_channel();
            if let Ok(mut g) = st.bot_jobs.lock() {
                *g = Some(tx);
            }
            let worker = tokio::spawn(worker(st.clone(), ctx.clone(), rx));
            let proc = tokio::spawn(processor(st.clone(), ctx.clone()));
            set(&st, |s| {
                s.state = "connecting".into();
                s.error = None;
            });
            let fatal = gateway(&st, &ctx, tok.unwrap_or_default()).await;
            worker.abort();
            proc.abort();
            if let Ok(mut g) = st.bot_jobs.lock() {
                *g = None;
            }
            match fatal {
                Some(e) => {
                    log(&st, &e);
                    set(&st, |s| {
                        s.state = "error".into();
                        s.error = Some(e);
                    });
                    // Error que no se arregla reintentando (token o intents): espera a que cambie la configuración.
                    let _ = tokio::time::timeout(Duration::from_secs(900), st.bot_restart.notified()).await;
                }
                None => set(&st, |s| s.state = "restarting".into()),
            }
        }
    });
}

/// Bucle del Gateway. Devuelve Some(error) si Discord cerró la sesión de forma definitiva; None al reiniciar.
async fn gateway(st: &Arc<AppState>, ctx: &Arc<Ctx>, token: String) -> Option<String> {
    let mut shard = Shard::new(ShardId::ONE, token, Intents::from_bits_truncate(discord::INTENTS));
    loop {
        tokio::select! {
            _ = st.bot_restart.notified() => return None,
            item = shard.next() => match item {
                None => return Some("La conexión con Discord se cerró.".into()),
                Some(Ok(Message::Text(t))) => {
                    if let Err(e) = on_payload(st, ctx, &t).await {
                        log(st, format!("evento: {e}"));
                    }
                }
                Some(Ok(Message::Close(frame))) => {
                    let code = frame.as_ref().map(|f| f.code).unwrap_or(0);
                    if shard.state() == ShardState::FatallyClosed {
                        return Some(match code {
                            4004 => "Discord rechazó el token del bot (4004). Copia de nuevo el token.".into(),
                            4013 | 4014 => "Faltan intents: activa «Message Content Intent» en el Developer Portal › Bot (4014).".into(),
                            c => format!("Discord cerró la sesión ({c})."),
                        });
                    }
                    set(st, |s| s.state = "reconnecting".into());
                    log(st, format!("desconectado ({code}); reconectando y recuperando lo pendiente…"));
                }
                Some(Err(e)) => log(st, format!("Gateway: {e}")),
            }
        }
    }
}

fn send_job(st: &AppState, job: Job) {
    if let Ok(g) = st.bot_jobs.lock() {
        if let Some(tx) = g.as_ref() {
            let _ = tx.send(job);
        }
    }
}

pub async fn on_payload(st: &Arc<AppState>, ctx: &Arc<Ctx>, text: &str) -> R<()> {
    let v: Value = serde_json::from_str(text)?;
    if v["op"] != 0 {
        return Ok(());
    }
    let t = v["t"].as_str().unwrap_or("");
    let d = &v["d"];
    set(st, |s| s.last_event_at = Some(schema::now()));
    let cfg = Cfg::load(&*st.conn()?);
    let ours = |g: &Value| g.as_str() == Some(cfg.guild.as_str());
    match t {
        "READY" => {
            if let Ok(mut m) = ctx.me.lock() {
                *m = d["user"]["id"].as_str().unwrap_or("").into();
            }
            let app = d["application"]["id"].as_str().unwrap_or("").to_string();
            if let Ok(mut a) = ctx.app_id.lock() {
                *a = app.clone();
            }
            set(st, |s| {
                s.state = "connected".into();
                s.user = d["user"]["username"].as_str().map(String::from);
                s.app_id = Some(app);
                s.connected_at = Some(schema::now());
                s.error = None;
            });
            log(st, "conectado al Gateway");
            send_job(st, Job::Commands);
        }
        "RESUMED" => {
            set(st, |s| s.state = "connected".into());
            log(st, "sesión reanudada (Discord reenvía los eventos perdidos)");
        }
        "GUILD_CREATE" if ours(&d["id"]) => {
            set(st, |s| s.guild_name = d["name"].as_str().map(String::from));
            if let Ok(mut m) = ctx.chans.lock() {
                for ch in d["channels"].as_array().into_iter().flatten().chain(d["threads"].as_array().into_iter().flatten()) {
                    if let Some(c) = Chan::from(ch) {
                        m.insert(c.id.clone(), c);
                    }
                }
            }
            reconcile(st, ctx, &cfg)?;
            send_job(st, Job::Catchup);
        }
        "CHANNEL_CREATE" | "CHANNEL_UPDATE" | "THREAD_CREATE" | "THREAD_UPDATE" if ours(&d["guild_id"]) => {
            if let Some(ch) = Chan::from(d) {
                on_channel(st, ctx, &cfg, ch, t.ends_with("CREATE"))?;
            }
        }
        "THREAD_LIST_SYNC" if ours(&d["guild_id"]) => {
            for th in d["threads"].as_array().into_iter().flatten() {
                if let Some(ch) = Chan::from(th) {
                    on_channel(st, ctx, &cfg, ch, false)?;
                }
            }
        }
        "CHANNEL_DELETE" | "THREAD_DELETE" if ours(&d["guild_id"]) => {
            let id = d["id"].as_str().unwrap_or("");
            if let Some(t) = tickets::set_status(&*st.conn()?, id, "deleted")? {
                st.notify("discord", t);
            }
        }
        "MESSAGE_CREATE" if ours(&d["guild_id"]) => on_message(st, ctx, &cfg, d)?,
        "MESSAGE_UPDATE" if ours(&d["guild_id"]) => {
            if let Some(t) = tickets::edit(&*st.conn()?, &cfg, d)? {
                st.notify("discord", t);
            }
        }
        "MESSAGE_DELETE" | "MESSAGE_DELETE_BULK" if ours(&d["guild_id"]) => {
            let ids: Vec<u64> = match d["ids"].as_array() {
                Some(a) => a.iter().map(discord::id_of).collect(),
                None => vec![discord::id_of(&d["id"])],
            };
            if let Some(t) = tickets::delete(&*st.conn()?, &ids)? {
                st.notify("discord", t);
            }
        }
        "INTERACTION_CREATE" if ours(&d["guild_id"]) => {
            let (st, ctx, d) = (st.clone(), ctx.clone(), d.clone());
            tokio::spawn(async move {
                if let Err(e) = interaction(&st, &ctx, &d).await {
                    log(&st, format!("comando: {e}"));
                }
            });
        }
        _ => {}
    }
    Ok(())
}

fn on_channel(st: &AppState, ctx: &Ctx, cfg: &Cfg, ch: Chan, created: bool) -> R<()> {
    let ticket = {
        let mut m = ctx.chans.lock().map_err(|_| AppError("caché".into()))?;
        m.insert(ch.id.clone(), ch.clone());
        tickets::is_ticket(cfg, &m, &ch)
    };
    let c = st.conn()?;
    if ticket {
        let (id, new) = tickets::upsert(&c, cfg, &ch)?;
        if new {
            // Ticket nuevo o recién detectado: se lee y analiza su conversación completa (también los anteriores).
            let _ = created;
            send_job(st, Job::Channel { id: ch.id.clone(), from_start: true });
        }
        st.notify("discord", id);
    } else if let Some(id) = tickets::ticket_id(&c, &ch.id) {
        // Movido fuera de las categorías de tickets (p. ej. a «Cerrados»).
        tickets::set_status(&c, &ch.id, "closed")?;
        st.notify("discord", id);
    }
    Ok(())
}

/// Al conectar: tickets nuevos, borrados mientras no estábamos y cursores de tickets antiguos.
fn reconcile(st: &AppState, ctx: &Ctx, cfg: &Cfg) -> R<()> {
    let chans = ctx.chans.lock().map_err(|_| AppError("caché".into()))?.clone();
    let c = st.conn()?;
    let mut q = c.prepare("SELECT channel_id FROM discord_tickets WHERE kind = 'channel' AND status != 'deleted'")?;
    let known: Vec<String> = q.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
    for id in known.iter().filter(|id| !chans.contains_key(*id)) {
        tickets::set_status(&c, id, "deleted")?;
    }
    for ch in chans.values().filter(|ch| tickets::is_ticket(cfg, &chans, ch)) {
        let (id, new) = tickets::upsert(&c, cfg, ch)?;
        // Tickets nuevos o que aún no tienen conversación guardada (detectados antes con el cursor al final):
        // se lee su historial una vez para analizarlo. Los finalizados quedan como historial; los activos generan tareas.
        let empty: bool = c.query_row("SELECT NOT EXISTS(SELECT 1 FROM discord_messages WHERE channel_id = ?)", [&ch.id], |r| r.get(0))?;
        if new || (empty && ch.last_message > 0) {
            send_job(st, Job::Channel { id: ch.id.clone(), from_start: true });
        }
        let _ = id;
    }
    st.notify("discord", 0);
    Ok(())
}

fn on_message(st: &AppState, ctx: &Ctx, cfg: &Cfg, d: &Value) -> R<()> {
    let Some(m) = discord::parse_msg(d) else { return Ok(()) };
    if !m.bot && !m.roles.is_empty() {
        if let Ok(mut r) = ctx.roles.lock() {
            r.insert(m.author_id.clone(), m.roles.clone());
        }
    }
    let c = st.conn()?;
    let mut tid = tickets::ticket_id(&c, &m.channel_id);
    if tid.is_none() && m.bot && m.content.contains("[embed]") && (cfg.ticket_bots.is_empty() || cfg.ticket_bots.contains(&m.author_id)) {
        // Mensaje inicial de un bot de tickets en un canal del ámbito que no coincidió con los patrones de nombre.
        let chans = ctx.chans.lock().map_err(|_| AppError("caché".into()))?.clone();
        if let Some(ch) = chans.get(&m.channel_id).filter(|ch| tickets::in_scope(cfg, &chans, ch) && [0, 5, 10, 11, 12].contains(&ch.kind)) {
            tid = Some(tickets::upsert(&c, cfg, ch)?.0);
        }
    }
    if let Some(t) = tid {
        tickets::store(&c, cfg, &ctx.me(), t, &m)?;
        st.notify("discord", t);
    }
    Ok(())
}

// ---------- Trabajos en segundo plano (REST) ----------

async fn worker(st: Arc<AppState>, ctx: Arc<Ctx>, mut rx: mpsc::UnboundedReceiver<Job>) {
    while let Some(job) = rx.recv().await {
        let r = match &job {
            Job::Commands => register_commands(&st, &ctx).await,
            Job::Catchup => catchup(&st, &ctx).await,
            Job::Import => import(&st, &ctx).await,
            Job::Channel { id, from_start } => sync_channel(&st, &ctx, id, *from_start).await.map(|_| ()),
        };
        if let Err(e) = r {
            log(&st, format!("{job:?}: {e}"));
        }
    }
}

async fn member_roles(ctx: &Ctx, guild: &str, user: &str) -> Vec<String> {
    if let Some(r) = ctx.roles.lock().ok().and_then(|m| m.get(user).cloned()) {
        return r;
    }
    let roles: Vec<String> = match ctx.rest.get(&format!("/guilds/{guild}/members/{user}")).await {
        Ok(v) => v["roles"].as_array().into_iter().flatten().filter_map(|r| r.as_str().map(String::from)).collect(),
        Err(_) => vec![],
    };
    if let Ok(mut m) = ctx.roles.lock() {
        m.insert(user.into(), roles.clone());
    }
    roles
}

/// Trae los mensajes posteriores al cursor del ticket (o todo el historial) y los guarda. Devuelve cuántos.
pub async fn sync_channel(st: &AppState, ctx: &Ctx, channel: &str, from_start: bool) -> R<usize> {
    let (cfg, ticket, cursor) = {
        let c = st.conn()?;
        let Some(t) = tickets::ticket_id(&c, channel) else { return Ok(0) };
        let cur: Option<i64> = c.query_row("SELECT last_message_id FROM discord_tickets WHERE id = ?", [t], |r| r.get(0))?;
        (Cfg::load(&c), t, cur)
    };
    let after = if from_start { 0 } else { cursor.unwrap_or(0) as u64 };
    let raw = ctx.rest.messages_after(channel, after, 30).await?;
    let mut msgs = Vec::new();
    for r in &raw {
        if let Some(mut m) = discord::parse_msg(r) {
            m.channel_id = channel.to_string();
            if !m.bot && m.roles.is_empty() && !cfg.team_ids.contains(&m.author_id) {
                m.roles = member_roles(ctx, &cfg.guild, &m.author_id).await;
            }
            msgs.push(m);
        }
    }
    let c = st.conn()?;
    let me = ctx.me();
    for m in &msgs {
        tickets::store(&c, &cfg, &me, ticket, m)?;
    }
    if !msgs.is_empty() {
        st.notify("discord", ticket);
    }
    Ok(msgs.len())
}

/// Tras reconectar o arrancar: recupera lo que llegó mientras no estábamos (solo canales con mensajes nuevos).
async fn catchup(st: &AppState, ctx: &Ctx) -> R<()> {
    let open: Vec<(String, Option<i64>)> = {
        let c = st.conn()?;
        let mut q = c.prepare("SELECT channel_id, last_message_id FROM discord_tickets WHERE status = 'open'")?;
        let v = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
        v
    };
    let chans = ctx.chans.lock().map(|m| m.clone()).unwrap_or_default();
    let mut n = 0;
    for (ch, cur) in open {
        let newer = chans.get(&ch).is_none_or(|c| c.last_message == 0 || c.last_message as i64 > cur.unwrap_or(0));
        if newer && cur.is_some() {
            n += sync_channel(st, ctx, &ch, false).await.unwrap_or_else(|e| {
                log(st, format!("canal {ch}: {e}"));
                0
            });
        }
    }
    if n > 0 {
        log(st, format!("recuperados {n} mensajes pendientes"));
    }
    Ok(())
}

/// Importa tickets anteriores: canales del ámbito, hilos activos y archivados (públicos y privados a los que
/// el bot tiene acceso) con todo su historial. Los lotes pasan por la cola normal (debounce y límite diario).
async fn import(st: &AppState, ctx: &Ctx) -> R<()> {
    let cfg = Cfg::load(&*st.conn()?);
    let g = &cfg.guild;
    set(st, |s| s.progress = Some("Leyendo canales…".into()));
    let mut found: Vec<Value> = ctx.rest.get(&format!("/guilds/{g}/channels")).await?.as_array().cloned().unwrap_or_default();
    found.extend(ctx.rest.get(&format!("/guilds/{g}/threads/active")).await?["threads"].as_array().cloned().unwrap_or_default());
    {
        let mut m = ctx.chans.lock().map_err(|_| AppError("caché".into()))?;
        for ch in found.iter().filter_map(Chan::from) {
            m.insert(ch.id.clone(), ch);
        }
    }
    let parents: Vec<String> = {
        let m = ctx.chans.lock().map_err(|_| AppError("caché".into()))?;
        m.values().filter(|c| [0, 5, 15].contains(&c.kind) && (tickets::in_scope(&cfg, &m, c) || cfg.channels.contains(&c.id))).map(|c| c.id.clone()).collect()
    };
    for p in &parents {
        for path in [format!("/channels/{p}/threads/archived/public?limit=100"), format!("/channels/{p}/users/@me/threads/archived/private?limit=100")] {
            if let Ok(v) = ctx.rest.get(&path).await {
                let mut m = ctx.chans.lock().map_err(|_| AppError("caché".into()))?;
                for ch in v["threads"].as_array().into_iter().flatten().filter_map(Chan::from) {
                    m.insert(ch.id.clone(), ch);
                }
            }
        }
    }
    let chans = ctx.chans.lock().map(|m| m.clone()).unwrap_or_default();
    let list: Vec<Chan> = chans.values().filter(|ch| tickets::is_ticket(&cfg, &chans, ch)).cloned().collect();
    {
        let c = st.conn()?;
        for ch in &list {
            tickets::upsert(&c, &cfg, ch)?;
        }
    }
    let (mut msgs, total) = (0, list.len());
    for (i, ch) in list.iter().enumerate() {
        set(st, |s| s.progress = Some(format!("Importando {}/{total}: #{}", i + 1, ch.name)));
        match sync_channel(st, ctx, &ch.id, true).await {
            Ok(n) => msgs += n,
            Err(e) => log(st, format!("#{}: {e}", ch.name)),
        }
    }
    set(st, |s| s.progress = None);
    log(st, format!("importación terminada: {total} tickets, {msgs} mensajes nuevos"));
    st.notify("discord", 0);
    Ok(())
}

// ---------- Comandos slash ----------

pub fn commands_body() -> Value {
    let cmd = |name: &str, desc: &str| json!({"name": name, "description": desc, "type": 1, "default_member_permissions": "0", "contexts": [0]});
    let mut comision = cmd("comision", "Estado de una comisión (por folio o la del ticket actual)");
    comision["options"] = json!([{"type": 3, "name": "folio", "description": "Folio, p. ej. MC-2026-0012", "required": false}]);
    json!([
        cmd("resumen", "Resume el ticket actual (solo equipo)"),
        cmd("pendientes", "Tareas pendientes por integrante"),
        cmd("hoy", "Tareas programadas para hoy"),
        cmd("semana", "Calendario de los próximos 7 días"),
        comision,
        cmd("pagos", "Pagos pendientes de cobrar o verificar"),
        cmd("disponibilidad", "Disponibilidad y carga del equipo"),
        cmd("sincronizar", "Sincroniza y procesa ahora este ticket (o todos)"),
    ])
}

async fn register_commands(st: &AppState, ctx: &Ctx) -> R<()> {
    let app = ctx.app_id.lock().map(|a| a.clone()).unwrap_or_default();
    let guild = Cfg::load(&*st.conn()?).guild;
    if app.is_empty() || guild.is_empty() {
        return Ok(());
    }
    ctx.rest.req(reqwest::Method::PUT, &format!("/applications/{app}/guilds/{guild}/commands"), Some(&commands_body())).await?;
    log(st, "comandos slash registrados");
    Ok(())
}

pub fn authorized(cfg: &Cfg, user: &str, roles: &[String]) -> bool {
    cfg.team_ids.iter().any(|u| u == user) || roles.iter().any(|r| cfg.team_roles.contains(r))
}

async fn interaction(st: &Arc<AppState>, ctx: &Ctx, d: &Value) -> R<()> {
    if d["type"] != 2 {
        return Ok(());
    }
    let name = d["data"]["name"].as_str().unwrap_or("");
    let user = d["member"]["user"]["id"].as_str().unwrap_or("");
    let roles: Vec<String> = d["member"]["roles"].as_array().into_iter().flatten().filter_map(|r| r.as_str().map(String::from)).collect();
    let channel = d["channel_id"].as_str().or(d["channel"]["id"].as_str()).unwrap_or("").to_string();
    let folio = d["data"]["options"].as_array().and_then(|o| o.iter().find(|x| x["name"] == "folio")).and_then(|x| x["value"].as_str()).map(String::from);
    let (text, ok) = {
        let c = st.conn()?;
        let cfg = Cfg::load(&c);
        if !authorized(&cfg, user, &roles) {
            ("Este comando es solo para el equipo. (Configura los roles del equipo o tu ID de Discord en MisterCommissions.)".to_string(), false)
        } else {
            (answer(&c, &cfg, name, &channel, folio.as_deref()).unwrap_or_else(|e| format!("No se pudo responder: {e}")), true)
        }
    };
    if ok && name == "sincronizar" {
        let t = tickets::ticket_id(&*st.conn()?, &channel);
        let _ = sync_now(st, t);
    }
    let id = d["id"].as_str().unwrap_or("");
    let tok = d["token"].as_str().unwrap_or("");
    // Respuesta efímera (flags 64): solo la ve quien escribió el comando; los clientes nunca ven datos financieros.
    let title = match name {
        "resumen" => "📝 Resumen del ticket",
        "pendientes" => "🗂️ Tareas pendientes",
        "hoy" => "📅 Hoy",
        "semana" => "🗓️ Próximos 7 días",
        "comision" => "🎬 Comisión",
        "pagos" => "💰 Pagos pendientes",
        "disponibilidad" => "👥 Disponibilidad del equipo",
        "sincronizar" => "🔄 Sincronización",
        _ => "MisterCommissions",
    };
    let e = discord::embed(title, &text, &[], if ok { discord::COLOR } else { 0xef4444 });
    ctx.rest.post(&format!("/interactions/{id}/{tok}/callback"), &json!({"type": 4, "data": {"embeds": [e], "flags": 64, "allowed_mentions": {"parse": []}}})).await?;
    Ok(())
}

fn bullets(items: &[String], empty: &str) -> String {
    if items.is_empty() {
        format!("_{empty}_")
    } else {
        items.iter().map(|i| format!("• {i}")).collect::<Vec<_>>().join("\n")
    }
}
fn strs(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect()
}

/// Respuesta de cada comando slash, calculada en Rust con datos reales (sin IA ni tokens).
pub fn answer(c: &Connection, cfg: &Cfg, name: &str, channel: &str, folio: Option<&str>) -> R<String> {
    let today = schema::today();
    Ok(match name {
        "resumen" => {
            let Some(t) = tickets::view(c, cfg.unanswered_hours)?.into_iter().find(|t| t["channel_id"] == channel) else {
                return Ok("Este canal no es un ticket registrado. Revisa las categorías de tickets en Configuración › Discord.".into());
            };
            let mut s = format!("**#{}** · {}", t["name"].as_str().unwrap_or(""), if t["status"] == "open" { "abierto" } else { "cerrado" });
            if let Some(cl) = t["client"].as_str() {
                s += &format!(" · cliente: {cl}");
            }
            if let Some(code) = t["commission_code"].as_str() {
                s += &format!(" · {code} «{}»", t["commission_title"].as_str().unwrap_or(""));
            }
            s += &format!("\n{}", t["summary"].as_str().unwrap_or("_Aún sin resumen: el agente procesará el ticket en el próximo lote._"));
            let miss = strs(&t["missing"]);
            if !miss.is_empty() {
                s += &format!("\n**Falta:** {}", miss.join(", "));
            }
            let probs = strs(&t["problems"]);
            if !probs.is_empty() {
                s += &format!("\n**Problemas:** {}", probs.join(", "));
            }
            if t["pending"].as_i64().unwrap_or(0) > 0 {
                s += &format!("\n_{} mensaje(s) nuevos en cola (usa /sincronizar para procesarlos ya)._", t["pending"]);
            }
            s
        }
        "pendientes" => {
            let mut q = c.prepare(
                "SELECT COALESCE(m.name, 'Sin asignar'), cm.code, t.title, t.scheduled_date FROM tasks t JOIN commissions cm ON cm.id = t.commission_id
                 LEFT JOIN members m ON m.id = t.member_id
                 WHERE t.done = 0 AND cm.deleted_at IS NULL AND cm.archived = 0 AND cm.status NOT IN ('finished','delivered','cancelled')
                 ORDER BY m.id IS NULL, m.id, t.scheduled_date IS NULL, t.scheduled_date, cm.due_date LIMIT 60",
            )?;
            let rows: Vec<(String, String, String, Option<String>)> = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<Result<_, _>>()?;
            group(rows.into_iter().map(|(m, code, t, d)| (m, format!("{code} · {t}{}", d.map(|d| format!(" ({d})")).unwrap_or_default()))), "No hay tareas pendientes.")
        }
        "hoy" => {
            let b = brief::daily(c, today)?;
            let mut s = format!("**Hoy · {today}**");
            for m in b["members"].as_array().into_iter().flatten() {
                let tasks: Vec<String> = m["tasks_today"].as_array().into_iter().flatten().map(|t| format!("{} · {} ({} h)", t["commission"].as_str().unwrap_or(""), t["title"].as_str().unwrap_or(""), t["hours"])).collect();
                s += &format!("\n**{}** ({} h disponibles)\n{}", m["name"].as_str().unwrap_or(""), m["available_hours_today"], bullets(&tasks, "sin tareas"));
            }
            let due: Vec<String> = b["upcoming"].as_array().into_iter().flatten().filter(|u| u["due"].as_str() == Some(today.to_string().as_str())).map(|u| u["title"].as_str().unwrap_or("").to_string()).collect();
            if !due.is_empty() {
                s += &format!("\n**Entregas de hoy**\n{}", bullets(&due, ""));
            }
            s
        }
        "semana" => {
            let end = today + chrono::Duration::days(6);
            let mut q = c.prepare(
                "SELECT t.scheduled_date, COALESCE(m.name, '?'), cm.code, t.title FROM tasks t JOIN commissions cm ON cm.id = t.commission_id LEFT JOIN members m ON m.id = t.member_id
                 WHERE t.done = 0 AND cm.deleted_at IS NULL AND t.scheduled_date BETWEEN ? AND ? ORDER BY t.scheduled_date, m.id LIMIT 80",
            )?;
            let rows: Vec<(String, String, String, String)> = q.query_map(params![today.to_string(), end.to_string()], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<Result<_, _>>()?;
            let mut q = c.prepare(
                "SELECT due_date, code, title FROM commissions WHERE deleted_at IS NULL AND archived = 0 AND status NOT IN ('finished','delivered','cancelled') AND due_date BETWEEN ? AND ? ORDER BY due_date",
            )?;
            let dues: Vec<(String, String, String)> = q.query_map(params![today.to_string(), end.to_string()], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?;
            let mut items: Vec<(String, String)> = rows.into_iter().map(|(d, m, code, t)| (d, format!("{m}: {code} · {t}"))).collect();
            items.extend(dues.into_iter().map(|(d, code, t)| (d, format!("📦 Entrega {code} «{t}»"))));
            items.sort();
            format!("**Semana {today} → {end}**\n{}", group(items.into_iter(), "Nada planificado esta semana."))
        }
        "comision" => {
            let id: Option<i64> = match folio.map(str::trim).filter(|f| !f.is_empty()) {
                Some(f) => c.query_row("SELECT id FROM commissions WHERE deleted_at IS NULL AND upper(code) = upper(?)", [f], |r| r.get(0)).optional()?,
                None => c.query_row("SELECT commission_id FROM discord_tickets WHERE channel_id = ?", [channel], |r| r.get(0)).optional()?.flatten(),
            };
            let Some(id) = id else { return Ok("No encontré la comisión. Escribe su folio (MC-AAAA-NNNN) o usa el comando dentro de su ticket.".into()) };
            let d = tools::commission_detail(c, id)?;
            let cm = &d;
            let fin = crate::finance::commission_summary(c, id)?;
            let open: Vec<String> = d["tasks"].as_array().into_iter().flatten().filter(|t| t["done"] != true && t["done"] != 1).take(6).map(|t| t["title"].as_str().unwrap_or("").to_string()).collect();
            format!(
                "**{} · {}**\nCliente: {} · Estado: {} · Progreso: {}%\nEntrega: {} · Materiales: {}\nSaldo: {} {} ({})\nFalta: {}\nPróximas tareas:\n{}",
                cm["code"].as_str().unwrap_or(""), cm["title"].as_str().unwrap_or(""), cm["client"].as_str().unwrap_or("-"),
                cm["status"].as_str().unwrap_or(""), cm["progress"], cm["due_date"].as_str().unwrap_or("sin fecha"), cm["materials"].as_str().unwrap_or("-"),
                crate::money::s2(fin.balance), fin.currency.as_str(), fin.status_label, { let p = strs(&cm["pending_info"]); if p.is_empty() { "nada".into() } else { p.join(", ") } },
                bullets(&open, "sin tareas abiertas")
            )
        }
        "pagos" => {
            let p = tools::pending_payments(c)?;
            let ccy = p["display_currency"].as_str().unwrap_or("");
            let items: Vec<String> = p["items"].as_array().into_iter().flatten().take(20).map(|i| {
                let claim = i["unverified_claims"].as_str().filter(|x| *x != "0.00").map(|x| format!(" · declarado sin verificar: {x}")).unwrap_or_default();
                format!("{} «{}» ({}): saldo {} {}{claim}", i["code"].as_str().unwrap_or(""), i["title"].as_str().unwrap_or(""), i["client"].as_str().unwrap_or("-"), i["balance"].as_str().unwrap_or(""), i["currency"].as_str().unwrap_or(""))
            }).collect();
            format!("**Por cobrar:** {} {ccy} (declarado sin verificar: {} {ccy})\n{}", p["total_to_collect"].as_str().unwrap_or("0"), p["of_which_client_says_paid_unverified"].as_str().unwrap_or("0"), bullets(&items, "No hay pagos pendientes."))
        }
        "disponibilidad" => {
            let t = tools::execute(c, "get_team_availability", &json!({}))?.result;
            let mut s = String::from("**Equipo**");
            for m in t["members"].as_array().into_iter().flatten() {
                let week: f64 = m["weekday_hours_mon_sun"].as_array().into_iter().flatten().filter_map(|h| h.as_f64()).sum();
                s += &format!("\n**{}** · {} h/sem · hoy {} h libres · asignado {} h\n  {}", m["name"].as_str().unwrap_or(""), week, m["today_capacity"], m["assigned_open_hours"], strs(&m["skills"]).join(", "));
            }
            for a in t["temporary_availability"].as_array().into_iter().flatten() {
                s += &format!("\n⏳ {} → {}: {} h/día {}", a["from"].as_str().unwrap_or(""), a["to"].as_str().unwrap_or(""), a["hours_per_day"].as_str().unwrap_or(""), a["note"].as_str().unwrap_or(""));
            }
            s
        }
        "sincronizar" => "🔄 Sincronización solicitada: se leen los mensajes pendientes y el lote se procesa en menos de un minuto.".into(),
        _ => "Comando desconocido.".into(),
    })
}

fn group(items: impl Iterator<Item = (String, String)>, empty: &str) -> String {
    let mut out = String::new();
    let mut cur = String::new();
    for (k, v) in items {
        if k != cur {
            out += &format!("\n**{k}**");
            cur = k;
        }
        out += &format!("\n• {v}");
    }
    if out.is_empty() {
        format!("_{empty}_")
    } else {
        out.trim_start().to_string()
    }
}

// ---------- Cola de lotes y canal administrativo ----------

async fn processor(st: Arc<AppState>, ctx: Arc<Ctx>) {
    tokio::time::sleep(Duration::from_secs(10)).await;
    loop {
        if let Err(e) = tick(&st, &ctx).await {
            log(&st, format!("cola: {e}"));
        }
        tokio::time::sleep(Duration::from_secs(30)).await;
    }
}

pub async fn tick(st: &Arc<AppState>, ctx: &Ctx) -> R<()> {
    let (cfg, notices) = {
        let c = st.conn()?;
        let cfg = Cfg::load(&c);
        let mut notices = Vec::new();
        if cfg.notice && !cfg.notice_text.trim().is_empty() {
            // Aviso de privacidad antes de que la IA lea el ticket por primera vez (un solo mensaje por ticket).
            let mut q = c.prepare(
                "SELECT id, channel_id FROM discord_tickets WHERE status = 'open' AND notice_sent = 0 AND pending > 0 AND COALESCE(due_at, '') <= ?
                 AND COALESCE(channel_status, '') NOT IN ('finished', 'delivered') LIMIT 10",
            )?;
            notices = q.query_map([schema::now()], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?.collect::<Result<_, _>>()?;
        }
        (cfg, notices)
    };
    for (t, ch) in notices {
        match ctx.rest.send(&ch, &cfg.notice_text).await {
            Ok(_) => {
                st.conn()?.execute("UPDATE discord_tickets SET notice_sent = 1 WHERE id = ?", [t])?;
            }
            Err(e) => log(st, format!("aviso de IA en {ch}: {e}")),
        }
    }
    crate::pipeline::spawn(st.clone());
    if !cfg.admin_channel.is_empty() {
        admin_posts(st, ctx, &cfg).await?;
    }
    Ok(())
}

/// Avisos del canal administrativo: cada uno tiene una clave y se publica una sola vez. Lo nuevo de cada vuelta
/// se agrupa en un único mensaje para no inundar el canal.
/// Categorías del mensaje agrupado del canal administrativo, en orden de aparición.
pub const ALERT_GROUPS: &[&str] = &[
    "🆕 Comisiones nuevas", "🔄 Cambios de estado", "⏰ Tickets sin respuesta", "⚠️ Riesgos de entrega", "🔔 Recordatorios",
    "❌ Errores de procesamiento", "💳 Pagos por verificar", "✦ Cuota de Gemini",
];

pub fn admin_items(c: &Connection, cfg: &Cfg) -> R<Vec<(String, String)>> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut q = c.prepare(
        "SELECT t.id, t.name, t.guild_id, t.channel_id, t.channel_status, t.status_changed_at, COALESCE(cm.code, '') FROM discord_tickets t
         LEFT JOIN commissions cm ON cm.id = t.commission_id WHERE t.status_changed_at IS NOT NULL AND t.channel_status IS NOT NULL",
    )?;
    for r in q.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?, r.get::<_, String>(5)?, r.get::<_, String>(6)?)))? {
        let (id, name, g, ch, cs, at, code) = r?;
        let label = crate::schema::STATUS.iter().find(|s| s.0 == cs).map(|s| s.1).unwrap_or(&cs);
        out.push((format!("st:{id}:{at}"), format!("1|[#{name}]({}) → **{label}**{}", discord::link(&g, &ch), if code.is_empty() { String::new() } else { format!(" ({code})") })));
    }
    let mut q = c.prepare(
        "SELECT cm.id, cm.code, cm.title, COALESCE(cl.name, '-'), t.guild_id, t.channel_id FROM discord_tickets t JOIN commissions cm ON cm.id = t.commission_id
         LEFT JOIN clients cl ON cl.id = cm.client_id WHERE cm.deleted_at IS NULL",
    )?;
    for r in q.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?, r.get::<_, String>(5)?)))? {
        let (id, code, title, client, g, ch) = r?;
        out.push((format!("newc:{id}"), format!("0|**{code}** «{title}» · {client} · [ticket]({})", discord::link(&g, &ch))));
    }
    for t in tickets::view(c, cfg.unanswered_hours)?.iter().filter(|t| t["unanswered_long"] == true) {
        out.push((
            format!("unans:{}:{}", t["channel_id"].as_str().unwrap_or(""), t["last_client_at"].as_str().unwrap_or("")),
            format!("2|[#{}]({}) · {} · más de {} h", t["name"].as_str().unwrap_or(""), t["url"].as_str().unwrap_or(""), t["client"].as_str().or(t["opener"].as_str()).unwrap_or("?"), cfg.unanswered_hours),
        ));
    }
    let today = schema::today();
    let daily = brief::daily(c, today)?;
    for p in daily["problems"].as_array().into_iter().flatten().filter(|p| p["severity"] == "high") {
        out.push((format!("prob:{}:{}", p["kind"].as_str().unwrap_or(""), p["commission_id"]), format!("3|{}", p["message"].as_str().unwrap_or(""))));
    }
    let mut q = c.prepare("SELECT id, title FROM reminders WHERE deleted_at IS NULL AND done = 0 AND due_at <= ?")?;
    for r in q.query_map([schema::now()], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))? {
        let (id, title) = r?;
        out.push((format!("rem:{id}"), format!("4|{title}")));
    }
    let mut q = c.prepare("SELECT id, name, guild_id, channel_id, proc_state, COALESCE(proc_updated_at, ''), COALESCE(proc_error, '') FROM discord_tickets WHERE proc_state IN ('intervention', 'partial') AND status != 'deleted'")?;
    for r in q.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?, r.get::<_, String>(5)?, r.get::<_, String>(6)?)))? {
        let (id, name, g, ch, state, at, e) = r?;
        out.push((format!("err:{id}:{at}"), format!("5|[#{name}]({}) · {}{}", discord::link(&g, &ch), crate::pipeline::label(&state), if e.is_empty() { String::new() } else { format!(": {}", discord::clip(&e, 120)) })));
    }
    let mut q = c.prepare(
        "SELECT p.id, cm.code, p.gross, p.currency FROM payments p JOIN commissions cm ON cm.id = p.commission_id WHERE p.confirmed = 0 AND p.deleted_at IS NULL AND cm.deleted_at IS NULL",
    )?;
    for r in q.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?)))? {
        let (id, code, amount, ccy) = r?;
        out.push((format!("pay:{id}"), format!("6|{code} · {amount} {ccy} declarado, sin verificar")));
    }
    let rpd = settings::get(c, "ai_rpd").and_then(|v| v.as_f64()).unwrap_or(50.0) as i64;
    let used = crate::commands::gemini_requests_today(c)?;
    if used >= rpd {
        out.push((format!("quota:{}", schema::today()), format!("7|Se usó la cuota diaria interna ({used}/{rpd}). Los tickets siguen guardándose y se procesan al restablecerse.")));
    }
    out.retain(|(k, _)| c.query_row("SELECT 1 FROM discord_posts WHERE key = ?", [k], |_| Ok(())).optional().ok().flatten().is_none());
    Ok(out)
}

/// Un único embed con todas las novedades agrupadas por categoría (evita el spam en el canal administrativo).
/// Devuelve también las claves que sí cupieron.
pub fn alerts_embed(items: &[(String, String)]) -> (Value, Vec<String>) {
    let mut fields = Vec::new();
    let mut keys = Vec::new();
    for (gi, g) in ALERT_GROUPS.iter().enumerate() {
        let mine: Vec<&(String, String)> = items.iter().filter(|(_, t)| t.starts_with(&format!("{gi}|"))).collect();
        if mine.is_empty() {
            continue;
        }
        let mut v = String::new();
        let mut shown = 0;
        for (k, t) in &mine {
            let line = format!("• {}\n", &t[2..]);
            if v.len() + line.len() > 960 {
                break;
            }
            v += &line;
            keys.push(k.clone());
            shown += 1;
        }
        if shown < mine.len() {
            v += &format!("…y {} más (en la app)", mine.len() - shown);
        }
        fields.push((format!("{g} ({})", mine.len()), v));
    }
    (discord::embed("Novedades de comisiones", "", &fields, 0xff7a1a), keys)
}

pub fn daily_embed(c: &Connection) -> R<Value> {
    let today = schema::today();
    let b = brief::daily(c, today)?;
    let mut fields: Vec<(String, String)> = Vec::new();
    for m in b["members"].as_array().into_iter().flatten() {
        let tasks: Vec<String> = m["tasks_today"].as_array().into_iter().flatten().map(|t| format!("{} · {} ({} h)", t["commission"].as_str().unwrap_or(""), t["title"].as_str().unwrap_or(""), t["hours"])).collect();
        fields.push((format!("👤 {} · {} h disponibles", m["name"].as_str().unwrap_or(""), m["available_hours_today"]), bullets(&tasks, "Sin tareas hoy")));
    }
    let up: Vec<String> = b["upcoming"].as_array().into_iter().flatten().map(|u| format!("{} — {}{}", u["title"].as_str().unwrap_or(""), u["due"].as_str().unwrap_or(""), if u["late"] == true { " ⚠️" } else { "" })).collect();
    fields.push(("📦 Próximas entregas".into(), bullets(&up, "Ninguna en los próximos días")));
    let ask: Vec<String> = b["ask_clients"].as_array().into_iter().flatten().filter_map(|a| a["message"].as_str().map(String::from)).collect();
    if !ask.is_empty() {
        fields.push(("❓ Pedir a clientes".into(), bullets(&ask, "")));
    }
    let unanswered = tickets::view(c, 0.0)?.iter().filter(|t| t["unanswered"] == true).count();
    if unanswered > 0 {
        fields.push(("⏰ Clientes esperando respuesta".into(), format!("{unanswered} ticket(s)")));
    }
    let rpd = settings::get(c, "ai_rpd").and_then(|v| v.as_f64()).unwrap_or(50.0) as i64;
    fields.push(("✦ Gemini".into(), format!("{} de {rpd} solicitudes usadas hoy · {} tickets en cola", crate::commands::gemini_requests_today(c)?, crate::pipeline::queued(c)?)));
    let f = &b["finance"];
    fields.push(("💰 Por cobrar".into(), format!("{} {} (sin verificar: {})", f["to_collect"].as_str().unwrap_or("0"), f["currency"].as_str().unwrap_or(""), f["unverified"].as_str().unwrap_or("0"))));
    Ok(discord::embed(&format!("📋 Resumen diario · {today}"), b["next_action"].as_str().map(|n| format!("➡️ **Siguiente acción:** {n}")).as_deref().unwrap_or(""), &fields, discord::COLOR))
}

pub fn daily_text(c: &Connection) -> R<String> {
    let today = schema::today();
    let b = brief::daily(c, today)?;
    let mut s = format!("**Resumen diario · {today}**");
    if let Some(n) = b["next_action"].as_str() {
        s += &format!("\n➡️ {n}");
    }
    for m in b["members"].as_array().into_iter().flatten() {
        let tasks: Vec<String> = m["tasks_today"].as_array().into_iter().flatten().map(|t| format!("{} · {} ({} h)", t["commission"].as_str().unwrap_or(""), t["title"].as_str().unwrap_or(""), t["hours"])).collect();
        s += &format!("\n**{}** ({} h)\n{}", m["name"].as_str().unwrap_or(""), m["available_hours_today"], bullets(&tasks, "sin tareas hoy"));
    }
    let up: Vec<String> = b["upcoming"].as_array().into_iter().flatten().map(|u| format!("{} — {}{}", u["title"].as_str().unwrap_or(""), u["due"].as_str().unwrap_or(""), if u["late"] == true { " ⚠️ en riesgo" } else { "" })).collect();
    if !up.is_empty() {
        s += &format!("\n**Próximas entregas**\n{}", bullets(&up, ""));
    }
    let ask: Vec<String> = b["ask_clients"].as_array().into_iter().flatten().filter_map(|a| a["message"].as_str().map(String::from)).collect();
    if !ask.is_empty() {
        s += &format!("\n**Pedir a clientes**\n{}", bullets(&ask, ""));
    }
    let f = &b["finance"];
    s += &format!("\n**Por cobrar:** {} {} (sin verificar: {})", f["to_collect"].as_str().unwrap_or("0"), f["currency"].as_str().unwrap_or(""), f["unverified"].as_str().unwrap_or("0"));
    Ok(s)
}

async fn admin_posts(st: &AppState, ctx: &Ctx, cfg: &Cfg) -> R<()> {
    let (items, daily) = {
        let c = st.conn()?;
        let items = admin_items(&c, cfg)?;
        let key = format!("daily:{}", schema::today());
        let hour: u32 = chrono::Timelike::hour(&chrono::Local::now());
        let has: bool = c.query_row("SELECT 1 FROM discord_posts WHERE key = ?", [&key], |_| Ok(())).optional()?.is_some();
        let daily = (hour >= cfg.daily_hour && !has).then(|| daily_embed(&c).map(|t| (key, t))).transpose()?;
        (items, daily)
    };
    let mark = |keys: &[String]| -> R<()> {
        let c = st.conn()?;
        for k in keys {
            c.execute("INSERT OR IGNORE INTO discord_posts (key, at) VALUES (?, ?)", params![k, schema::now()])?;
        }
        Ok(())
    };
    if let Some((k, e)) = daily {
        ctx.rest.send_embeds(&cfg.admin_channel, &[e]).await?;
        mark(&[k])?;
    }
    if !items.is_empty() {
        let (e, keys) = alerts_embed(&items);
        ctx.rest.send_embeds(&cfg.admin_channel, &[e]).await?;
        mark(&keys)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slash_answers_and_admin_items_dedupe() {
        let c = crate::db::open_memory().unwrap();
        let cfg = Cfg { team_roles: vec!["9".into()], team_ids: vec!["42".into()], unanswered_hours: 1.0, ..Default::default() };
        assert!(authorized(&cfg, "42", &[]) && authorized(&cfg, "1", &["9".into()]) && !authorized(&cfg, "1", &["8".into()]));
        let o = tools::execute(&c, "create_commission", &json!({"title": "Lyric Nova", "price": "80", "currency": "USD", "due_date": "2026-12-20"})).unwrap();
        let cid = o.result["commission_id"].as_i64().unwrap();
        let code: String = c.query_row("SELECT code FROM commissions WHERE id = ?", [cid], |r| r.get(0)).unwrap();
        tools::execute(&c, "create_task", &json!({"commission_id": cid, "title": "Animación de letras"})).unwrap();
        for n in ["pendientes", "hoy", "semana", "pagos", "disponibilidad", "sincronizar"] {
            assert!(!answer(&c, &cfg, n, "1", None).unwrap().is_empty(), "{n}");
        }
        let a = answer(&c, &cfg, "comision", "1", Some(&code.to_lowercase())).unwrap();
        assert!(a.contains("Lyric Nova") && a.contains("Saldo"), "{a}");
        assert!(answer(&c, &cfg, "resumen", "1", None).unwrap().contains("no es un ticket"));
        assert!(answer(&c, &cfg, "pendientes", "1", None).unwrap().contains(&code));
        // Canal administrativo: comisión vinculada a un ticket sin respuesta → avisos una sola vez.
        c.execute(
            "INSERT INTO discord_tickets (channel_id, guild_id, name, commission_id, last_client_at, created_at, updated_at) VALUES ('5', '1', 'ticket-1', ?, '2026-01-01T00:00:00', '2026-01-01', '2026-01-01')",
            [cid],
        )
        .unwrap();
        let items = admin_items(&c, &cfg).unwrap();
        assert!(items.iter().any(|(k, _)| k == &format!("newc:{cid}")));
        assert!(items.iter().any(|(k, _)| k.starts_with("unans:5:")));
        for (k, _) in &items {
            c.execute("INSERT INTO discord_posts (key, at) VALUES (?, 'x')", [k]).unwrap();
        }
        assert!(admin_items(&c, &cfg).unwrap().is_empty(), "sin repetir avisos");
        assert!(daily_text(&c).unwrap().contains("Resumen diario"));
        let d = daily_embed(&c).unwrap();
        assert!(d["title"].as_str().unwrap().contains("Resumen diario") && d["fields"].as_array().unwrap().len() >= 3);
        // Alertas agrupadas: un solo embed con una sección por categoría y «…y N más» si no cabe.
        let mut many: Vec<(String, String)> = (0..80).map(|i| (format!("rem:{i}"), format!("4|Recordatorio número {i} con algo de texto"))).collect();
        many.push(("newc:1".into(), "0|**MC-1** «Nova» · Luna".into()));
        let (e, keys) = alerts_embed(&many);
        let f = e["fields"].as_array().unwrap();
        assert_eq!(f.len(), 2);
        assert!(f[0]["name"].as_str().unwrap().starts_with("🆕") && f[1]["value"].as_str().unwrap().contains("más"));
        assert!(keys.len() < 81 && keys.contains(&"newc:1".to_string()), "solo se marcan como publicados los que cupieron");
        assert!(e.to_string().len() < 6500);
        assert_eq!(commands_body().as_array().unwrap().len(), 8);
    }

    #[tokio::test]
    async fn gateway_events_create_tickets_and_store_messages() {
        let st = Arc::new(AppState::new(Some(crate::db::open_memory().unwrap()), std::env::temp_dir(), None));
        {
            let c = st.conn().unwrap();
            for (k, v) in [("discord_guild", json!("111111111111111111")), ("discord_categories", json!(["222222222222222222"])), ("discord_since", json!("2026-01-01T00:00:00"))] {
                settings::set_internal(&c, k, &v).unwrap();
            }
        }
        let ctx = Arc::new(Ctx::new(Rest::new("http://127.0.0.1:9", "x").unwrap()));
        let ev = |t: &str, d: Value| json!({"op": 0, "t": t, "s": 1, "d": d}).to_string();
        on_payload(&st, &ctx, &ev("READY", json!({"user": {"id": "999", "username": "mc"}, "application": {"id": "888"}}))).await.unwrap();
        on_payload(&st, &ctx, &ev("GUILD_CREATE", json!({"id": "111111111111111111", "name": "MisterCrew", "channels": [
            {"id": "222222222222222222", "type": 4, "name": "Tickets"},
            {"id": "333333333333333333", "type": 0, "name": "ticket-0001", "parent_id": "222222222222222222", "last_message_id": "10"},
            {"id": "444444444444444444", "type": 0, "name": "general"}
        ], "threads": []}))).await.unwrap();
        on_payload(&st, &ctx, &ev("CHANNEL_CREATE", json!({"id": "555555555555555555", "guild_id": "111111111111111111", "type": 0, "name": "ticket-0002", "parent_id": "222222222222222222"}))).await.unwrap();
        on_payload(&st, &ctx, &ev("MESSAGE_CREATE", json!({"id": "20", "guild_id": "111111111111111111", "channel_id": "555555555555555555", "type": 0, "content": "Quiero una cinemática de Minecraft", "timestamp": "2026-11-28T10:00:00.000+00:00", "author": {"id": "7", "username": "kai"}, "member": {"roles": []}}))).await.unwrap();
        on_payload(&st, &ctx, &ev("MESSAGE_CREATE", json!({"id": "21", "guild_id": "111111111111111111", "channel_id": "444444444444444444", "type": 0, "content": "hola", "timestamp": "2026-11-28T10:00:00.000+00:00", "author": {"id": "7", "username": "kai"}}))).await.unwrap();
        on_payload(&st, &ctx, &ev("MESSAGE_UPDATE", json!({"id": "20", "guild_id": "111111111111111111", "channel_id": "555555555555555555", "content": "Quiero una cinemática de Minecraft de 1 minuto"}))).await.unwrap();
        on_payload(&st, &ctx, &ev("CHANNEL_UPDATE", json!({"id": "333333333333333333", "guild_id": "111111111111111111", "type": 0, "name": "closed-0001", "parent_id": "222222222222222222"}))).await.unwrap();
        let c = st.conn().unwrap();
        let rows: Vec<(String, String, Option<i64>, i64)> = c
            .prepare("SELECT name, status, last_message_id, pending FROM discord_tickets ORDER BY id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        assert_eq!(rows.len(), 2, "solo canales de la categoría de tickets");
        assert_eq!((rows[0].0.as_str(), rows[0].1.as_str(), rows[0].3), ("closed-0001", "closed", 0), "ticket detectado; su historial se lee por REST");
        assert_eq!((rows[1].2, rows[1].3), (Some(20), 2), "mensaje y edición pendientes");
        let content: String = c.query_row("SELECT content FROM discord_messages WHERE id = 20", [], |r| r.get(0)).unwrap();
        assert!(content.ends_with("1 minuto"));
        assert_eq!(c.query_row("SELECT COUNT(*) FROM discord_messages", [], |r| r.get::<_, i64>(0)).unwrap(), 1, "los canales ajenos no se guardan");
    }
}
