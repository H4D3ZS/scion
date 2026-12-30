//! Stripe's hosted page, for goods and services that are used outside the app. Digital goods in an app are sold through
//! the two stores.

use ring::hmac;
use serde::Deserialize;

use crate::apple::api::escaped;
use crate::{Doubt, Wrong};

/// What is ordered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order<'a> {
    /// The order's id at this server. It is also what keeps Stripe from making two pages for it.
    pub id: &'a str,
    /// What the customer reads on the page.
    pub name: &'a str,
    /// The price in the smallest unit of the currency: cents.
    pub amount: u64,
    /// ISO 4217, in small letters.
    pub currency: &'a str,
    /// Where the page leads afterwards. It is no proof of anything.
    pub return_url: &'a str,
}

/// A request to send with `Authorization: Bearer <secret key>`. **The secret key never leaves the server.**
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormPost {
    /// Where to.
    pub url: &'static str,
    /// `application/x-www-form-urlencoded`.
    pub body: String,
    /// The header `Idempotency-Key`. Sent twice, the same order has one page.
    pub idempotency_key: String,
}

/// The request that makes the page. The answer has its address under `url`.
#[must_use]
pub fn checkout(order: &Order<'_>) -> FormPost {
    let fields = [
        ("mode", "payment".to_owned()),
        ("client_reference_id", order.id.to_owned()),
        ("success_url", order.return_url.to_owned()),
        ("cancel_url", order.return_url.to_owned()),
        ("line_items[0][quantity]", "1".to_owned()),
        ("line_items[0][price_data][currency]", order.currency.to_owned()),
        ("line_items[0][price_data][unit_amount]", order.amount.to_string()),
        ("line_items[0][price_data][product_data][name]", order.name.to_owned()),
    ];
    let body: Vec<String> = fields.iter().map(|(name, value)| format!("{}={}", escaped(name), escaped(value))).collect();
    FormPost { url: "https://api.stripe.com/v1/checkout/sessions", body: body.join("&"), idempotency_key: format!("order-{}", order.id) }
}

/// What Stripe says by itself.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Event {
    /// Its number. The same one arrives more than once.
    pub id: String,
    /// Such as `checkout.session.completed`.
    #[serde(rename = "type")]
    pub kind: String,
    data: EventData,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
struct EventData {
    object: Session,
}

/// The page it is about, less what nobody here needs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
struct Session {
    client_reference_id: Option<String>,
    payment_status: Option<String>,
    amount_total: Option<u64>,
    currency: Option<String>,
}

/// What an event says about an order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum About {
    /// The money is there. **Compare the amount and the currency with the order** before anything is sent.
    Paid {
        /// The order.
        order: String,
        /// In the smallest unit.
        amount: u64,
        /// In small letters.
        currency: String,
    },
    /// It will not come.
    GivenUp {
        /// The order.
        order: String,
    },
    /// Something else, also a page that was completed with a way to pay that takes days.
    Nothing,
}

impl Event {
    /// What it says about an order.
    #[must_use]
    pub fn about(&self) -> About {
        let session = &self.data.object;
        let Some(order) = session.client_reference_id.clone() else { return About::Nothing };
        match (self.kind.as_str(), session.payment_status.as_deref()) {
            ("checkout.session.completed" | "checkout.session.async_payment_succeeded", Some("paid")) => {
                match (session.amount_total, session.currency.clone()) {
                    (Some(amount), Some(currency)) => About::Paid { order, amount, currency },
                    _ => About::Nothing,
                }
            }
            ("checkout.session.expired" | "checkout.session.async_payment_failed", _) => About::GivenUp { order },
            _ => About::Nothing,
        }
    }
}

/// Five minutes, as Stripe's own libraries have it.
const TOLERANCE_S: u64 = 300;

/// Checks the body of a webhook, byte for byte as it arrived, with the header `Stripe-Signature` and the endpoint's
/// secret, and reads it.
///
/// # Errors
/// When the signature does not fit, or was made more than five minutes ago: then somebody sends an old one again. Also with an
/// empty secret, which anybody can sign with: a variable of the server was not set.
pub fn webhook(body: &str, header: &str, secret: &str, now_ms: u64) -> Result<Event, Doubt> {
    if secret.trim().is_empty() {
        return Err(Wrong::Form("the secret of the webhook is empty").into());
    }
    let mut at = None;
    let mut signatures = Vec::new();
    for part in header.split(',') {
        match part.trim().split_once('=') {
            Some(("t", value)) => at = value.parse::<u64>().ok(),
            // While a secret is replaced there are two.
            Some(("v1", value)) => signatures.extend(hex(value)),
            _ => {}
        }
    }
    let at = at.ok_or(Doubt::Failed(Wrong::Form("the header does not say when")))?;
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
    let signed = format!("{at}.{body}");
    if !signatures.iter().any(|signature| hmac::verify(&key, signed.as_bytes(), signature).is_ok()) {
        return Err(Wrong::Signature.into());
    }
    if (now_ms / 1000).abs_diff(at) > TOLERANCE_S {
        return Err(Wrong::Form("it was signed too long ago").into());
    }
    serde_json::from_str(body).map_err(|_| Wrong::Form("that is no event").into())
}

fn hex(text: &str) -> Option<Vec<u8>> {
    let digits: Vec<u32> = text.chars().map(|c| c.to_digit(16)).collect::<Option<_>>()?;
    digits.len().is_multiple_of(2).then(|| digits.chunks(2).filter_map(|pair| u8::try_from(pair[0] << 4 | pair[1]).ok()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_798_600_000_000;

    fn sign(body: &str, secret: &str, at: u64) -> String {
        let tag = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes()), format!("{at}.{body}").as_bytes());
        format!("t={at},v1={},v0=00", tag.as_ref().iter().map(|b| format!("{b:02x}")).collect::<String>())
    }

    fn body(kind: &str, status: &str) -> String {
        format!(r#"{{"id":"evt_1","type":"{kind}","data":{{"object":{{"client_reference_id":"1042","payment_status":"{status}","amount_total":4990,"currency":"eur"}}}}}}"#)
    }

    #[test]
    fn stripe_is_believed_and_nobody_else() {
        let paid = body("checkout.session.completed", "paid");
        let header = sign(&paid, "secret", NOW / 1000);
        assert_eq!(webhook(&paid, &header, "secret", NOW).unwrap().about(), About::Paid { order: "1042".into(), amount: 4990, currency: "eur".into() });
        assert_eq!(webhook(&paid.replace("4990", "1"), &header, "secret", NOW), Err(Doubt::Failed(Wrong::Signature)));
        assert_eq!(webhook(&paid, &header, "another", NOW), Err(Doubt::Failed(Wrong::Signature)));
        assert!(webhook(&paid, &header, "secret", NOW + 301_000).is_err(), "sent again later");
        assert!(webhook(&paid, &sign(&paid, "", NOW / 1000), "", NOW).is_err(), "a secret that nobody set");
        for header in ["", "t=1", "v1=00", "t=x,v1=zz"] {
            assert!(webhook(&paid, header, "secret", NOW).is_err(), "{header}");
        }
    }

    #[test]
    fn a_page_that_was_completed_is_not_always_paid() {
        let about = |kind, status| serde_json::from_str::<Event>(&body(kind, status)).unwrap().about();
        assert_eq!(about("checkout.session.completed", "unpaid"), About::Nothing, "a bank transfer takes days");
        assert!(matches!(about("checkout.session.async_payment_succeeded", "paid"), About::Paid { .. }));
        assert_eq!(about("checkout.session.expired", "unpaid"), About::GivenUp { order: "1042".into() });
        assert_eq!(about("customer.created", "paid"), About::Nothing);
    }

    #[test]
    fn one_order_has_one_page() {
        let order = Order { id: "1042", name: "Tee & Kekse", amount: 4990, currency: "eur", return_url: "https://shop.example/back?order=1042" };
        let post = checkout(&order);
        assert_eq!(post, checkout(&order));
        assert_eq!(post.idempotency_key, "order-1042");
        assert!(post.body.contains("Tee%20%26%20Kekse") && post.body.contains("line_items%5B0%5D%5Bprice_data%5D%5Bunit_amount%5D=4990"), "{}", post.body);
    }
}
