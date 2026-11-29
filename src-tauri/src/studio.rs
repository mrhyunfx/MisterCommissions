//! Piezas de la interfaz del estudio: portadas y fotos, conversación de Discord de una comisión y mover fechas
//! desde el calendario.
use crate::error::*;
use crate::schema;
use chrono::Duration;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Map, Value};

/// La interfaz reduce la imagen antes de enviarla; este tope evita que una foto sin reducir infle la base.
const MAX_IMAGE: usize = 400_000;

fn table(kind: &str) -> R<&'static str> {
    match kind {
        "commission" => Ok("commissions"),
        "member" => Ok("members"),
        _ => err("Tipo de imagen desconocido."),
    }
}

pub fn image_get(conn: &Connection, kind: &str, id: i64) -> R<Option<String>> {
    table(kind)?;
    Ok(conn.query_row("SELECT data FROM images WHERE kind = ? AND ref_id = ?", params![kind, id], |r| r.get(0)).optional()?)
}

pub fn image_set(conn: &Connection, kind: &str, id: i64, data: Option<String>) -> R<()> {
    let t = table(kind)?;
    let Some(data) = data else {
        conn.execute("DELETE FROM images WHERE kind = ? AND ref_id = ?", params![kind, id])?;
        return Ok(());
    };
    let body = ["data:image/jpeg;base64,", "data:image/png;base64,", "data:image/webp;base64,"].iter().find_map(|p| data.strip_prefix(p));
    if !body.is_some_and(|b| !b.is_empty() && b.bytes().all(|c| c.is_ascii_alphanumeric() || b"+/=".contains(&c))) {
        return err("La imagen debe ser JPG, PNG o WebP.");
    }
    if data.len() > MAX_IMAGE {
        return err("La imagen es demasiado grande.");
    }
    let exists: bool = conn.query_row(&format!("SELECT EXISTS(SELECT 1 FROM {t} WHERE id = ?)"), [id], |r| r.get(0))?;
    if !exists {
        return err("El registro ya no existe.");
    }
    conn.execute(
        "INSERT INTO images (kind, ref_id, data, updated_at) VALUES (?, ?, ?, ?)
         ON CONFLICT(kind, ref_id) DO UPDATE SET data = excluded.data, updated_at = excluded.updated_at",
        params![kind, id, data, chrono::Local::now().format("%Y-%m-%dT%H:%M:%S%.3f").to_string()],
    )?;
    Ok(())
}

/// Últimos mensajes guardados del ticket de la comisión (caché local: no llama a Discord ni a la IA).
pub fn commission_chat(conn: &Connection, id: i64) -> R<Value> {
    let ticket: Option<(String, String, String, Option<String>)> = conn
        .query_row(
            "SELECT t.channel_id, t.guild_id, t.name, t.summary FROM discord_tickets t JOIN commissions c ON c.id = ?1
             WHERE t.commission_id = ?1 OR t.channel_id = c.discord_channel_id ORDER BY t.updated_at DESC LIMIT 1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let Some((channel, guild, name, summary)) = ticket else { return Ok(Value::Null) };
    let mut st = conn.prepare(
        "SELECT author_name, role, content, created_at, attachments FROM discord_messages WHERE channel_id = ? AND deleted = 0 ORDER BY id DESC LIMIT 80",
    )?;
    let mut messages = st
        .query_map([&channel], |r| {
            let files: Value = serde_json::from_str(&r.get::<_, String>(4)?).unwrap_or(Value::Null);
            Ok(json!({"author": r.get::<_, Option<String>>(0)?, "role": r.get::<_, String>(1)?, "text": r.get::<_, String>(2)?,
                "at": r.get::<_, String>(3)?, "files": files.as_array().map(Vec::len).unwrap_or(0)}))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    messages.reverse();
    Ok(json!({"name": name, "summary": summary, "url": crate::discord::link(&guild, &channel), "messages": messages}))
}

/// Mueve en el calendario lo que está en `from` al día `to`, conservando hora y duración. La confirmación de las
/// fechas acordadas con el cliente la pide la interfaz antes de llamar.
pub fn calendar_move(conn: &Connection, kind: &str, id: i64, from: &str, to: &str) -> R<()> {
    let day = |s: &str| schema::parse_date(s).ok_or_else(|| AppError("Fecha inválida.".into()));
    let delta = day(to)? - day(from)?;
    if delta == Duration::zero() {
        return Ok(());
    }
    let (entity, cols): (&str, &[&str]) = match kind {
        "due" => ("commissions", &["due_date"]),
        "start" => ("commissions", &["start_date"]),
        "task" => ("tasks", &["due_date"]),
        "reminder" => ("reminders", &["due_at"]),
        "event" => ("calendar_events", &["start_at", "end_at", "repeat_until"]),
        _ => return err("Este elemento no se puede mover."),
    };
    let e = schema::entity(entity)?;
    let row = schema::get(conn, e, id)?.ok_or("El elemento ya no existe.")?;
    let mut data = Map::new();
    data.insert("id".into(), json!(id));
    for col in cols {
        let Some(old) = row[*col].as_str() else { continue };
        // «AAAA-MM-DD» o «AAAA-MM-DDTHH:MM:SS»: solo cambia la parte de la fecha.
        let (d, time) = old.split_at(old.len().min(10));
        data.insert((*col).into(), json!(format!("{}{time}", day(d)? + delta)));
    }
    if data.len() == 1 {
        return err("Este elemento no tiene fecha.");
    }
    let tx = conn.unchecked_transaction()?;
    schema::save(&tx, e, &data)?;
    if kind == "reminder" {
        tx.execute("UPDATE reminders SET notified = 0 WHERE id = ?", [id])?;
    }
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn save(c: &Connection, entity: &str, v: Value) -> i64 {
        schema::save(c, schema::entity(entity).unwrap(), v.as_object().unwrap()).unwrap()
    }
    fn get(c: &Connection, entity: &str, id: i64) -> Value {
        schema::get(c, schema::entity(entity).unwrap(), id).unwrap().unwrap()
    }

    #[test]
    fn images_are_validated_and_follow_their_owner() {
        let c = crate::db::open_memory().unwrap();
        let id = save(&c, "commissions", json!({"title": "Portada"}));
        let ok = "data:image/png;base64,iVBORw0KGgo=".to_string();
        assert!(image_set(&c, "commission", id, Some("data:text/html;base64,AAAA".into())).is_err());
        assert!(image_set(&c, "commission", id, Some("data:image/png;base64,\"><script>".into())).is_err());
        assert!(image_set(&c, "commission", id, Some(format!("data:image/png;base64,{}", "A".repeat(MAX_IMAGE)))).is_err());
        assert!(image_set(&c, "commission", 999, Some(ok.clone())).is_err());
        assert!(image_set(&c, "settings", id, Some(ok.clone())).is_err());
        image_set(&c, "commission", id, Some(ok.clone())).unwrap();
        assert_eq!(image_get(&c, "commission", id).unwrap(), Some(ok.clone()));
        // Al borrar definitivamente, la imagen no queda huérfana (SQLite puede reutilizar el id).
        let e = schema::entity("commissions").unwrap();
        schema::delete(&c, e, id).unwrap();
        assert!(image_get(&c, "commission", id).unwrap().is_some(), "en la papelera se conserva");
        schema::purge(&c, e, id).unwrap();
        assert_eq!(image_get(&c, "commission", id).unwrap(), None);
    }

    #[test]
    fn moving_dates_keeps_time_and_duration() {
        let c = crate::db::open_memory().unwrap();
        let cid = save(&c, "commissions", json!({"title": "MV", "start_date": "2026-12-01", "due_date": "2026-12-10"}));
        calendar_move(&c, "due", cid, "2026-12-10", "2026-12-14").unwrap();
        assert_eq!(get(&c, "commissions", cid)["due_date"], "2026-12-14");
        assert!(calendar_move(&c, "due", cid, "2026-12-14", "2026-11-20").is_err(), "no antes del inicio");
        assert_eq!(get(&c, "commissions", cid)["due_date"], "2026-12-14");
        let ev = save(&c, "calendar_events", json!({"title": "Revisión", "kind": "revision", "start_at": "2026-12-02T16:00", "end_at": "2026-12-02T17:30", "all_day": false}));
        // Se arrastra la repetición de una semana después: la serie se desplaza lo mismo.
        calendar_move(&c, "event", ev, "2026-12-09", "2026-12-11").unwrap();
        let e = get(&c, "calendar_events", ev);
        assert_eq!((e["start_at"].as_str(), e["end_at"].as_str()), (Some("2026-12-04T16:00:00"), Some("2026-12-04T17:30:00")));
        let r = save(&c, "reminders", json!({"title": "Pedir letra", "due_at": "2026-12-03T09:15"}));
        c.execute("UPDATE reminders SET notified = 1", []).unwrap();
        calendar_move(&c, "reminder", r, "2026-12-03", "2026-12-05").unwrap();
        let v = get(&c, "reminders", r);
        assert_eq!((v["due_at"].as_str(), v["notified"].as_bool()), (Some("2026-12-05T09:15:00"), Some(false)));
        assert!(calendar_move(&c, "work", cid, "2026-12-01", "2026-12-02").is_err());
        assert!(calendar_move(&c, "task", 999, "2026-12-01", "2026-12-02").is_err());
    }
}
