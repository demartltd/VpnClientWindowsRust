//! Pay catalog / checkout — parity C# `PayApi` / `CheckoutIntent`.

use std::sync::{Mutex, OnceLock};

use serde_json::{Map, Value};

use crate::http::{self, ApiError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckoutIntent {
    Buy,
    Renew,
    UpgradeTraffic,
}

impl CheckoutIntent {
    pub fn default_tier(self, current: Option<&str>) -> &'static str {
        let t = current.unwrap_or("free").to_ascii_lowercase();
        match self {
            Self::Buy => "plus",
            Self::Renew => {
                if t == "vip" {
                    "vip"
                } else if t == "plus" {
                    "plus"
                } else {
                    "plus"
                }
            }
            Self::UpgradeTraffic => match t.as_str() {
                "vip" | "dev" => "vip",
                "plus" | "tester" => "vip",
                _ => "plus",
            },
        }
    }
}

#[derive(Debug, Clone)]
pub struct PayPeriodPrices {
    pub rub: String,
    pub eur: String,
}

impl PayPeriodPrices {
    pub fn amount(&self, currency: &str) -> &str {
        if currency.eq_ignore_ascii_case("EUR") {
            &self.eur
        } else {
            &self.rub
        }
    }
}

#[derive(Debug, Clone)]
pub struct PayPeriodOption {
    pub period: String,
    pub days: i32,
    pub prices: PayPeriodPrices,
}

#[derive(Debug, Clone)]
pub struct PayTierOption {
    pub tier: String,
    pub periods: Vec<PayPeriodOption>,
}

#[derive(Debug, Clone, Default)]
pub struct PayCatalog {
    pub tiers: Vec<PayTierOption>,
}

impl PayCatalog {
    pub fn price(&self, tier: &str, period: &str, currency: &str) -> Option<&str> {
        self.tiers
            .iter()
            .find(|t| t.tier.eq_ignore_ascii_case(tier))?
            .periods
            .iter()
            .find(|p| p.period.eq_ignore_ascii_case(period))
            .map(|p| p.prices.amount(currency))
    }
}

#[derive(Debug, Clone)]
pub struct PayCheckout {
    pub order_id: String,
    pub pay_url: String,
    pub amount: String,
    pub currency: String,
    pub discount_percent: Option<i32>,
}

static CACHE: Mutex<Option<PayCatalog>> = Mutex::new(None);
static IN_FLIGHT: Mutex<bool> = Mutex::new(false);
static WARM_ONCE: OnceLock<()> = OnceLock::new();

pub fn cached_plans() -> Option<PayCatalog> {
    crate::sync_util::lock_recover(&CACHE).clone()
}

pub fn warm_plans() {
    if WARM_ONCE.set(()).is_err() {
        return;
    }
    let _ = fetch_plans();
}

pub fn fetch_plans() -> Result<PayCatalog, ApiError> {
    if let Some(hit) = cached_plans() {
        return Ok(hit);
    }
    let do_fetch = {
        let mut flying = crate::sync_util::lock_recover(&IN_FLIGHT);
        if *flying {
            false
        } else {
            *flying = true;
            true
        }
    };
    if !do_fetch {
        for _ in 0..40 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            if let Some(hit) = cached_plans() {
                return Ok(hit);
            }
            if !*crate::sync_util::lock_recover(&IN_FLIGHT) {
                break;
            }
        }
        return cached_plans().ok_or_else(ApiError::generic);
    }
    let result = (|| {
        let json = http::get_json(&http::url(http::vpn_base(), "/vpn/pay/plans"), None)?;
        let catalog = parse_catalog(&json);
        if !catalog.tiers.is_empty() {
            *crate::sync_util::lock_recover(&CACHE) = Some(catalog.clone());
        }
        Ok(catalog)
    })();
    *crate::sync_util::lock_recover(&IN_FLIGHT) = false;
    if let Some(hit) = cached_plans() {
        return Ok(hit);
    }
    result
}

pub fn create(
    user_id: &str,
    login_at: &str,
    tier: &str,
    period: &str,
    currency: &str,
    code: Option<&str>,
) -> Result<PayCheckout, ApiError> {
    let mut body = http::session_body(user_id, login_at);
    if let Some(obj) = body.as_object_mut() {
        obj.insert("tier".into(), Value::String(tier.into()));
        obj.insert("period".into(), Value::String(period.into()));
        obj.insert(
            "currency".into(),
            Value::String(currency.to_ascii_uppercase()),
        );
        if let Some(c) = code.map(str::trim).filter(|s| !s.is_empty()) {
            obj.insert("code".into(), Value::String(c.to_string()));
        }
    }
    let json = http::post_json(&http::url(http::vpn_base(), "/vpn/pay/create"), &body)?;
    parse_checkout(&json).ok_or_else(|| ApiError {
        message: "invalid_checkout".into(),
        status: 502,
        hint: None,
        retry_after: None,
    })
}

pub fn parse_catalog(json: &Map<String, Value>) -> PayCatalog {
    let mut tiers = Vec::new();
    let Some(Value::Array(rows)) = json.get("plans") else {
        return PayCatalog { tiers };
    };
    for row in rows {
        let Value::Object(row) = row else { continue };
        let Some(tier) = http::opt_str(row, "tier") else {
            continue;
        };
        let mut periods = Vec::new();
        if let Some(Value::Array(arr)) = row.get("periods") {
            for p in arr {
                let Value::Object(p) = p else { continue };
                let Some(period) = http::opt_str(p, "period") else {
                    continue;
                };
                let prices = match p.get("prices") {
                    Some(Value::Object(pr)) => pr,
                    _ => continue,
                };
                let days = http::opt_i32(p, "days").unwrap_or(0).max(0);
                periods.push(PayPeriodOption {
                    period,
                    days,
                    prices: PayPeriodPrices {
                        rub: string_price(prices.get("RUB")),
                        eur: string_price(prices.get("EUR")),
                    },
                });
            }
        }
        tiers.push(PayTierOption { tier, periods });
    }
    PayCatalog { tiers }
}

pub fn parse_checkout(json: &Map<String, Value>) -> Option<PayCheckout> {
    let order_id = http::opt_str(json, "orderId")?;
    let pay_url = http::opt_str(json, "payUrl")?;
    let discount = http::opt_i32(json, "discountPercent").filter(|&d| d >= 0);
    Some(PayCheckout {
        order_id,
        pay_url,
        amount: string_price(json.get("amount")),
        currency: http::opt_str(json, "currency")
            .unwrap_or_else(|| "RUB".into())
            .to_ascii_uppercase(),
        discount_percent: discount,
    })
}

/// RUB whole rubles; EUR tenths (site parity). Banker's round = C#/Kotlin.
pub fn format_price(amount: &str, currency: &str) -> String {
    let n: f64 = amount.parse().unwrap_or(0.0);
    if currency.eq_ignore_ascii_case("EUR") {
        let rounded = (n * 10.0).round_ties_even() / 10.0;
        if (rounded - rounded.round_ties_even()).abs() < 0.0001 {
            format!("€{}", rounded.round_ties_even() as i64)
        } else {
            format!("€{rounded:.1}")
        }
    } else {
        format!("{} ₽", n.round_ties_even() as i64)
    }
}

pub fn discounted_display(major: &str, percent: i32, currency: &str) -> String {
    let n: f64 = major.parse().unwrap_or(0.0);
    let p = percent.clamp(0, 100) as f64;
    let raw = n * (100.0 - p) / 100.0;
    let amount = if currency.eq_ignore_ascii_case("EUR") {
        format!("{:.2}", ((raw * 10.0).round_ties_even() / 10.0).max(1.0))
    } else {
        format!("{}", (raw.round_ties_even() as i64).max(30))
    };
    format_price(&amount, currency)
}

fn string_price(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => "0.00".into(),
        Some(Value::Number(n)) => format!("{:.2}", n.as_f64().unwrap_or(0.0)),
        Some(Value::String(s)) => {
            let t = s.trim();
            if t.is_empty() {
                "0.00".into()
            } else {
                t.to_string()
            }
        }
        Some(other) => {
            let s = other.to_string().trim_matches('"').to_string();
            if s.is_empty() {
                "0.00".into()
            } else {
                s
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::parse_object;

    #[test]
    fn parse_catalog_reads_tiers() {
        let json = parse_object(
            r#"{
              "plans": [
                {"tier":"plus","periods":[
                  {"period":"month","days":30,"prices":{"RUB":"199.00","EUR":"4.00"}},
                  {"period":"year","days":365,"prices":{"RUB":"1599.00","EUR":"32.00"}}
                ]},
                {"tier":"vip","periods":[
                  {"period":"month","days":30,"prices":{"RUB":"399.00","EUR":"8.00"}}
                ]}
              ]
            }"#,
        );
        let c = parse_catalog(&json);
        assert_eq!(c.tiers.len(), 2);
        assert_eq!(c.price("plus", "month", "RUB"), Some("199.00"));
        assert_eq!(c.price("vip", "month", "EUR"), Some("8.00"));
        assert!(c.price("free", "month", "RUB").is_none());
    }

    #[test]
    fn parse_checkout_fields() {
        let json = parse_object(
            r#"{"orderId":"ord_1","payUrl":"https://rollypay.io/pay/abc","amount":"199.00","currency":"RUB","discountPercent":10}"#,
        );
        let c = parse_checkout(&json).unwrap();
        assert_eq!(c.order_id, "ord_1");
        assert_eq!(c.pay_url, "https://rollypay.io/pay/abc");
        assert_eq!(c.amount, "199.00");
        assert_eq!(c.currency, "RUB");
        assert_eq!(c.discount_percent, Some(10));
        assert!(parse_checkout(&parse_object(r#"{"orderId":"ord_1","amount":"1.00"}"#)).is_none());
    }

    #[test]
    fn format_and_discount() {
        assert_eq!(format_price("199.00", "RUB"), "199 ₽");
        assert_eq!(format_price("4.00", "EUR"), "€4");
        assert_eq!(format_price("1.50", "EUR"), "€1.5");
        assert_eq!(discounted_display("199.00", 10, "RUB"), "179 ₽");
        assert_eq!(discounted_display("4.00", 10, "EUR"), "€3.6");
        // 150 × 5% → 142.5 → banker's even → 142 (C# Math.Round / Kotlin)
        assert_eq!(discounted_display("150.00", 5, "RUB"), "142 ₽");
    }

    #[test]
    fn default_tier() {
        assert_eq!(CheckoutIntent::Buy.default_tier(Some("free")), "plus");
        assert_eq!(CheckoutIntent::Renew.default_tier(Some("vip")), "vip");
        assert_eq!(
            CheckoutIntent::UpgradeTraffic.default_tier(Some("plus")),
            "vip"
        );
        assert_eq!(
            CheckoutIntent::UpgradeTraffic.default_tier(Some("free")),
            "plus"
        );
    }
}
