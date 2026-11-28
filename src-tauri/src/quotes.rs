//! Cotizaciones reutilizables: conceptos, totales, texto para Discord/VGen (ES/EN) y conversión a comisión.
use crate::error::*;
use crate::money;
use crate::schema;
use rusqlite::{params, Connection, OptionalExtension};
use rust_decimal::Decimal;
use serde_json::{json, Map, Value};

pub fn validate_items(v: &Value) -> R<Value> {
    let arr = v.as_array().ok_or("Los conceptos deben ser una lista.")?;
    if arr.len() > 100 {
        return err("Demasiados conceptos.");
    }
    let mut out = Vec::new();
    for it in arr {
        let label = it.get("label").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).ok_or("Cada concepto necesita una descripción.")?;
        let qty = money::dec_value(it.get("qty").unwrap_or(&json!(1)))?.unwrap_or(Decimal::ONE);
        let price = money::dec_value(it.get("price").unwrap_or(&Value::Null))?.ok_or_else(|| AppError(format!("«{label}» no tiene precio.")))?;
        if qty <= Decimal::ZERO || price.is_sign_negative() {
            return err(format!("«{label}»: cantidad o precio inválidos."));
        }
        let kind = it.get("kind").and_then(Value::as_str).filter(|k| ["service", "addon", "custom"].contains(k)).unwrap_or("custom");
        out.push(json!({"label": label, "qty": qty.normalize().to_string(), "price": money::s2(price), "kind": kind}));
    }
    Ok(Value::Array(out))
}

pub fn validate_addons(v: &Value) -> R<Value> {
    let arr = v.as_array().ok_or("Los complementos deben ser una lista.")?;
    let mut out = Vec::new();
    for a in arr.iter().take(100) {
        let name = a.get("name").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).ok_or("Cada complemento necesita nombre.")?;
        let price = money::dec_value(a.get("price").unwrap_or(&Value::Null))?;
        if price.is_some_and(|p| p.is_sign_negative()) {
            return err("Precio de complemento inválido.");
        }
        out.push(json!({"name": name, "price": price.map(money::s2)}));
    }
    Ok(Value::Array(out))
}

pub fn items_total(items: &Value) -> Decimal {
    items
        .as_array()
        .into_iter()
        .flatten()
        .map(|i| money::col(i["qty"].as_str().map(String::from)) * money::col(i["price"].as_str().map(String::from)))
        .sum()
}

pub fn view(conn: &Connection, id: i64) -> R<Value> {
    let e = schema::entity("quotes")?;
    let q = schema::get(conn, e, id)?.ok_or("La cotización no existe.")?;
    let client: Option<String> = match q["client_id"].as_i64() {
        Some(c) => conn.query_row("SELECT name FROM clients WHERE id = ?", [c], |r| r.get(0)).optional()?,
        None => None,
    };
    let service: Option<(String, Option<i64>, Option<i64>, Option<String>, Option<String>)> = match q["service_id"].as_i64() {
        Some(s) => conn
            .query_row("SELECT name, duration_seconds, revisions, resolution, est_hours FROM services WHERE id = ?", [s], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .optional()?,
        None => None,
    };
    let total = items_total(&q["items"]);
    let dep_pct = q["deposit_pct"].as_str().map(|s| money::col(Some(s.into()))).unwrap_or(Decimal::ZERO);
    let deposit = money::round2(total * dep_pct / Decimal::ONE_HUNDRED);
    let lines: Vec<Value> = q["items"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|i| {
            let line = money::col(i["qty"].as_str().map(String::from)) * money::col(i["price"].as_str().map(String::from));
            json!({"label": i["label"], "qty": i["qty"], "price": i["price"], "total": money::s2(line), "kind": i["kind"]})
        })
        .collect();
    let footer = crate::settings::get_str(conn, "quote_footer").unwrap_or_default();
    let owner = crate::settings::get_str(conn, "owner_name").unwrap_or_default();
    let mut v = json!({
        "quote": q, "client": client, "lines": lines, "total": money::s2(total), "deposit": money::s2(deposit),
        "balance": money::s2(total - deposit), "footer": footer, "owner": owner,
        "service": service.map(|s| json!({"name": s.0, "duration_seconds": s.1, "revisions": s.2, "resolution": s.3, "est_hours": s.4})),
    });
    let es = text(&v, "es");
    let en = text(&v, "en");
    v["text_es"] = json!(es);
    v["text_en"] = json!(en);
    Ok(v)
}

fn fmt_money(s: &str, ccy: &str) -> String {
    let (int, dec) = s.split_once('.').unwrap_or((s, "00"));
    let mut g = String::new();
    for (i, c) in int.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            g.push(',');
        }
        g.push(c);
    }
    format!("${}.{dec} {ccy}", g.chars().rev().collect::<String>())
}

/// Texto listo para pegar en Discord o VGen (Markdown ligero).
pub fn text(v: &Value, lang: &str) -> String {
    let en = lang == "en";
    let t = |es: &'static str, e: &'static str| if en { e } else { es };
    let q = &v["quote"];
    let ccy = q["currency"].as_str().unwrap_or("USD");
    let mut s = format!("**{}** — {} {}\n", q["title"].as_str().unwrap_or(""), t("Cotización", "Quote"), q["code"].as_str().unwrap_or(""));
    if let Some(c) = v["client"].as_str() {
        s += &format!("{}: {c}\n", t("Cliente", "Client"));
    }
    if let Some(sv) = v["service"].as_object() {
        s += &format!("{}: {}\n", t("Servicio", "Service"), sv["name"].as_str().unwrap_or(""));
        let mut inc = Vec::new();
        if let Some(d) = sv["duration_seconds"].as_i64() {
            inc.push(format!("{} {}s", t("duración", "duration"), d));
        }
        if let Some(r) = sv["revisions"].as_i64() {
            inc.push(format!("{r} {}", t("revisiones", "revisions")));
        }
        if let Some(r) = sv["resolution"].as_str() {
            inc.push(r.to_string());
        }
        if !inc.is_empty() {
            s += &format!("{}: {}\n", t("Incluye", "Includes"), inc.join(" · "));
        }
    }
    s.push('\n');
    for l in v["lines"].as_array().into_iter().flatten() {
        let qty = l["qty"].as_str().unwrap_or("1");
        let qty = if qty == "1" { String::new() } else { format!(" ×{qty}") };
        s += &format!("• {}{qty} — {}\n", l["label"].as_str().unwrap_or(""), fmt_money(l["total"].as_str().unwrap_or("0.00"), ccy));
    }
    s += &format!("\n**Total: {}**\n", fmt_money(v["total"].as_str().unwrap_or("0.00"), ccy));
    if v["deposit"].as_str().is_some_and(|d| d != "0.00") {
        s += &format!(
            "{} ({}%): {} · {}: {}\n",
            t("Anticipo requerido", "Required deposit"),
            q["deposit_pct"].as_str().unwrap_or("0"),
            fmt_money(v["deposit"].as_str().unwrap_or("0.00"), ccy),
            t("resto", "balance"),
            fmt_money(v["balance"].as_str().unwrap_or("0.00"), ccy)
        );
    }
    if let Some(d) = q["valid_until"].as_str() {
        s += &format!("{}: {d}\n", t("Válida hasta", "Valid until"));
    }
    if let Some(c) = q["conditions"].as_str().filter(|c| !c.is_empty()) {
        s += &format!("\n{}:\n{c}\n", t("Condiciones", "Terms"));
    }
    if let Some(f) = v["footer"].as_str().filter(|f| !f.is_empty()) {
        s += &format!("\n{f}\n");
    }
    s
}

/// Convierte una cotización aceptada en comisión (con plantilla de tareas de la categoría del servicio).
pub fn convert(conn: &Connection, id: i64) -> R<i64> {
    let v = view(conn, id)?;
    let q = &v["quote"];
    if q["status"] == "converted" || q["commission_id"].is_i64() {
        return err("Esta cotización ya se convirtió en comisión.");
    }
    if q["status"] == "rejected" {
        return err("La cotización fue rechazada; cámbiala a «Aceptada» para convertirla.");
    }
    let svc: Option<(Option<i64>, Option<i64>, Option<String>)> = match q["service_id"].as_i64() {
        Some(s) => conn.query_row("SELECT category_id, revisions, est_hours FROM services WHERE id = ?", [s], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?,
        None => None,
    };
    let desc: Vec<String> = v["lines"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|l| format!("• {} ×{} — {}", l["label"].as_str().unwrap_or(""), l["qty"].as_str().unwrap_or("1"), l["total"].as_str().unwrap_or("")))
        .collect();
    let mut m = Map::new();
    m.insert("title".into(), q["title"].clone());
    m.insert("client_id".into(), q["client_id"].clone());
    m.insert("price".into(), v["total"].clone());
    m.insert("currency".into(), q["currency"].clone());
    if v["deposit"] != "0.00" {
        m.insert("deposit".into(), v["deposit"].clone());
    }
    m.insert("status".into(), json!("pending_confirmation"));
    m.insert("description".into(), json!(format!("Desde la cotización {}:\n{}", q["code"].as_str().unwrap_or(""), desc.join("\n"))));
    if let Some((cat, rev, est)) = svc {
        m.insert("category_id".into(), json!(cat));
        m.insert("revisions_included".into(), json!(rev));
        m.insert("est_hours".into(), json!(est));
    }
    let tx = conn.unchecked_transaction()?;
    let cid = schema::save(&tx, schema::entity("commissions")?, &m)?;
    tx.execute("UPDATE quotes SET status = 'converted', commission_id = ?, updated_at = ? WHERE id = ?", params![cid, schema::now(), id])?;
    schema::log(&tx, "quotes", id, "convert", json!({"commission_id": cid}))?;
    tx.commit()?;
    Ok(cid)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn items_validation_and_total() {
        let v = validate_items(&json!([{"label": "Music Video 2 min", "qty": 1, "price": "350"}, {"label": "Render 4K", "qty": "2", "price": 25.5}])).unwrap();
        assert_eq!(money::s2(items_total(&v)), "401.00");
        assert!(validate_items(&json!([{"label": "", "price": 1}])).is_err());
        assert!(validate_items(&json!([{"label": "x", "price": -1}])).is_err());
        assert!(validate_items(&json!([{"label": "x"}])).is_err());
    }
    #[test]
    fn money_format() {
        assert_eq!(fmt_money("1234567.50", "MXN"), "$1,234,567.50 MXN");
        assert_eq!(fmt_money("12.00", "USD"), "$12.00 USD");
    }
}
