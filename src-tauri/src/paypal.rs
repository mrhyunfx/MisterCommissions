//! Calculadora de tarifas (PayPal México u otros métodos) a partir de perfiles editables.
//! Todos los resultados son ESTIMADOS: el dinero confirmado es el que registras en Finanzas.
use crate::error::*;
use crate::money::{self, round2, Ccy};
use rust_decimal::Decimal;
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct Profile {
    pub id: i64,
    pub name: String,
    pub method: String,
    pub pct: Decimal,
    pub fixed_mxn: Decimal,
    pub fixed_usd: Decimal,
    pub intl_pct: Decimal,
    pub fx_pct: Decimal,
    pub vat_pct: Decimal,
    pub source_url: Option<String>,
    pub source_date: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Conversion {
    pub to: Ccy,
    pub ref_rate: Decimal,
    pub at_reference: Decimal,
    pub fx_fee: Decimal,
    pub fx_vat: Decimal,
    pub net: Decimal,
    /// Tipo de cambio efectivo aplicado (unidades destino por unidad origen).
    pub applied_rate: Decimal,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Breakdown {
    pub gross: Decimal,
    pub currency: Ccy,
    pub pct: Decimal,
    pub pct_fee: Decimal,
    pub fixed_fee: Decimal,
    pub fee: Decimal,
    pub vat: Decimal,
    pub net: Decimal,
    pub effective_pct: Decimal,
    pub conversion: Option<Conversion>,
    /// Lo que finalmente recibes (tras conversión si la hay).
    pub receive: Decimal,
    pub receive_currency: Ccy,
    pub estimated: bool,
}

const HUNDRED: Decimal = Decimal::ONE_HUNDRED;

pub fn fixed_for(p: &Profile, c: Ccy) -> Decimal {
    match c {
        Ccy::MXN => p.fixed_mxn,
        Ccy::USD => p.fixed_usd,
    }
}

/// Modo 1: el cliente paga `gross`; ¿cuánto recibo?
pub fn forward(p: &Profile, gross: Decimal, c: Ccy, international: bool, convert: Option<(Ccy, Decimal)>) -> R<Breakdown> {
    if gross < Decimal::ZERO {
        return err("La cantidad no puede ser negativa.");
    }
    let pct = p.pct + if international { p.intl_pct } else { Decimal::ZERO };
    let pct_fee = round2(gross * pct / HUNDRED);
    let fixed_fee = if gross > Decimal::ZERO { fixed_for(p, c) } else { Decimal::ZERO };
    let fee = pct_fee + fixed_fee;
    let vat = round2(fee * p.vat_pct / HUNDRED);
    let net = gross - fee - vat;
    let conversion = match convert {
        Some((to, rate)) if to != c => {
            let at_ref = round2(money::convert(net, c, to, rate)?);
            let fx_fee = round2(at_ref * p.fx_pct / HUNDRED);
            let fx_vat = round2(fx_fee * p.vat_pct / HUNDRED);
            let out = at_ref - fx_fee - fx_vat;
            let applied = if net > Decimal::ZERO { (out / net).round_dp(4) } else { Decimal::ZERO };
            Some(Conversion { to, ref_rate: rate, at_reference: at_ref, fx_fee, fx_vat, net: out, applied_rate: applied })
        }
        _ => None,
    };
    let (receive, receive_currency) = match &conversion {
        Some(cv) => (cv.net, cv.to),
        None => (net, c),
    };
    let effective_pct = if gross > Decimal::ZERO { ((fee + vat) / gross * HUNDRED).round_dp(2) } else { Decimal::ZERO };
    Ok(Breakdown { gross, currency: c, pct, pct_fee, fixed_fee, fee, vat, net, effective_pct, conversion, receive, receive_currency, estimated: true })
}

/// Modo 2: quiero recibir `target` (en la moneda final); ¿cuánto debo cobrar? Devuelve el bruto mínimo exacto al centavo.
pub fn inverse(p: &Profile, target: Decimal, c: Ccy, international: bool, convert: Option<(Ccy, Decimal)>) -> R<Breakdown> {
    if target <= Decimal::ZERO {
        return err("La cantidad deseada debe ser mayor que cero.");
    }
    let v = Decimal::ONE + p.vat_pct / HUNDRED;
    let pct = (p.pct + if international { p.intl_pct } else { Decimal::ZERO }) / HUNDRED;
    let denom = Decimal::ONE - pct * v;
    if denom <= Decimal::ZERO {
        return err("Las tarifas del perfil son de 100% o más.");
    }
    let net_needed = match convert {
        Some((to, rate)) if to != c => {
            let per_unit = money::convert(Decimal::ONE, c, to, rate)? * (Decimal::ONE - p.fx_pct / HUNDRED * v);
            if per_unit <= Decimal::ZERO {
                return err("Tipo de cambio o margen inválidos.");
            }
            target / per_unit
        }
        _ => target,
    };
    let mut gross = ((net_needed + fixed_for(p, c) * v) / denom).round_dp_with_strategy(2, rust_decimal::RoundingStrategy::ToPositiveInfinity);
    let cent = Decimal::new(1, 2);
    // Ajuste fino por redondeos de centavos: el menor bruto que cumple el objetivo.
    for _ in 0..1000 {
        if forward(p, gross, c, international, convert)?.receive >= target {
            break;
        }
        gross += cent;
    }
    for _ in 0..1000 {
        let lower = gross - cent;
        if lower > Decimal::ZERO && forward(p, lower, c, international, convert)?.receive >= target {
            gross = lower;
        } else {
            break;
        }
    }
    forward(p, gross, c, international, convert)
}

#[derive(Debug, Serialize)]
pub struct Split {
    pub deposit: Breakdown,
    pub rest: Breakdown,
    pub single: Breakdown,
    /// Costo extra de cobrar en dos pagos frente a uno solo.
    pub extra_cost: Decimal,
}

/// Modo 3: anticipo + resto frente a un solo pago.
pub fn split(p: &Profile, total: Decimal, c: Ccy, international: bool, deposit_pct: Decimal, convert: Option<(Ccy, Decimal)>) -> R<Split> {
    if deposit_pct <= Decimal::ZERO || deposit_pct >= HUNDRED {
        return err("El anticipo debe estar entre 0 y 100%.");
    }
    let dep = round2(total * deposit_pct / HUNDRED);
    let deposit = forward(p, dep, c, international, convert)?;
    let rest = forward(p, total - dep, c, international, convert)?;
    let single = forward(p, total, c, international, convert)?;
    let extra_cost = single.receive - deposit.receive - rest.receive;
    Ok(Split { deposit, rest, single, extra_cost })
}

#[derive(Debug, Serialize)]
pub struct FxImpact {
    pub amount: Decimal,
    pub from: Ccy,
    pub to: Ccy,
    pub reference_rate: Decimal,
    pub at_reference: Decimal,
    pub applied_rate: Decimal,
    pub at_applied: Decimal,
    pub difference: Decimal,
    pub difference_pct: Decimal,
    pub applied_from: &'static str,
}

/// Modo 5: impacto de convertir con el tipo de PayPal (observado o margen del perfil) frente al de referencia.
pub fn fx_impact(p: &Profile, amount: Decimal, from: Ccy, reference: Decimal, observed: Option<Decimal>) -> R<FxImpact> {
    let to = if from == Ccy::USD { Ccy::MXN } else { Ccy::USD };
    let at_reference = round2(money::convert(amount, from, to, reference)?);
    let (at_applied, applied_from) = match observed {
        Some(r) => (round2(money::convert(amount, from, to, r)?), "observado"),
        None => {
            let v = Decimal::ONE + p.vat_pct / HUNDRED;
            (round2(at_reference * (Decimal::ONE - p.fx_pct / HUNDRED * v)), "perfil")
        }
    };
    let applied_rate = if amount > Decimal::ZERO {
        // Siempre expresado como MXN por USD.
        if from == Ccy::USD { (at_applied / amount).round_dp(4) } else { (amount / at_applied.max(Decimal::new(1, 2))).round_dp(4) }
    } else {
        Decimal::ZERO
    };
    let difference = at_reference - at_applied;
    let difference_pct = if at_reference > Decimal::ZERO { (difference / at_reference * HUNDRED).round_dp(2) } else { Decimal::ZERO };
    Ok(FxImpact { amount, from, to, reference_rate: reference, at_reference, applied_rate, at_applied, difference, difference_pct, applied_from })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;
    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }
    fn mx() -> Profile {
        Profile {
            id: 1,
            name: "PayPal MX".into(),
            method: "paypal".into(),
            pct: d("3.95"),
            fixed_mxn: d("4.00"),
            fixed_usd: d("0.30"),
            intl_pct: d("0.50"),
            fx_pct: d("3.50"),
            vat_pct: d("16"),
            source_url: None,
            source_date: None,
        }
    }

    #[test]
    fn domestic_mxn() {
        let b = forward(&mx(), d("1000"), Ccy::MXN, false, None).unwrap();
        // 39.50 + 4.00 = 43.50; IVA 6.96; neto 949.54
        assert_eq!((b.fee, b.vat, b.net), (d("43.50"), d("6.96"), d("949.54")));
        assert_eq!(b.effective_pct, d("5.05"));
    }

    #[test]
    fn international_usd() {
        let b = forward(&mx(), d("100"), Ccy::USD, true, None).unwrap();
        // 4.45% → 4.45 + 0.30 = 4.75; IVA 0.76; neto 94.49
        assert_eq!((b.fee, b.vat, b.net), (d("4.75"), d("0.76"), d("94.49")));
    }

    #[test]
    fn with_conversion_to_mxn() {
        let b = forward(&mx(), d("100"), Ccy::USD, true, Some((Ccy::MXN, d("20")))).unwrap();
        let c = b.conversion.unwrap();
        // 94.49 * 20 = 1889.80; margen 3.5% = 66.14; IVA 10.58; recibes 1813.08
        assert_eq!((c.at_reference, c.fx_fee, c.fx_vat, c.net), (d("1889.80"), d("66.14"), d("10.58"), d("1813.08")));
        assert_eq!(b.receive_currency, Ccy::MXN);
    }

    #[test]
    fn inverse_is_minimal_and_exact() {
        let p = mx();
        let b = inverse(&p, d("949.54"), Ccy::MXN, false, None).unwrap();
        assert_eq!(b.gross, d("1000.00"));
        for (t, c, intl, conv) in [
            (d("500"), Ccy::USD, true, None),
            (d("1234.56"), Ccy::MXN, false, None),
            (d("3000"), Ccy::USD, true, Some((Ccy::MXN, d("19.5117")))),
            (d("0.01"), Ccy::MXN, false, None),
        ] {
            let b = inverse(&p, t, c, intl, conv).unwrap();
            assert!(b.receive >= t, "{t}: {}", b.receive);
            let lower = forward(&p, b.gross - d("0.01"), c, intl, conv).unwrap();
            assert!(lower.receive < t, "no es mínimo para {t}");
        }
        assert!(inverse(&p, d("0"), Ccy::MXN, false, None).is_err());
    }

    #[test]
    fn split_costs_one_extra_fixed_fee() {
        let s = split(&mx(), d("1000"), Ccy::MXN, false, d("50"), None).unwrap();
        assert_eq!(s.deposit.gross + s.rest.gross, d("1000"));
        // Una comisión fija adicional (4.00) más su IVA (0.64).
        assert_eq!(s.extra_cost, d("4.64"));
        assert!(split(&mx(), d("1000"), Ccy::MXN, false, d("0"), None).is_err());
    }

    #[test]
    fn fx_impact_reference_vs_paypal() {
        let i = fx_impact(&mx(), d("100"), Ccy::USD, d("20"), Some(d("19.10"))).unwrap();
        assert_eq!((i.at_reference, i.at_applied, i.difference), (d("2000.00"), d("1910.00"), d("90.00")));
        assert_eq!(i.difference_pct, d("4.50"));
        let i = fx_impact(&mx(), d("100"), Ccy::USD, d("20"), None).unwrap();
        assert_eq!(i.at_applied, d("1918.80")); // 3.5% + IVA = 4.06%
    }

    #[test]
    fn zero_fee_profile() {
        let mut p = mx();
        p.pct = d("0");
        p.fixed_mxn = d("0");
        let b = forward(&p, d("500"), Ccy::MXN, false, None).unwrap();
        assert_eq!(b.net, d("500"));
    }
}
