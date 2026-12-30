//! Which phone belongs to whom.
//!
//! [`Devices`] is the rules over a map, which serializes. A server with a database keeps the same rules there: one row
//! for each installation, and a unique key over service, topic and token.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::apns::Environment;

/// Where a phone is reached. Two of them are never the same phone at two owners.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "service")]
pub enum Reached {
    /// Through Apple.
    Apns {
        /// The token, in hexadecimal digits.
        token: String,
        /// Which of the two services.
        environment: Environment,
        /// The bundle ID.
        topic: String,
    },
    /// Through Firebase.
    Fcm {
        /// The installation id or the token.
        id: String,
    },
}

/// Without the token: it is all it takes to write to that phone.
impl std::fmt::Debug for Reached {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Apns { environment, topic, .. } => write!(f, "Apns({topic}, {environment:?})"),
            Self::Fcm { .. } => f.write_str("Fcm"),
        }
    }
}

/// One installation of the app.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    /// Whose it is, from the session of the request and never from its body.
    pub account: String,
    /// Where it is reached.
    pub reached: Reached,
    /// Whether the user lets notifications be shown, as the app said.
    pub shows: bool,
    /// When the app last said so, in milliseconds since 1970 **on the server's clock**.
    pub reported_ms: u64,
}

/// Every installation, by the id the app made for itself at its first launch.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Devices(BTreeMap<String, Device>);

impl Devices {
    /// None yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes what an app reports at each launch. The same report twice changes nothing but the time. An address that
    /// another installation had moves to this one: otherwise the last owner of a phone goes on getting messages on it.
    pub fn report(&mut self, installation: &str, device: Device) {
        self.0.retain(|id, other| id == installation || other.reached != device.reached);
        self.0.insert(installation.to_owned(), device);
    }

    /// Forgets an installation, when its user signs out. Only the `account` it belongs to may.
    pub fn forget(&mut self, installation: &str, account: &str) -> bool {
        let is_theirs = self.0.get(installation).is_some_and(|device| device.account == account);
        is_theirs && self.0.remove(installation).is_some()
    }

    /// Forgets the address that a service called gone, after [`crate::Next::Retire`]. `asked_ms` is when the message was
    /// sent, for a service that does not say since when. `false` if the app has reported it later: it was installed
    /// again.
    pub fn retire(&mut self, reached: &Reached, since_ms: Option<u64>, asked_ms: u64) -> bool {
        let since = since_ms.unwrap_or(asked_ms);
        let before = self.0.len();
        self.0.retain(|_, device| device.reached != *reached || device.reported_ms > since);
        self.0.len() < before
    }

    /// The phones of an account that show an alert.
    pub fn of<'a>(&'a self, account: &'a str) -> impl Iterator<Item = (&'a str, &'a Device)> {
        self.0.iter().filter(move |(_, device)| device.account == account && device.shows).map(|(id, device)| (id.as_str(), device))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(account: &str, token: &str, reported_ms: u64) -> Device {
        let reached = Reached::Apns { token: token.into(), environment: Environment::Production, topic: "com.example.shop".into() };
        Device { account: account.into(), reached, shows: true, reported_ms }
    }

    #[test]
    fn a_phone_that_changed_hands_belongs_to_the_new_owner_alone() {
        let mut devices = Devices::new();
        devices.report("phone-1", device("mia", "0f", 1));
        devices.report("phone-1-again", device("ben", "0f", 2));
        assert_eq!(devices.of("mia").count(), 0);
        assert_eq!(devices.of("ben").map(|(id, _)| id).collect::<Vec<_>>(), ["phone-1-again"]);
        assert!(!devices.forget("phone-1-again", "mia"), "it is not hers any more");
        assert!(devices.forget("phone-1-again", "ben"));
    }

    #[test]
    fn a_late_answer_does_not_take_a_phone_that_reported_since() {
        let mut devices = Devices::new();
        devices.report("phone", device("mia", "0f", 100));
        let gone = device("mia", "0f", 0).reached;
        assert!(!devices.retire(&gone, Some(99), 200), "installed again after Apple learned it was gone");
        assert!(!devices.retire(&gone, None, 99));
        assert!(devices.retire(&gone, Some(100), 200));
        assert_eq!(devices, Devices::new());
    }

    #[test]
    fn a_refusal_is_not_sent_alerts_and_a_token_is_not_logged() {
        let mut devices = Devices::new();
        devices.report("phone", Device { shows: false, ..device("mia", "5ec2e7", 1) });
        assert_eq!(devices.of("mia").count(), 0);
        assert!(!format!("{devices:?}").contains("5ec2e7"));
        let kept = serde_json::to_string(&devices).unwrap();
        assert_eq!(serde_json::from_str::<Devices>(&kept).unwrap(), devices);
    }
}
