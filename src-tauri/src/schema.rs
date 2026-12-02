//! Capa de entidades: cada tabla declara sus columnas y tipos una sola vez. Rust valida y normaliza todo lo que
//! llega del frontend (fechas, monedas, cantidades, enums, referencias) antes de tocar SQLite, y la interfaz
//! construye sus formularios a partir de esta misma definición.
use crate::error::*;
use crate::money;
use chrono::{Local, NaiveDate, NaiveDateTime};
use rusqlite::types::{Value as Sql, ValueRef};
use rusqlite::{params_from_iter, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

pub type Opts = &'static [(&'static str, &'static str)];

#[derive(Serialize, Clone, Copy, Debug)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Kind {
    Text,
    LongText,
    Int,
    Num,
    Money,
    Pct,
    Date,
    DateTime,
    Bool,
    Color,
    Enum { options: Opts },
    Ref { entity: &'static str },
    List,
    Json,
}

#[derive(Serialize, Debug)]
pub struct Col {
    pub name: &'static str,
    pub label: &'static str,
    #[serde(flatten)]
    pub kind: Kind,
    pub required: bool,
    pub form: bool,
}

const fn f(name: &'static str, label: &'static str, kind: Kind) -> Col {
    Col { name, label, kind, required: false, form: true }
}
const fn r(name: &'static str, label: &'static str, kind: Kind) -> Col {
    Col { name, label, kind, required: true, form: true }
}
const fn h(name: &'static str, label: &'static str, kind: Kind) -> Col {
    Col { name, label, kind, required: false, form: false }
}

#[derive(Serialize, Debug)]
pub struct Entity {
    pub name: &'static str,
    #[serde(skip)]
    pub table: &'static str,
    pub label: &'static str,
    pub cols: &'static [Col],
    pub soft: bool,
    pub stamps: bool,
    pub readonly: bool,
    #[serde(skip)]
    pub log: bool,
    #[serde(skip)]
    pub search: &'static [&'static str],
    #[serde(skip)]
    pub order: &'static str,
}

pub const CCY: Kind = Kind::Enum { options: &[("USD", "USD"), ("MXN", "MXN")] };
pub const STATUS: Opts = &[
    ("received", "Solicitud recibida"),
    ("pending_confirmation", "Pendiente de confirmación"),
    ("awaiting_payment", "En espera de pago"),
    ("queued", "En cola"),
    ("in_progress", "En proceso"),
    ("in_review", "En revisión"),
    ("changes_requested", "Cambios solicitados"),
    ("paused", "Pausado"),
    ("finished", "Finalizada"),
    ("delivered", "Entregada"),
    ("cancelled", "Cancelada"),
];
pub const PRIORITY: Opts = &[("low", "Baja"), ("normal", "Normal"), ("high", "Alta"), ("urgent", "Urgente")];
pub const METHODS: Opts = &[
    ("paypal", "PayPal"),
    ("vgen", "VGen"),
    ("stripe", "Stripe"),
    ("bank_transfer", "Transferencia bancaria"),
    ("mercado_pago", "Mercado Pago"),
    ("other", "Otros"),
];
pub const PAY_KIND: Opts = &[("deposit", "Anticipo"), ("payment", "Pago parcial"), ("final", "Liquidación")];
pub const QUOTE_STATUS: Opts = &[
    ("draft", "Borrador"),
    ("sent", "Enviada"),
    ("accepted", "Aceptada"),
    ("rejected", "Rechazada"),
    ("converted", "Convertida en comisión"),
];
pub const LANGS: Opts = &[("es", "Español"), ("en", "English")];
pub const EVENT_KIND: Opts = &[
    ("block", "Bloqueo"),
    ("rest", "Descanso"),
    ("university", "Universidad"),
    ("personal", "Compromiso personal"),
    ("revision", "Revisión"),
    ("delivery", "Entrega"),
    ("other", "Otro"),
];
pub const RATE_KIND: Opts = &[("reference", "Referencia"), ("manual", "Manual"), ("paypal", "PayPal")];
pub const ICONS: Opts = &[
    ("film", "Película"),
    ("music", "Música"),
    ("user", "Personaje"),
    ("layers", "Capas"),
    ("cube", "3D"),
    ("bone", "Rig"),
    ("pen", "Diseño"),
    ("scissors", "Edición"),
    ("sparkles", "Efectos"),
    ("grid", "Bloques"),
    ("menu", "Menú"),
    ("star", "Estrella"),
    ("dot", "Punto"),
];
pub const COMPLEXITY: Opts = &[("low", "Baja"), ("medium", "Media"), ("high", "Alta")];
pub const MATERIALS: Opts = &[("unknown", "Sin revisar"), ("missing", "Faltan materiales"), ("partial", "Parciales"), ("ready", "Completos")];
pub const INBOX_STATUS: Opts = &[
    ("pending", "Pendiente"),
    ("processing", "Procesando"),
    ("processed", "Procesado"),
    ("needs_input", "Requiere tu revisión"),
    ("error", "Error"),
    ("ignored", "Ignorado"),
];
pub const ACTIVE_STATUSES: &[&str] =&["queued", "in_progress", "in_review", "changes_requested"];
pub const PENDING_STATUSES: &[&str] = &["received", "pending_confirmation", "awaiting_payment"];
pub const DONE_STATUSES: &[&str] = &["finished", "delivered"];

const fn re(entity: &'static str) -> Kind {
    Kind::Ref { entity }
}
const fn en(options: Opts) -> Kind {
    Kind::Enum { options }
}

pub static ENTITIES: &[Entity] = &[
    Entity {
        name: "clients",
        table: "clients",
        label: "Clientes",
        cols: &[
            r("name", "Nombre o alias", Kind::Text),
            f("avatar", "Avatar (URL de imagen)", Kind::Text),
            f("discord", "Discord", Kind::Text),
            f("email", "Correo electrónico", Kind::Text),
            f("vgen", "Usuario de VGen", Kind::Text),
            f("socials", "Redes sociales", Kind::List),
            f("country", "País", Kind::Text),
            f("timezone", "Zona horaria", Kind::Text),
            f("currency", "Moneda preferida", CCY),
            f("payment_method", "Método de pago", en(METHODS)),
            f("notes", "Notas privadas", Kind::LongText),
        ],
        soft: true,
        stamps: true,
        readonly: false,
        log: true,
        search: &["name", "discord", "email", "vgen", "country"],
        order: "name COLLATE NOCASE",
    },
    Entity {
        name: "categories",
        table: "categories",
        label: "Categorías",
        cols: &[
            r("name", "Nombre", Kind::Text),
            f("subcategories", "Subcategorías", Kind::List),
            f("base_price", "Precio base", Kind::Money),
            f("currency", "Moneda", CCY),
            f("est_hours", "Horas estimadas", Kind::Num),
            f("color", "Color", Kind::Color),
            f("icon", "Icono", en(ICONS)),
            f("addons", "Complementos", Kind::List),
            h("template", "Plantilla de producción", Kind::Json),
            h("builtin", "Predeterminada", Kind::Bool),
            h("sort", "Orden", Kind::Int),
        ],
        soft: true,
        stamps: true,
        readonly: false,
        log: true,
        search: &["name"],
        order: "sort, name COLLATE NOCASE",
    },
    Entity {
        name: "commissions",
        table: "commissions",
        label: "Comisiones",
        cols: &[
            h("code", "Identificador", Kind::Text),
            r("title", "Nombre del proyecto", Kind::Text),
            f("client_id", "Cliente", re("clients")),
            f("category_id", "Categoría", re("categories")),
            f("subcategory", "Subcategoría", Kind::Text),
            f("description", "Descripción general", Kind::LongText),
            f("price", "Precio acordado", Kind::Money),
            f("currency", "Moneda", CCY),
            f("deposit", "Anticipo requerido", Kind::Money),
            f("requested_at", "Fecha de solicitud", Kind::Date),
            f("start_date", "Fecha de inicio", Kind::Date),
            f("due_date", "Fecha de entrega", Kind::Date),
            f("est_hours", "Tiempo estimado (h)", Kind::Num),
            f("priority", "Prioridad", en(PRIORITY)),
            f("status", "Estado de producción", en(STATUS)),
            h("progress", "Progreso (%)", Kind::Int),
            f("revisions_included", "Revisiones incluidas", Kind::Int),
            f("revisions_used", "Revisiones utilizadas", Kind::Int),
            f("owner", "Responsable", Kind::Text),
            f("member_id", "Integrante responsable", re("members")),
            f("video_seconds", "Duración del video (s)", Kind::Int),
            f("complexity", "Complejidad", en(COMPLEXITY)),
            f("materials", "Materiales del cliente", en(MATERIALS)),
            f("awaiting_client", "Esperando respuesta del cliente", Kind::Bool),
            f("pending_info", "Información pendiente", Kind::List),
            f("refs", "Referencias visuales (URL)", Kind::List),
            f("links", "Enlaces externos", Kind::List),
            f("notes", "Notas privadas", Kind::LongText),
            h("archived", "Archivada", Kind::Bool),
            h("sort", "Orden", Kind::Num),
        ],
        soft: true,
        stamps: true,
        readonly: false,
        log: true,
        search: &["title", "code", "description", "subcategory", "owner"],
        order: "due_date IS NULL, due_date, id DESC",
    },
    Entity {
        name: "tasks",
        table: "tasks",
        label: "Tareas",
        cols: &[
            r("commission_id", "Comisión", re("commissions")),
            h("parent_id", "Tarea padre", re("tasks")),
            r("title", "Tarea", Kind::Text),
            f("hours", "Duración (h)", Kind::Num),
            f("weight", "Peso", Kind::Num),
            f("done", "Hecha", Kind::Bool),
            f("due_date", "Fecha límite", Kind::Date),
            f("member_id", "Asignada a", re("members")),
            f("depends_on", "Depende de", re("tasks")),
            f("skill", "Habilidad requerida", Kind::Text),
            f("scheduled_date", "Programada para", Kind::Date),
            f("notes", "Notas", Kind::LongText),
            h("sort", "Orden", Kind::Int),
        ],
        soft: false,
        stamps: true,
        readonly: false,
        log: false,
        search: &["title"],
        order: "sort, id",
    },
    Entity {
        name: "payments",
        table: "payments",
        label: "Pagos",
        cols: &[
            r("commission_id", "Comisión", re("commissions")),
            f("kind", "Tipo", en(PAY_KIND)),
            r("gross", "Cantidad bruta", Kind::Money),
            r("currency", "Moneda original", CCY),
            r("method", "Método de pago", en(METHODS)),
            r("date", "Fecha", Kind::Date),
            f("platform_fee", "Comisión de la plataforma", Kind::Money),
            f("tax", "Impuestos (IVA, retenciones)", Kind::Money),
            f("fx_rate", "Tipo de cambio usado (MXN por USD)", Kind::Num),
            f("net", "Cantidad neta (vacío = calcular)", Kind::Money),
            f("txn_id", "ID de transacción", Kind::Text),
            h("receipt", "Comprobante", Kind::Text),
            f("confirmed", "Dinero recibido y confirmado", Kind::Bool),
            f("notes", "Notas", Kind::LongText),
        ],
        soft: true,
        stamps: true,
        readonly: false,
        log: true,
        search: &["txn_id", "notes"],
        order: "date DESC, id DESC",
    },
    Entity {
        name: "refunds",
        table: "refunds",
        label: "Reembolsos",
        cols: &[
            r("commission_id", "Comisión", re("commissions")),
            f("payment_id", "Pago reembolsado", re("payments")),
            r("amount", "Cantidad reembolsada", Kind::Money),
            r("currency", "Moneda", CCY),
            r("date", "Fecha", Kind::Date),
            f("fx_rate", "Tipo de cambio (MXN por USD)", Kind::Num),
            f("notes", "Notas", Kind::LongText),
        ],
        soft: true,
        stamps: true,
        readonly: false,
        log: true,
        search: &["notes"],
        order: "date DESC, id DESC",
    },
    Entity {
        name: "expenses",
        table: "expenses",
        label: "Gastos",
        cols: &[
            r("date", "Fecha", Kind::Date),
            r("description", "Descripción", Kind::Text),
            f("category", "Categoría del gasto", Kind::Text),
            r("amount", "Cantidad", Kind::Money),
            r("currency", "Moneda", CCY),
            f("fx_rate", "Tipo de cambio (MXN por USD)", Kind::Num),
            f("commission_id", "Comisión relacionada", re("commissions")),
            f("notes", "Notas", Kind::LongText),
        ],
        soft: true,
        stamps: true,
        readonly: false,
        log: true,
        search: &["description", "category", "notes"],
        order: "date DESC, id DESC",
    },
    Entity {
        name: "time_entries",
        table: "time_entries",
        label: "Sesiones de trabajo",
        cols: &[
            r("commission_id", "Comisión", re("commissions")),
            f("task_id", "Tarea", re("tasks")),
            f("member", "Integrante", Kind::Text),
            r("started_at", "Inicio", Kind::DateTime),
            f("ended_at", "Fin", Kind::DateTime),
            f("notes", "Notas", Kind::LongText),
            h("manual", "Manual", Kind::Bool),
        ],
        soft: true,
        stamps: true,
        readonly: false,
        log: false,
        search: &["notes", "member"],
        order: "started_at DESC",
    },
    Entity {
        name: "services",
        table: "services",
        label: "Servicios",
        cols: &[
            r("name", "Servicio", Kind::Text),
            f("category_id", "Categoría", re("categories")),
            f("base_price", "Precio base", Kind::Money),
            r("currency", "Moneda", CCY),
            f("duration_seconds", "Duración incluida (segundos)", Kind::Int),
            f("revisions", "Revisiones incluidas", Kind::Int),
            f("resolution", "Resolución", Kind::Text),
            f("est_hours", "Tiempo estimado (h)", Kind::Num),
            f("deposit_pct", "Anticipo requerido (%)", Kind::Pct),
            f("conditions", "Condiciones", Kind::LongText),
            h("addons", "Complementos", Kind::Json),
        ],
        soft: true,
        stamps: true,
        readonly: false,
        log: true,
        search: &["name", "conditions"],
        order: "name COLLATE NOCASE",
    },
    Entity {
        name: "quotes",
        table: "quotes",
        label: "Cotizaciones",
        cols: &[
            h("code", "Folio", Kind::Text),
            r("title", "Título", Kind::Text),
            f("client_id", "Cliente", re("clients")),
            f("service_id", "Servicio", re("services")),
            f("lang", "Idioma", en(LANGS)),
            r("currency", "Moneda", CCY),
            f("deposit_pct", "Anticipo requerido (%)", Kind::Pct),
            f("valid_until", "Válida hasta", Kind::Date),
            f("status", "Estado", en(QUOTE_STATUS)),
            f("conditions", "Condiciones", Kind::LongText),
            f("notes", "Notas internas", Kind::LongText),
            h("items", "Conceptos", Kind::Json),
            h("commission_id", "Comisión creada", re("commissions")),
        ],
        soft: true,
        stamps: true,
        readonly: false,
        log: true,
        search: &["title", "code", "notes"],
        order: "id DESC",
    },
    Entity {
        name: "attachments",
        table: "attachments",
        label: "Archivos adjuntos",
        cols: &[
            r("commission_id", "Comisión", re("commissions")),
            r("name", "Nombre", Kind::Text),
            h("path", "Ruta", Kind::Text),
            h("size", "Tamaño", Kind::Int),
            h("mime", "Tipo", Kind::Text),
        ],
        soft: false,
        stamps: true,
        readonly: false,
        log: false,
        search: &["name"],
        order: "id DESC",
    },
    Entity {
        name: "calendar_events",
        table: "calendar_events",
        label: "Eventos",
        cols: &[
            r("title", "Título", Kind::Text),
            f("kind", "Tipo", en(EVENT_KIND)),
            r("start_at", "Inicio", Kind::DateTime),
            f("end_at", "Fin", Kind::DateTime),
            f("all_day", "Todo el día", Kind::Bool),
            f("repeat_weekly", "Repetir cada semana", Kind::Bool),
            f("repeat_until", "Repetir hasta", Kind::Date),
            f("commission_id", "Comisión", re("commissions")),
            f("member_id", "Solo para el integrante", re("members")),
            f("notes", "Notas", Kind::LongText),
        ],
        soft: true,
        stamps: true,
        readonly: false,
        log: true,
        search: &["title", "notes"],
        order: "start_at",
    },
    Entity {
        name: "members",
        table: "members",
        label: "Integrantes",
        cols: &[
            r("name", "Nombre", Kind::Text),
            f("skills", "Habilidades y especialidades", Kind::List),
            h("weekday_hours", "Horas por día", Kind::Json),
            f("max_week_hours", "Máximo semanal (h)", Kind::Num),
            f("color", "Color", Kind::Color),
            f("discord_id", "ID de usuario de Discord (para reconocer sus mensajes y comandos)", Kind::Text),
            h("is_owner", "Titular", Kind::Bool),
            f("notes", "Notas", Kind::LongText),
        ],
        soft: true,
        stamps: true,
        readonly: false,
        log: true,
        search: &["name", "skills"],
        order: "is_owner DESC, id",
    },
    Entity {
        name: "availability",
        table: "availability",
        label: "Disponibilidad temporal",
        cols: &[
            f("member_id", "Integrante (vacío = todos)", re("members")),
            r("start_date", "Desde", Kind::Date),
            r("end_date", "Hasta", Kind::Date),
            r("hours_per_day", "Horas por día", Kind::Num),
            f("note", "Nota", Kind::Text),
        ],
        soft: true,
        stamps: true,
        readonly: false,
        log: true,
        search: &["note"],
        order: "start_date DESC",
    },
    Entity {
        name: "reminders",
        table: "reminders",
        label: "Recordatorios",
        cols: &[
            r("title", "Recordatorio", Kind::Text),
            r("due_at", "Fecha y hora", Kind::DateTime),
            f("commission_id", "Comisión", re("commissions")),
            f("member_id", "Para", re("members")),
            f("done", "Hecho", Kind::Bool),
            h("notified", "Notificado", Kind::Bool),
            f("notes", "Notas", Kind::LongText),
        ],
        soft: true,
        stamps: true,
        readonly: false,
        log: true,
        search: &["title", "notes"],
        order: "done, due_at",
    },
    Entity {
        name: "inbox",
        table: "inbox",
        label: "Bandeja de entrada",
        cols: &[
            f("source", "Origen", Kind::Text),
            f("sender", "Remitente", Kind::Text),
            r("content", "Contenido", Kind::LongText),
            h("image", "Imagen", Kind::Text),
            h("content_hash", "Huella", Kind::Text),
            h("external_id", "ID externo", Kind::Text),
            f("status", "Estado", en(INBOX_STATUS)),
            h("summary", "Resumen", Kind::LongText),
            h("run_id", "Ejecución", Kind::Int),
            h("commission_id", "Comisión", re("commissions")),
            h("client_id", "Cliente", re("clients")),
        ],
        soft: true,
        stamps: true,
        readonly: false,
        log: false,
        search: &["content", "sender", "summary"],
        order: "id DESC",
    },
    Entity {
        name: "ai_runs",
        table: "ai_runs",
        label: "Ejecuciones del agente",
        cols: &[
            h("source", "Origen", Kind::Text),
            h("input", "Entrada", Kind::LongText),
            h("mode", "Modo", Kind::Text),
            h("status", "Estado", Kind::Text),
            h("summary", "Resumen", Kind::LongText),
            h("error", "Error", Kind::Text),
            h("turns", "Turnos", Kind::Int),
            h("prompt_tokens", "Tokens de entrada", Kind::Int),
            h("completion_tokens", "Tokens de salida", Kind::Int),
            h("cost", "Costo", Kind::Num),
            h("created_at", "Inicio", Kind::DateTime),
            h("finished_at", "Fin", Kind::DateTime),
        ],
        soft: false,
        stamps: false,
        readonly: true,
        log: false,
        search: &["input", "summary"],
        order: "id DESC",
    },
    Entity {
        name: "ai_actions",
        table: "ai_actions",
        label: "Acciones del agente",
        cols: &[
            h("run_id", "Ejecución", Kind::Int),
            h("seq", "Orden", Kind::Int),
            h("tool", "Herramienta", Kind::Text),
            h("args", "Argumentos", Kind::Json),
            h("status", "Estado", Kind::Text),
            h("reason", "Motivo", Kind::Text),
            h("result", "Resultado", Kind::Json),
            h("created_at", "Fecha", Kind::DateTime),
        ],
        soft: false,
        stamps: false,
        readonly: true,
        log: false,
        search: &["tool"],
        order: "run_id DESC, seq",
    },
    Entity {
        name: "fee_profiles",
        table: "fee_profiles",
        label: "Perfiles de tarifas",
        cols: &[
            r("name", "Nombre", Kind::Text),
            r("method", "Método", en(METHODS)),
            f("pct", "Comisión porcentual (%)", Kind::Pct),
            f("fixed_mxn", "Comisión fija en MXN", Kind::Money),
            f("fixed_usd", "Comisión fija en USD", Kind::Money),
            f("intl_pct", "Recargo internacional (%)", Kind::Pct),
            f("fx_pct", "Margen de conversión de divisas (%)", Kind::Pct),
            f("vat_pct", "IVA sobre comisiones (%)", Kind::Pct),
            f("source_url", "Fuente oficial", Kind::Text),
            f("source_date", "Fecha de actualización de la fuente", Kind::Date),
            f("notes", "Notas", Kind::LongText),
        ],
        soft: true,
        stamps: true,
        readonly: false,
        log: true,
        search: &["name"],
        order: "id",
    },
    Entity {
        name: "exchange_rates",
        table: "exchange_rates",
        label: "Tipos de cambio",
        cols: &[
            h("base", "Base", Kind::Text),
            h("quote", "Cotizada", Kind::Text),
            h("rate", "Tipo", Kind::Num),
            h("kind", "Clase", en(RATE_KIND)),
            h("source", "Fuente", Kind::Text),
            h("date", "Fecha", Kind::Date),
            h("fetched_at", "Registrado", Kind::DateTime),
        ],
        soft: false,
        stamps: false,
        readonly: true,
        log: false,
        search: &["source"],
        order: "fetched_at DESC",
    },
    Entity {
        name: "ai_requests",
        table: "ai_requests",
        label: "Solicitudes de IA",
        cols: &[
            h("created_at", "Fecha", Kind::DateTime),
            h("action", "Acción", Kind::Text),
            h("model", "Modelo", Kind::Text),
            h("prompt_tokens", "Tokens de entrada", Kind::Int),
            h("completion_tokens", "Tokens de salida", Kind::Int),
            h("cost", "Costo (USD)", Kind::Num),
            h("cost_estimated", "Costo estimado", Kind::Bool),
            h("cached", "Desde caché", Kind::Bool),
            h("ok", "Correcta", Kind::Bool),
            h("error", "Error", Kind::Text),
        ],
        soft: false,
        stamps: false,
        readonly: true,
        log: false,
        search: &["action", "error"],
        order: "id DESC",
    },
    Entity {
        name: "activity",
        table: "activity_log",
        label: "Historial de actividad",
        cols: &[
            h("at", "Fecha", Kind::DateTime),
            h("entity", "Entidad", Kind::Text),
            h("entity_id", "ID", Kind::Int),
            h("action", "Acción", Kind::Text),
            h("detail", "Detalle", Kind::Json),
        ],
        soft: false,
        stamps: false,
        readonly: true,
        log: false,
        search: &["entity", "action", "detail"],
        order: "id DESC",
    },
];

pub fn entity(name: &str) -> R<&'static Entity> {
    ENTITIES.iter().find(|e| e.name == name).ok_or_else(|| AppError(format!("Entidad desconocida: {name}")))
}

pub fn now() -> String {
    Local::now().naive_local().format("%Y-%m-%dT%H:%M:%S").to_string()
}
pub fn today() -> NaiveDate {
    Local::now().date_naive()
}

pub fn parse_date(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").ok()
}
pub fn parse_dt(s: &str) -> Option<NaiveDateTime> {
    let s = s.trim();
    for f in ["%Y-%m-%dT%H:%M:%S", "%Y-%m-%dT%H:%M", "%Y-%m-%d %H:%M:%S", "%Y-%m-%d %H:%M"] {
        if let Ok(d) = NaiveDateTime::parse_from_str(s, f) {
            return Some(d);
        }
    }
    if let Ok(d) = chrono::DateTime::parse_from_rfc3339(s) {
        return Some(d.with_timezone(&Local).naive_local());
    }
    parse_date(s).and_then(|d| d.and_hms_opt(0, 0, 0))
}
pub fn fmt_dt(d: NaiveDateTime) -> String {
    d.format("%Y-%m-%dT%H:%M:%S").to_string()
}

fn int_of(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64)),
        Value::String(s) => s.trim().parse().ok(),
        Value::Bool(b) => Some(*b as i64),
        _ => None,
    }
}

/// Valida y convierte un valor de entrada a su forma canónica en SQLite.
pub fn normalize(conn: &Connection, c: &Col, v: &Value) -> R<Sql> {
    let label = c.label;
    if matches!(c.kind, Kind::List) && (v.is_null() || v.as_array().is_some_and(|a| a.is_empty())) {
        return Ok(Sql::Text("[]".into()));
    }
    let empty = v.is_null() || v.as_str().is_some_and(|s| s.trim().is_empty());
    if empty {
        return if c.required { err(format!("«{label}» es obligatorio.")) } else { Ok(Sql::Null) };
    }
    let bad = || AppError(format!("«{label}» tiene un valor inválido."));
    let text = |max: usize| -> R<String> {
        let s = match v {
            Value::String(s) => s.trim().to_string(),
            Value::Number(n) => n.to_string(),
            _ => return Err(bad()),
        };
        if s.chars().count() > max {
            return err(format!("«{label}» es demasiado largo (máximo {max} caracteres)."));
        }
        Ok(s)
    };
    Ok(match c.kind {
        Kind::Text => Sql::Text(text(500)?),
        Kind::LongText => Sql::Text(text(20_000)?),
        Kind::Color => {
            let s = text(7)?;
            if !(s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit())) {
                return Err(bad());
            }
            Sql::Text(s.to_ascii_lowercase())
        }
        Kind::Int => {
            let n = int_of(v).ok_or_else(bad)?;
            if n < 0 {
                return err(format!("«{label}» no puede ser negativo."));
            }
            Sql::Integer(n)
        }
        Kind::Num | Kind::Money | Kind::Pct => {
            let d = money::dec_value(v).map_err(|_| bad())?.ok_or_else(bad)?;
            if d.is_sign_negative() {
                return err(format!("«{label}» no puede ser negativo."));
            }
            if matches!(c.kind, Kind::Pct) && d > rust_decimal::Decimal::from(100) {
                return err(format!("«{label}» debe estar entre 0 y 100."));
            }
            if d > rust_decimal::Decimal::from(1_000_000_000i64) {
                return err(format!("«{label}» es demasiado grande."));
            }
            Sql::Text(if matches!(c.kind, Kind::Money) { money::s2(d) } else { d.normalize().to_string() })
        }
        Kind::Date => {
            let d = parse_date(&text(40)?).ok_or_else(|| AppError(format!("«{label}» no es una fecha válida (AAAA-MM-DD).")))?;
            Sql::Text(d.format("%Y-%m-%d").to_string())
        }
        Kind::DateTime => {
            let d = parse_dt(&text(40)?).ok_or_else(|| AppError(format!("«{label}» no es una fecha y hora válida.")))?;
            Sql::Text(fmt_dt(d))
        }
        Kind::Bool => match v {
            Value::Bool(b) => Sql::Integer(*b as i64),
            _ => Sql::Integer((int_of(v).ok_or_else(bad)? != 0) as i64),
        },
        Kind::Enum { options } => {
            let s = text(60)?;
            if !options.iter().any(|(k, _)| *k == s) {
                return err(format!("«{label}»: valor no permitido «{s}»."));
            }
            Sql::Text(s)
        }
        Kind::Ref { entity: target } => {
            let id = int_of(v).ok_or_else(bad)?;
            let t = entity(target)?;
            let exists: bool = conn.query_row(&format!("SELECT EXISTS(SELECT 1 FROM {} WHERE id = ?)", t.table), [id], |r| r.get(0))?;
            if !exists {
                return err(format!("«{label}»: el registro {id} no existe."));
            }
            Sql::Integer(id)
        }
        Kind::List => {
            let arr = v.as_array().ok_or_else(bad)?;
            if arr.len() > 200 {
                return err(format!("«{label}» tiene demasiados elementos."));
            }
            let mut out = Vec::new();
            for x in arr {
                let s = x.as_str().ok_or_else(bad)?.trim();
                if s.chars().count() > 2000 {
                    return err(format!("Un elemento de «{label}» es demasiado largo."));
                }
                if !s.is_empty() {
                    out.push(s.to_string());
                }
            }
            Sql::Text(serde_json::to_string(&out)?)
        }
        Kind::Json => {
            let s = serde_json::to_string(v)?;
            if s.len() > 200_000 {
                return err(format!("«{label}» es demasiado grande."));
            }
            Sql::Text(s)
        }
    })
}

/// Valor SQLite → JSON para la interfaz.
pub fn to_json(kind: Option<Kind>, v: ValueRef) -> Value {
    match v {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(i) => match kind {
            Some(Kind::Bool) => Value::Bool(i != 0),
            _ => json!(i),
        },
        ValueRef::Real(f) => json!(f),
        ValueRef::Text(t) => {
            let s = String::from_utf8_lossy(t).to_string();
            match kind {
                Some(Kind::List) | Some(Kind::Json) => serde_json::from_str(&s).unwrap_or(Value::String(s)),
                _ => Value::String(s),
            }
        }
        ValueRef::Blob(_) => Value::Null,
    }
}

fn sql_to_json(kind: Kind, v: &Sql) -> Value {
    match v {
        Sql::Null => Value::Null,
        Sql::Integer(i) => to_json(Some(kind), ValueRef::Integer(*i)),
        Sql::Real(f) => json!(f),
        Sql::Text(s) => to_json(Some(kind), ValueRef::Text(s.as_bytes())),
        Sql::Blob(_) => Value::Null,
    }
}

fn select_cols(e: &Entity) -> Vec<&'static str> {
    let mut v = vec!["id"];
    v.extend(e.cols.iter().map(|c| c.name));
    if e.stamps {
        v.extend(["created_at", "updated_at"]);
    }
    if e.soft {
        v.push("deleted_at");
    }
    v
}

fn col_kind(e: &Entity, name: &str) -> Option<Kind> {
    e.cols.iter().find(|c| c.name == name).map(|c| c.kind)
}

fn row_json(e: &Entity, names: &[&str], row: &rusqlite::Row) -> rusqlite::Result<Value> {
    let mut m = Map::new();
    for (i, n) in names.iter().enumerate() {
        m.insert((*n).to_string(), to_json(col_kind(e, n), row.get_ref(i)?));
    }
    Ok(Value::Object(m))
}

#[derive(Deserialize, Default, Debug)]
#[serde(default)]
pub struct ListQuery {
    pub filters: Map<String, Value>,
    pub search: Option<String>,
    pub order: Option<String>,
    pub desc: Option<bool>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
    pub trash: bool,
}

fn scalar(v: &Value) -> R<Sql> {
    Ok(match v {
        Value::Bool(b) => Sql::Integer(*b as i64),
        Value::Number(n) => match n.as_i64() {
            Some(i) => Sql::Integer(i),
            None => Sql::Real(n.as_f64().unwrap_or(0.0)),
        },
        Value::String(s) => Sql::Text(s.clone()),
        _ => return err("Filtro inválido"),
    })
}

fn known_col<'a>(e: &Entity, k: &'a str) -> R<&'a str> {
    if k == "id" || select_cols(e).contains(&k) {
        Ok(k)
    } else {
        err(format!("Columna desconocida: {k}"))
    }
}

pub fn list(conn: &Connection, e: &Entity, q: &ListQuery) -> R<(Vec<Value>, i64)> {
    let mut wh: Vec<String> = Vec::new();
    let mut ps: Vec<Sql> = Vec::new();
    if e.soft {
        wh.push(if q.trash { "deleted_at IS NOT NULL".into() } else { "deleted_at IS NULL".into() });
    }
    for (k, v) in &q.filters {
        let col = known_col(e, k)?;
        match v {
            Value::Null => wh.push(format!("{col} IS NULL")),
            Value::Array(a) if a.is_empty() => wh.push("0".into()),
            Value::Array(a) => {
                wh.push(format!("{col} IN ({})", vec!["?"; a.len()].join(",")));
                for x in a {
                    ps.push(scalar(x)?);
                }
            }
            Value::Object(o) => {
                for (op, x) in o {
                    match (op.as_str(), x) {
                        ("not", Value::Array(a)) if !a.is_empty() => {
                            wh.push(format!("({col} IS NULL OR {col} NOT IN ({}))", vec!["?"; a.len()].join(",")));
                            for y in a {
                                ps.push(scalar(y)?);
                            }
                        }
                        ("not", Value::Array(_)) => {}
                        ("gte", x) => {
                            wh.push(format!("{col} >= ?"));
                            ps.push(scalar(x)?);
                        }
                        ("lte", x) => {
                            wh.push(format!("{col} <= ?"));
                            ps.push(scalar(x)?);
                        }
                        ("null", Value::Bool(b)) => wh.push(format!("{col} IS {}NULL", if *b { "" } else { "NOT " })),
                        _ => return err(format!("Operador de filtro inválido: {op}")),
                    }
                }
            }
            x => {
                wh.push(format!("{col} = ?"));
                ps.push(scalar(x)?);
            }
        }
    }
    if let Some(s) = q.search.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        for tok in s.split_whitespace().take(6) {
            let pat = format!("%{}%", tok.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
            let ors: Vec<String> = e.search.iter().map(|c| format!("{c} LIKE ? ESCAPE '\\'")).collect();
            wh.push(format!("({})", ors.join(" OR ")));
            for _ in e.search {
                ps.push(Sql::Text(pat.clone()));
            }
        }
    }
    let where_sql = if wh.is_empty() { String::new() } else { format!(" WHERE {}", wh.join(" AND ")) };
    let total: i64 = conn.query_row(&format!("SELECT COUNT(*) FROM {}{where_sql}", e.table), params_from_iter(ps.iter()), |r| r.get(0))?;
    let order = match &q.order {
        Some(o) => format!("{} {}, id DESC", known_col(e, o)?, if q.desc.unwrap_or(false) { "DESC" } else { "ASC" }),
        None => e.order.to_string(),
    };
    let limit = q.limit.unwrap_or(100).clamp(1, 2000);
    let offset = q.offset.unwrap_or(0).max(0);
    let names = select_cols(e);
    let sql = format!("SELECT {} FROM {}{where_sql} ORDER BY {order} LIMIT {limit} OFFSET {offset}", names.join(", "), e.table);
    let mut st = conn.prepare(&sql)?;
    let rows = st.query_map(params_from_iter(ps.iter()), |row| row_json(e, &names, row))?.collect::<Result<Vec<_>, _>>()?;
    Ok((rows, total))
}

pub fn get(conn: &Connection, e: &Entity, id: i64) -> R<Option<Value>> {
    let names = select_cols(e);
    Ok(conn
        .query_row(&format!("SELECT {} FROM {} WHERE id = ?", names.join(", "), e.table), [id], |row| row_json(e, &names, row))
        .optional()?)
}

pub fn log(conn: &Connection, entity: &str, id: i64, action: &str, detail: Value) -> R<()> {
    conn.execute(
        "INSERT INTO activity_log (at, entity, entity_id, action, detail) VALUES (?, ?, ?, ?, ?)",
        rusqlite::params![now(), entity, id, action, detail.to_string()],
    )?;
    Ok(())
}

fn short(v: &Value) -> Value {
    match v {
        Value::String(s) if s.chars().count() > 120 => Value::String(format!("{}…", s.chars().take(120).collect::<String>())),
        Value::Array(a) if a.len() > 10 => json!(format!("[{} elementos]", a.len())),
        x => x.clone(),
    }
}

pub type Fields = BTreeMap<&'static str, Sql>;

/// Inserta (sin `id`) o actualiza parcialmente (con `id`). Devuelve el id.
pub fn save(conn: &Connection, e: &Entity, data: &Map<String, Value>) -> R<i64> {
    if e.readonly {
        return err("Este registro es de solo lectura.");
    }
    let id = data.get("id").and_then(int_of);
    let old = match id {
        Some(id) => Some(get(conn, e, id)?.ok_or_else(|| AppError(format!("El registro {id} no existe.")))?),
        None => None,
    };
    let mut fields: Fields = BTreeMap::new();
    for c in e.cols {
        if let Some(v) = data.get(c.name) {
            fields.insert(c.name, normalize(conn, c, v)?);
        }
    }
    crate::domain::before_save(conn, e, old.as_ref(), &mut fields)?;
    if old.is_none() {
        for c in e.cols.iter().filter(|c| c.required) {
            if matches!(fields.get(c.name), None | Some(Sql::Null)) {
                return err(format!("«{}» es obligatorio.", c.label));
            }
        }
    }
    let ts = now();
    let id = match old {
        None => {
            let mut names: Vec<&str> = fields.keys().copied().collect();
            let mut vals: Vec<Sql> = fields.values().cloned().collect();
            if e.stamps {
                names.extend(["created_at", "updated_at"]);
                vals.extend([Sql::Text(ts.clone()), Sql::Text(ts)]);
            }
            let sql = if names.is_empty() {
                format!("INSERT INTO {} DEFAULT VALUES", e.table)
            } else {
                format!("INSERT INTO {} ({}) VALUES ({})", e.table, names.join(", "), vec!["?"; names.len()].join(", "))
            };
            conn.execute(&sql, params_from_iter(vals.iter()))?;
            let id = conn.last_insert_rowid();
            if e.log {
                let title = data.get("title").or_else(|| data.get("name")).or_else(|| data.get("description")).cloned().unwrap_or(Value::Null);
                log(conn, e.name, id, "create", json!({ "title": short(&title) }))?;
            }
            crate::domain::after_save(conn, e, id, true)?;
            id
        }
        Some(old) => {
            let id = id.unwrap();
            let mut diff = Map::new();
            for (k, v) in &fields {
                let newv = sql_to_json(col_kind(e, k).unwrap_or(Kind::Text), v);
                let oldv = old.get(*k).cloned().unwrap_or(Value::Null);
                if newv != oldv {
                    diff.insert((*k).to_string(), json!([short(&oldv), short(&newv)]));
                }
            }
            if diff.is_empty() {
                return Ok(id);
            }
            let changed: Vec<&str> = fields.keys().copied().filter(|k| diff.contains_key(*k)).collect();
            let mut sets: Vec<String> = changed.iter().map(|k| format!("{k} = ?")).collect();
            let mut vals: Vec<Sql> = changed.iter().map(|k| fields[k].clone()).collect();
            if e.stamps {
                sets.push("updated_at = ?".into());
                vals.push(Sql::Text(ts));
            }
            vals.push(Sql::Integer(id));
            conn.execute(&format!("UPDATE {} SET {} WHERE id = ?", e.table, sets.join(", ")), params_from_iter(vals.iter()))?;
            if e.log {
                log(conn, e.name, id, "update", Value::Object(diff))?;
            }
            crate::domain::after_save(conn, e, id, false)?;
            id
        }
    };
    Ok(id)
}

/// Borrado lógico (papelera) si la entidad lo admite; si no, borrado definitivo.
pub fn delete(conn: &Connection, e: &Entity, id: i64) -> R<()> {
    if e.readonly {
        return err("Este registro es de solo lectura.");
    }
    let before = get(conn, e, id)?.ok_or("El registro no existe.")?;
    if e.soft {
        conn.execute(&format!("UPDATE {} SET deleted_at = ? WHERE id = ?", e.table), rusqlite::params![now(), id])?;
    } else {
        crate::domain::before_purge(conn, e, &before)?;
        conn.execute(&format!("DELETE FROM {} WHERE id = ?", e.table), [id])?;
    }
    if e.log {
        log(conn, e.name, id, if e.soft { "trash" } else { "delete" }, json!({}))?;
    }
    crate::domain::after_delete(conn, e, &before)?;
    Ok(())
}

pub fn restore(conn: &Connection, e: &Entity, id: i64) -> R<()> {
    if !e.soft {
        return err("Este registro no está en la papelera.");
    }
    conn.execute(&format!("UPDATE {} SET deleted_at = NULL WHERE id = ?", e.table), [id])?;
    if e.log {
        log(conn, e.name, id, "restore", json!({}))?;
    }
    Ok(())
}

/// Elimina definitivamente un elemento que ya está en la papelera.
pub fn purge(conn: &Connection, e: &Entity, id: i64) -> R<()> {
    let row = get(conn, e, id)?.ok_or("El registro no existe.")?;
    if e.soft && row.get("deleted_at").is_none_or(|v| v.is_null()) {
        return err("Solo se pueden eliminar definitivamente elementos de la papelera.");
    }
    crate::domain::before_purge(conn, e, &row)?;
    conn.execute(&format!("DELETE FROM {} WHERE id = ?", e.table), [id])?;
    if e.log {
        log(conn, e.name, id, "purge", json!({}))?;
    }
    Ok(())
}

pub fn obj(v: Value) -> Map<String, Value> {
    match v {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}
