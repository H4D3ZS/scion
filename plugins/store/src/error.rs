//! Why something did not happen, in one of five states. With `Ok` they are the six there are.

use scion_core::Failure;
use scion_plugin::{NativeFailure, Outcome};
use scion_store_contract::claim::Refusal;

/// What happened, for code. Each one has exactly one state, so the two cannot disagree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    /// The customer closed the sheet. An answer, not an error: show nothing.
    Cancelled,
    /// The customer, a parent or a bank has to act. It comes later as an event, **or never**: Apple says nothing
    /// when a parent declines. Say that it waits, and leave the button usable.
    Waiting,
    /// It may have reached the store, and no answer came. **Never repeat it by yourself.**
    NoAnswer,
    /// The store said a word this version does not know.
    UnknownAnswer(String),
    /// The signature is not right, or not for this device. Nothing is granted and nothing is finished.
    Verification(String),
    /// It is not this account's, or the app's server does not believe it.
    Refused(Refusal),
    /// Screen Time, or a managed device. Hide the store.
    PaymentsRestricted,
    /// Not cleared for sale, not in this country, or not set up in the store's console.
    NotForSale,
    /// The build lacks a permission of the store.
    NotEntitled,
    /// The customer has it already.
    AlreadyOwned,
    /// This build has no native half for the store.
    AdapterMissing,
    /// There is no screen to show the sheet on.
    NoScreen,
    /// There is no connection, and nothing was sent.
    Offline,
    /// The store's own app is missing, too old or signed out.
    StoreUnavailable,
    /// The subscription has several offers and the order names none. Scion does not choose a price for anybody.
    ChooseOffer,
    /// A sheet is open already.
    Busy,
    /// Another plan for the same thing runs at Play. Buying a second product would leave both of them running, and both are
    /// paid: use [`Store::change_plan`](crate::Store::change_plan).
    PlanRuns,
    /// `[store.products]` in `scion.toml` does not have it.
    NotInCatalog,
    /// The store has no such purchase.
    NotFound,
    /// The store took the request and said no, with its own code.
    Rejected(String),
    /// What was bought could not be written down, so it was not finished. It comes again.
    NotStored,
    /// This store, system or platform does not have it.
    Unsupported,
    /// Nobody scripted an answer in the fake store. **It never passes.**
    Unscripted,
    /// Another end that the bridge reported.
    Other(Outcome, String),
}

/// Why something did not happen, and what to tell a developer about it.
///
/// It is not `Display`, as [`NativeFailure`] is not: an error type that takes anything printable would keep the
/// text and lose the state, and a purchase that nobody answered would arrive as one that failed. `?` into
/// [`Failure`] keeps the state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreError {
    /// What happened, for code.
    pub why: Why,
    /// What happened, for a log.
    pub text: String,
}

impl StoreError {
    /// An error with its text.
    #[must_use]
    pub fn new(why: Why, text: impl Into<String>) -> Self {
        Self { why, text: text.into() }
    }

    /// Which of the five states it is.
    #[must_use]
    pub const fn outcome(&self) -> Outcome {
        match self.why {
            Why::Verification(_) | Why::Refused(_) | Why::NotFound | Why::Rejected(_) | Why::NotStored => Outcome::Failed,
            Why::Unsupported => Outcome::Unsupported,
            Why::Cancelled | Why::ChooseOffer | Why::Busy | Why::PlanRuns | Why::NotInCatalog | Why::Unscripted => Outcome::NotExecuted,
            Why::PaymentsRestricted
            | Why::NotForSale
            | Why::NotEntitled
            | Why::AlreadyOwned
            | Why::AdapterMissing
            | Why::NoScreen
            | Why::Offline
            | Why::StoreUnavailable => Outcome::Blocked,
            Why::Waiting | Why::NoAnswer | Why::UnknownAnswer(_) => Outcome::Inconclusive,
            Why::Other(outcome, _) => outcome,
        }
    }

    /// Whether money may have moved although nothing came back.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        matches!(self.outcome(), Outcome::Inconclusive)
    }
}

/// The codes the adapters use. The Swift and the Java have the same words.
impl From<NativeFailure> for StoreError {
    fn from(failure: NativeFailure) -> Self {
        let NativeFailure { outcome, code, message } = failure;
        let why = match (outcome, code.as_str()) {
            (Outcome::NotExecuted, "user_cancelled") => Why::Cancelled,
            (Outcome::NotExecuted, "choose_offer") => Why::ChooseOffer,
            (Outcome::NotExecuted, "busy") => Why::Busy,
            (Outcome::Inconclusive, "awaiting_action") => Why::Waiting,
            (Outcome::Inconclusive, "unknown_case") => Why::UnknownAnswer(message.clone()),
            // A call that was cut short, a deadline, an answer nobody can read: all of them may have bought.
            (Outcome::Inconclusive, _) => Why::NoAnswer,
            (Outcome::Failed, "verification") => Why::Verification(message.clone()),
            (Outcome::Failed, "not_found") => Why::NotFound,
            (Outcome::Failed, _) => Why::Rejected(code.clone()),
            (Outcome::Blocked, "payments_restricted") => Why::PaymentsRestricted,
            (Outcome::Blocked, "not_for_sale") => Why::NotForSale,
            (Outcome::Blocked, "not_entitled") => Why::NotEntitled,
            (Outcome::Blocked, "already_owned") => Why::AlreadyOwned,
            (Outcome::Blocked, "adapter_missing" | "adapter_broken" | "no_host") => Why::AdapterMissing,
            (Outcome::Blocked, "no_activity" | "no_screen") => Why::NoScreen,
            (Outcome::Blocked, "offline") => Why::Offline,
            (Outcome::Blocked, "store_unavailable") => Why::StoreUnavailable,
            (Outcome::Unsupported, _) => Why::Unsupported,
            (outcome, _) => Why::Other(outcome, code.clone()),
        };
        Self::new(why, format!("{code}: {message}"))
    }
}

/// With the state it has. [`Failure::may_retry`] is false for everything that may have bought something.
impl From<StoreError> for Failure {
    fn from(error: StoreError) -> Self {
        match error.outcome() {
            Outcome::Failed => Self::Failed(error.text),
            Outcome::Unsupported => Self::Unsupported(error.text),
            Outcome::NotExecuted => Self::NotExecuted(error.text),
            Outcome::Blocked => Self::Blocked(error.text),
            Outcome::Inconclusive => Self::Inconclusive(error.text),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_that_was_lost_is_never_one_that_failed() {
        for code in ["no_answer", "deadline", "stopped", "unreadable_reply", "awaiting_action", "unknown_case"] {
            let error = StoreError::from(NativeFailure::new(Outcome::Inconclusive, code, "x"));
            assert!(error.is_open(), "{code}");
            assert!(!Failure::from(error).may_retry(), "{code}");
        }
        for outcome in [Outcome::Failed, Outcome::Unsupported, Outcome::NotExecuted, Outcome::Blocked, Outcome::Inconclusive] {
            let error = StoreError::from(NativeFailure::new(outcome, "a_word_nobody_knows", "x"));
            assert_eq!(error.outcome(), outcome, "the state survives a code that is not known");
        }
    }
}
