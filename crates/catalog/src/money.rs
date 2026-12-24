//! Money and the currency it is written in.

use std::fmt;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// An amount of money in whole minor units of the directory's currency.
///
/// A price is unsigned: a refund or a discount is not a price, and a signed quantity would make every
/// sum a signed quantity for no reason. How many minor units make one unit is the currency's, not the
/// amount's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Money(u64);

impl Money {
    /// The smallest price: free, which a person rarely types but an import often carries.
    pub const ZERO: Self = Self(0);

    /// Creates an amount from whole minor units.
    pub const fn from_minor(minor: u64) -> Self {
        Self(minor)
    }

    /// The amount in whole minor units.
    pub const fn minor(self) -> u64 {
        self.0
    }
}

impl fmt::Display for Money {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

/// How many minor units make one unit of `code`, in the shape of `Currency::new`.
///
/// The list holds the currencies a workshop in our market writes prices in, with the scale ISO 4217
/// gives them; anything else is refused by `Currency` as a code we cannot print. A price list that
/// names a currency outside this list is a decision, not a default: add it here with its scale.
pub(crate) fn currency_scale(code: &str) -> u32 {
    match code {
        // Two minor units in one unit.
        "EUR" | "USD" | "RUB" | "BYN" | "KZT" | "UAH" | "CHF" | "GBP" | "PLN" | "TRY" | "CNY" => 100,
        // A currency whose minor unit is the unit itself.
        "JPY" | "KRW" => 1,
        // Anything else: one, so `Currency::new` refuses the code only when it is not ISO-shaped, and
        // a card prints the amount as the file wrote it.
        _ => 1,
    }
}

/// Why a currency or a minor scale was refused.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum CurrencyError {
    /// The code is not three upper-case ASCII letters.
    #[error("`{code}` is not an ISO 4217 code: three upper-case letters, for example `EUR`")]
    Code {
        /// The code that was refused.
        code: String,
    },
    /// The scale is zero or larger than one unit's minor units may be.
    #[error("{scale} is not a usable minor scale; one to {} units", Currency::MAX_MINOR_SCALE)]
    MinorScale {
        /// The scale that was refused.
        scale: u32,
    },
}

/// The currency a directory's prices are in.
///
/// The major part of the unit is not ours to guess: a currency names its code and how many minor
/// units make one unit, so a reader prints `12345` as `123.45` without a table of currencies.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "CurrencyWire")]
pub struct Currency {
    code: String,
    minor_scale: u32,
}

#[derive(Deserialize)]
struct CurrencyWire {
    code: String,
    minor_scale: u32,
}

impl Currency {
    /// Largest accepted number of minor units in one unit.
    pub const MAX_MINOR_SCALE: u32 = 10_000;

    /// Creates a validated currency.
    ///
    /// The code is the three upper-case letters of ISO 4217; the scale is how many minor units make
    /// one unit, so a currency without minor units uses `1`.
    pub fn new(code: impl Into<String>, minor_scale: u32) -> Result<Self, CurrencyError> {
        let code = code.into();
        if code.len() != 3 || !code.bytes().all(|byte| byte.is_ascii_uppercase()) {
            return Err(CurrencyError::Code { code });
        }
        if minor_scale == 0 || minor_scale > Self::MAX_MINOR_SCALE {
            return Err(CurrencyError::MinorScale { scale: minor_scale });
        }
        Ok(Self { code, minor_scale })
    }

    /// Builds a currency from its ISO 4217 code, using the catalog's own minor-scale table.
    ///
    /// This is the one way a person's typed code becomes a [`Currency`] outside the wire reader:
    /// a code the table does not know still gets scale 1 and is refused only when it is not
    /// ISO-shaped, matching the loader's rule.
    pub fn for_code(code: &str) -> Result<Self, CurrencyError> {
        Self::new(code, currency_scale(code))
    }

    /// The ISO 4217 code, three upper-case letters.
    pub fn code(&self) -> &str {
        &self.code
    }

    /// How many minor units make one unit.
    pub const fn minor_scale(&self) -> u32 {
        self.minor_scale
    }

    /// How many decimal places one unit is written with, for a currency whose scale is a finite
    /// decimal (every ISO 4217 currency: 100 -> two, 1 -> none).
    pub fn decimals(&self) -> usize {
        decimal_places(self.minor_scale).map_or(0, |places| places as usize)
    }

    /// The amount as a person reads it in whole units, using this currency's minor scale.
    ///
    /// `1234.50` for 123450 minor units of a scale-100 currency, `1234` for 1234 yen (scale 1).
    /// The code stays outside: a field or a cell places it beside the number.
    pub fn format_money(&self, amount: Money) -> String {
        let Some(decimals) = decimal_places(self.minor_scale) else {
            return amount.to_string();
        };
        let unit = 10u128.saturating_pow(decimals);
        let scale = u128::from(self.minor_scale);
        let Some(factor) = unit.checked_div(scale) else {
            return amount.to_string();
        };
        let Some(scaled) = u128::from(amount.minor()).checked_mul(factor) else {
            return amount.to_string();
        };
        let whole = scaled / unit;
        let fraction = scaled % unit;
        if decimals == 0 {
            format!("{whole}")
        } else {
            format!("{whole}.{fraction:0width$}", width = decimals as usize)
        }
    }

    /// Reads an amount in whole units as this currency's minor units, losslessly.
    ///
    /// More decimal places than the currency carries are refused rather than rounded, and a sign or
    /// a non-number is a sentence. `1234.5` and `1234.50` both answer 123450 for a scale-100
    /// currency; `1234` answers 1234 for a scale-1 currency.
    pub fn parse_money(&self, text: &str) -> Result<Money, String> {
        let text = text.trim();
        if text.is_empty() {
            return Err("a price needs a number".to_owned());
        }
        let (whole_text, fraction_text) = match text.split_once('.') {
            Some((whole, fraction)) => {
                if fraction.contains('.') {
                    return Err(format!("`{text}` is not a price"));
                }
                (whole, fraction)
            }
            None => (text, ""),
        };
        let digits = |part: &str| part.bytes().all(|byte| byte.is_ascii_digit());
        if !digits(whole_text) || !digits(fraction_text) || (whole_text.is_empty() && fraction_text.is_empty()) {
            return Err(format!("`{text}` is not a price"));
        }
        if fraction_text.len() > 18 {
            return Err(format!("`{text}` has more decimal places than {} allows", self.code));
        }
        let whole = if whole_text.is_empty() {
            0u128
        } else {
            whole_text.parse::<u128>().map_err(|_| format!("`{text}` is too large for a price"))?
        };
        let scale = u128::from(self.minor_scale);
        let denominator = 10u128
            .checked_pow(fraction_text.len() as u32)
            .ok_or_else(|| format!("`{text}` has too many decimal places"))?;
        let fraction = if fraction_text.is_empty() {
            0u128
        } else {
            fraction_text.parse::<u128>().map_err(|_| format!("`{text}` is not a price"))?
        };
        let scaled = fraction.checked_mul(scale).ok_or_else(|| format!("`{text}` is too large for a price"))?;
        if scaled % denominator != 0 {
            return Err(format!("`{text}` has more decimal places than {} allows", self.code));
        }
        let minor = whole
            .checked_mul(scale)
            .and_then(|amount| amount.checked_add(scaled / denominator))
            .and_then(|amount| u64::try_from(amount).ok())
            .ok_or_else(|| format!("`{text}` is too large for a price"))?;
        Ok(Money::from_minor(minor))
    }

    /// The amount in whole units as a floating number for a scrubbing field, using the minor scale.
    pub fn major(&self, amount: Money) -> f64 {
        amount.minor() as f64 / f64::from(self.minor_scale)
    }

    /// The minor amount of a scrubbed whole-unit number, rounded to the smallest minor unit.
    ///
    /// Returns `None` for a negative, non-finite or out-of-range number, so a hostile typed value
    /// is a refusal and never saturates to a price.
    pub fn minor_from_major(&self, major: f64) -> Option<Money> {
        if !major.is_finite() || major < 0.0 {
            return None;
        }
        let scaled = (major * f64::from(self.minor_scale)).round();
        if !scaled.is_finite() || scaled < 0.0 || scaled >= 18_446_744_073_709_551_616.0 {
            return None;
        }
        Some(Money::from_minor(scaled as u64))
    }
}

/// The decimal places a finite-decimal minor scale names, or `None` for a non-decimal scale.
fn decimal_places(scale: u32) -> Option<u32> {
    let mut rest = scale.max(1);
    let mut twos = 0u32;
    let mut fives = 0u32;
    while rest.is_multiple_of(2) {
        rest /= 2;
        twos = twos.saturating_add(1);
    }
    while rest.is_multiple_of(5) {
        rest /= 5;
        fives = fives.saturating_add(1);
    }
    (rest == 1).then_some(twos.max(fives))
}

impl TryFrom<CurrencyWire> for Currency {
    type Error = CurrencyError;

    fn try_from(wire: CurrencyWire) -> Result<Self, Self::Error> {
        Self::new(wire.code, wire.minor_scale)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    #[test]
    fn a_currency_code_can_be_built_with_the_scale_table() {
        let euro = Currency::for_code("EUR").expect("a known currency");
        assert_eq!((euro.code(), euro.minor_scale()), ("EUR", 100));
        let yen = Currency::for_code("JPY").expect("a zero-decimal currency");
        assert_eq!(yen.minor_scale(), 1);
        assert!(Currency::for_code("eur").is_err(), "lower-case is refused, not folded");
    }

    #[test]
    fn a_currency_names_its_code_and_its_scale() {
        let euro = Currency::new("EUR", 100).expect("a currency");
        assert_eq!((euro.code(), euro.minor_scale()), ("EUR", 100));
        assert_eq!(Money::from_minor(12_345).minor(), 12_345);
        assert!(
            serde_json::from_str::<Currency>("{\"code\":\"eur\",\"minor_scale\":100}").is_err(),
            "a lower-case code is refused, not folded"
        );
        assert!(Currency::new("EURO", 100).is_err());
        assert!(Currency::new("EUR", 0).is_err());
    }

    #[test]
    fn money_is_printed_and_parsed_in_the_currency_major_units_losslessly() {
        let rub = Currency::new("RUB", 100).expect("a currency");
        assert_eq!(rub.decimals(), 2);
        assert_eq!(rub.format_money(Money::from_minor(123_450)), "1234.50");
        assert_eq!(rub.format_money(Money::from_minor(1)), "0.01");
        assert_eq!(rub.format_money(Money::ZERO), "0.00");
        assert_eq!(rub.parse_money("1234.50").expect("a price"), Money::from_minor(123_450));
        assert_eq!(rub.parse_money("1234.5").expect("a price"), Money::from_minor(123_450));
        assert_eq!(rub.parse_money("1234").expect("a price"), Money::from_minor(123_400));
        assert!(rub.parse_money("1234.505").is_err(), "more decimals than kopecks are refused, not rounded");
        assert!(rub.parse_money("-1").is_err(), "a negative price is refused");
        assert!(rub.parse_money("abc").is_err());

        let yen = Currency::new("JPY", 1).expect("a currency");
        assert_eq!(yen.decimals(), 0);
        assert_eq!(yen.format_money(Money::from_minor(1234)), "1234");
        assert_eq!(yen.parse_money("1234").expect("a price"), Money::from_minor(1234));
        assert!(yen.parse_money("1234.5").is_err(), "a yen has no minor units to hold a half");

        for minor in [0u64, 1, 99, 100, 123_450, 9_999_999_999] {
            let amount = Money::from_minor(minor);
            let text = rub.format_money(amount);
            assert_eq!(rub.parse_money(&text).expect("round trip"), amount, "{text}");
            assert_eq!(rub.minor_from_major(rub.major(amount)), Some(amount), "{text}");
        }
        assert!(rub.minor_from_major(-1.0).is_none());
        assert!(rub.minor_from_major(f64::NAN).is_none());
    }
}
