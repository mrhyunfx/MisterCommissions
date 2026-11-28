//! Exportación CSV y JSON (todas las filas, incluida la papelera).
use crate::error::*;
use crate::schema::{self, ListQuery};
use rusqlite::Connection;
use serde_json::{json, Map, Value};

fn all_rows(conn: &Connection, e: &schema::Entity) -> R<Vec<Value>> {
    let mut rows = Vec::new();
    for trash in [false, true] {
        if trash && !e.soft {
            continue;
        }
        let mut offset = 0;
        loop {
            let q = ListQuery { limit: Some(2000), offset: Some(offset), trash, ..Default::default() };
            let (page, total) = schema::list(conn, e, &q)?;
            let n = page.len() as i64;
            rows.extend(page);
            offset += n;
            if n == 0 || offset >= total {
                break;
            }
        }
    }
    Ok(rows)
}

fn cell(v: &Value) -> String {
    let s = match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Bool(b) => if *b { "1".into() } else { "0".into() },
        x => x.to_string(),
    };
    // Evita inyección de fórmulas al abrir el CSV en una hoja de cálculo.
    let s = if s.starts_with(['=', '+', '-', '@']) && s.parse::<f64>().is_err() { format!("'{s}") } else { s };
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s
    }
}

pub fn csv(conn: &Connection, entity: &str) -> R<String> {
    let e = schema::entity(entity)?;
    let rows = all_rows(conn, e)?;
    let mut cols = vec!["id".to_string()];
    cols.extend(e.cols.iter().map(|c| c.name.to_string()));
    if e.stamps {
        cols.extend(["created_at".into(), "updated_at".into()]);
    }
    if e.soft {
        cols.push("deleted_at".into());
    }
    let mut out = String::from("\u{feff}");
    out += &cols.join(",");
    out += "\r\n";
    for r in rows {
        let line: Vec<String> = cols.iter().map(|c| cell(&r[c.as_str()])).collect();
        out += &line.join(",");
        out += "\r\n";
    }
    Ok(out)
}

pub fn json_all(conn: &Connection) -> R<Value> {
    let mut m = Map::new();
    for e in schema::ENTITIES.iter().filter(|e| e.name != "ai_requests") {
        m.insert(e.name.into(), Value::Array(all_rows(conn, e)?));
    }
    m.insert("settings".into(), Value::Object(crate::settings::all(conn)?));
    Ok(json!({"app": "MisterCommissions", "schema": crate::db::version(conn)?, "exported_at": schema::now(), "data": m}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn csv_cells() {
        assert_eq!(cell(&json!("a,b")), "\"a,b\"");
        assert_eq!(cell(&json!("=HYPERLINK(1)")), "'=HYPERLINK(1)");
        assert_eq!(cell(&json!("-12.5")), "-12.5");
        assert_eq!(cell(&json!(true)), "1");
    }
}
