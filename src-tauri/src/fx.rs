//! Tipos de cambio USD/MXN: consulta a una fuente confiable (Frankfurter, datos del Banco Central Europeo),
//! registros manuales y tipo observado de PayPal. Sin internet se usa el último valor guardado.
use crate::error::*;
use crate::money;
use crate::schema;
use rusqlite::{params, Connection, OptionalExtension};
use rust_decimal::Decimal;
use serde::Serialize;
use std::str::FromStr;
use std::time::Duration;

pub const API_URL: &str = "https://api.frankfurter.dev/v1/latest?base=USD&symbols=MXN";
pub const API_SOURCE: &str = "Frankfurter · Banco Central Europeo";

#[derive(Debug, Serialize, Clone)]
pub struct Rate {
    pub id: i64,
    pub rate: Decimal,
    pub kind: String,
    pub source: Option<String>,
    pub date: String,
    pub fetched_at: String,
}

pub fn latest(conn: &Connection, kinds: &[&str]) -> R<Option<Rate>> {
    let q = format!(
        "SELECT id, rate, kind, source, date, fetched_at FROM exchange_rates WHERE kind IN ({}) ORDER BY fetched_at DESC, id DESC LIMIT 1",
        vec!["?"; kinds.len()].join(",")
    );
    Ok(conn
        .query_row(&q, rusqlite::params_from_iter(kinds.iter()), |r| {
            Ok(Rate { id: r.get(0)?, rate: money::col(r.get(1)?), kind: r.get(2)?, source: r.get(3)?, date: r.get(4)?, fetched_at: r.get(5)? })
        })
        .optional()?)
}

/// Tipo vigente para operaciones nuevas: el más reciente entre referencia y manual.
pub fn effective(conn: &Connection) -> R<Option<Decimal>> {
    Ok(latest(conn, &["reference", "manual"])?.map(|r| r.rate))
}

pub fn record(conn: &Connection, rate: Decimal, kind: &str, source: Option<&str>, date: &str) -> R<i64> {
    if rate <= Decimal::ZERO || rate > Decimal::from(1000) {
        return err("Tipo de cambio fuera de rango (MXN por USD).");
    }
    if !["reference", "manual", "paypal"].contains(&kind) {
        return err("Clase de tipo de cambio inválida.");
    }
    if schema::parse_date(date).is_none() {
        return err("Fecha inválida.");
    }
    conn.execute(
        "INSERT INTO exchange_rates (base, quote, rate, kind, source, date, fetched_at) VALUES ('USD', 'MXN', ?, ?, ?, ?, ?)",
        params![rate.normalize().to_string(), kind, source, date, schema::now()],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Interpreta la respuesta de Frankfurter: `{"date":"2026-11-27","rates":{"MXN":19.5117}}`.
pub fn parse_api(body: &str) -> R<(Decimal, String)> {
    let v: serde_json::Value = serde_json::from_str(body)?;
    let rate = v["rates"]["MXN"].as_number().ok_or("La respuesta no contiene el tipo MXN.")?.to_string();
    let rate = Decimal::from_str(&rate).or_else(|_| Decimal::from_scientific(&rate)).map_err(|_| AppError("Tipo de cambio ilegible.".into()))?;
    let date = v["date"].as_str().filter(|d| schema::parse_date(d).is_some()).ok_or("La respuesta no contiene una fecha válida.")?;
    if rate <= Decimal::ZERO {
        return err("Tipo de cambio inválido en la respuesta.");
    }
    Ok((rate, date.to_string()))
}

pub async fn fetch(url: &str) -> R<(Decimal, String)> {
    let client = reqwest::Client::builder().timeout(Duration::from_secs(12)).user_agent("MisterCommissions").build()?;
    let resp = client.get(url).send().await.map_err(|e| AppError(format!("Sin conexión con la fuente de tipos de cambio ({e}). Se usará el último valor guardado.")))?;
    if !resp.status().is_success() {
        return err(format!("La fuente de tipos de cambio respondió {}.", resp.status()));
    }
    parse_api(&resp.text().await?)
}

/// Guarda el valor consultado evitando duplicar el mismo dato del mismo día.
pub fn store_reference(conn: &Connection, rate: Decimal, date: &str) -> R<()> {
    if let Some(last) = latest(conn, &["reference"])? {
        if last.date == date && last.rate == rate {
            conn.execute("UPDATE exchange_rates SET fetched_at = ? WHERE id = ?", params![schema::now(), last.id])?;
            return Ok(());
        }
    }
    record(conn, rate, "reference", Some(API_SOURCE), date)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_frankfurter() {
        let (r, d) = parse_api(r#"{"amount":1.0,"base":"USD","date":"2026-11-27","rates":{"MXN":19.5117}}"#).unwrap();
        assert_eq!((r.to_string().as_str(), d.as_str()), ("19.5117", "2026-11-27"));
        assert!(parse_api(r#"{"rates":{}}"#).is_err());
        assert!(parse_api("<html>").is_err());
        assert!(parse_api(r#"{"date":"x","rates":{"MXN":19}}"#).is_err());
    }
}
