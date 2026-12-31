//! A push that a service such as Firebase brings while the app is open, as the notification that is shown for it.

use scion_platform::sdk::push::{self, Notification};

/// What a push service says about how its message is shown.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Shown {
    pub(crate) title: String,
    pub(crate) body: String,
    channel: String,
    /// The service has one of a tag take the place of another.
    pub(crate) tag: String,
    /// The service's own name for the message.
    id: String,
}

impl Shown {
    pub(crate) fn read(text: &str) -> Self {
        let said: serde_json::Value = serde_json::from_str(text).unwrap_or_default();
        let text = |key: &str| said[key].as_str().unwrap_or_default().to_owned();
        Self { title: text("title"), body: text("body"), channel: text("channel"), tag: text("tag"), id: text("id") }
    }

    /// The notification, as Google's own code would have shown it with the app closed. **Two messages are two**: the name
    /// is the server's, the tag's or the service's, and never made of what the message says.
    pub(crate) fn notification(&self, payload: &str) -> Notification {
        let data: serde_json::Map<String, serde_json::Value> = serde_json::from_str(payload).unwrap_or_default();
        let text = |key: &str| data.get(key).and_then(serde_json::Value::as_str).map(str::to_owned);
        let some = |text: &str| (!text.is_empty()).then(|| text.to_owned());
        let id = some(&self.tag).or_else(|| text("nid")).or_else(|| some(&self.id)).unwrap_or_else(|| {
            static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis();
            format!("push-{now}-{}", NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
        });
        let mut shown = Notification::new(id, &self.title, &self.body);
        shown.link = text(push::LINK_KEY);
        shown.channel = some(&self.channel);
        shown.data = data;
        shown.data.remove(push::LINK_KEY);
        shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_messages_are_two_notifications_and_keep_their_channel() {
        let of = |shown: &str, payload: &str| Shown::read(shown).notification(payload);
        // The same length, and nothing that the server calls them by.
        let (one, two) = (
            of(r#"{"title":"A","id":"0:1"}"#, r#"{"order":"41"}"#),
            of(r#"{"title":"A","id":"0:2"}"#, r#"{"order":"42"}"#),
        );
        assert_eq!((one.id.as_str(), two.id.as_str()), ("0:1", "0:2"));
        assert_ne!(of(r#"{"title":"A"}"#, "{}").id, of(r#"{"title":"A"}"#, "{}").id);
        let order = of(r#"{"title":"A","channel":"orders","tag":"order-42","id":"0:3"}"#, r#"{"nid":"n-1","link":"app://orders/42"}"#);
        assert_eq!((order.id.as_str(), order.channel.as_deref(), order.link.as_deref()), ("order-42", Some("orders"), Some("app://orders/42")));
        assert_eq!(of(r#"{"title":"A","id":"0:3"}"#, r#"{"nid":"n-1"}"#).id, "n-1");
        assert!(order.data.contains_key("nid") && !order.data.contains_key("link"));
    }
}
