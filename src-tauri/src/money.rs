//! Dinero con `rust_decimal`: nunca f64 para cantidades monetarias.
use crate::error::*;
use rust_decimal::{Decimal, RoundingStrategy};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Hash)]
pub enum Ccy {
    USD,
    MXN,
}

impl Ccy {
    pub fn parse(s: &str) -> R<Ccy> {
        match s.trim().to_ascii_uppercase().as_str() {
            "USD" => Ok(Ccy::USD),
            "MXN" => Ok(Ccy::MXN),
            o => err(format!("Moneda no soportada: «{o}». Usa USD o MXN.")),
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Ccy::USD => "USD",
            Ccy::MXN => "MXN",
        }
    }
}

/// Interpreta "1,234.50", "$99", "12.5" o "12,5" (coma decimal con 1–2 dígitos).
pub fn parse_dec(s: &str) -> R<Decimal> {
    let t: String = s.trim().chars().filter(|c| !matches!(c, ' ' | '$' | '_')).collect();
    if t.is_empty() {
        return err("Cantidad vacía");
    }
    let t = match t.rsplit_once(',') {
        Some((a, b)) if !t.contains('.') && (1..=2).contains(&b.len()) && !a.contains(',') => format!("{a}.{b}"),
        _ => t.replace(',', ""),
    };
    Decimal::from_str(&t)
        .or_else(|_| Decimal::from_scientific(&t))
        .map_err(|_| AppError(format!("Cantidad inválida: «{s}»")))
}

/// Decimal desde JSON (cadena o número). `None` si es null o vacío.
pub fn dec_value(v: &Value) -> R<Option<Decimal>> {
    match v {
        Value::Null => Ok(None),
        Value::String(s) if s.trim().is_empty() => Ok(None),
        Value::String(s) => parse_dec(s).map(Some),
        Value::Number(n) => parse_dec(&n.to_string()).map(Some),
        _ => err("Se esperaba una cantidad"),
    }
}

pub fn round2(d: Decimal) -> Decimal {
    d.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
}

/// Siempre con dos decimales: "12.50".
pub fn s2(d: Decimal) -> String {
    let mut x = round2(d);
    x.rescale(2);
    x.to_string()
}

/// `rate` = pesos mexicanos por 1 dólar.
pub fn convert(amount: Decimal, from: Ccy, to: Ccy, rate: Decimal) -> R<Decimal> {
    if from == to {
        return Ok(amount);
    }
    if rate <= Decimal::ZERO {
        return err("Tipo de cambio inválido");
    }
    Ok(match (from, to) {
        (Ccy::USD, Ccy::MXN) => amount * rate,
        _ => amount / rate,
    })
}

/// Lee una columna decimal guardada como texto.
pub fn col(s: Option<String>) -> Decimal {
    s.and_then(|s| Decimal::from_str(&s).ok()).unwrap_or(Decimal::ZERO)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }

    #[test]
    fn parses_formats() {
        assert_eq!(parse_dec("1,234.50").unwrap(), d("1234.50"));
        assert_eq!(parse_dec("$ 99").unwrap(), d("99"));
        assert_eq!(parse_dec("12,5").unwrap(), d("12.5"));
        assert_eq!(parse_dec("1,000").unwrap(), d("1000"));
        assert!(parse_dec("abc").is_err());
        assert!(parse_dec("").is_err());
        assert_eq!(dec_value(&serde_json::json!(0.1)).unwrap(), Some(d("0.1")));
    }

    #[test]
    fn rounding_and_format() {
        assert_eq!(s2(d("0.005")), "0.01");
        assert_eq!(s2(d("2.675")), "2.68"); // con f64 esto da 2.67
        assert_eq!(s2(d("10")), "10.00");
        assert_eq!(d("0.1") + d("0.2"), d("0.3"));
    }

    #[test]
    fn conversion_both_ways() {
        let r = d("19.5117");
        assert_eq!(round2(convert(d("100"), Ccy::USD, Ccy::MXN, r).unwrap()), d("1951.17"));
        assert_eq!(round2(convert(d("1951.17"), Ccy::MXN, Ccy::USD, r).unwrap()), d("100.00"));
        assert_eq!(convert(d("5"), Ccy::MXN, Ccy::MXN, Decimal::ZERO).unwrap(), d("5"));
        assert!(convert(d("5"), Ccy::MXN, Ccy::USD, Decimal::ZERO).is_err());
    }
}
