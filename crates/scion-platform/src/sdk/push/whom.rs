//! Whom a push is for. A phone changes hands, and a push for the last person can still arrive: the server had sent it, or
//! has not heard of the sign-out. The server names the person in the payload ([`WHOM_KEY`]), the app says who is signed in
//! ([`signed_in`]), and what is for somebody else opens nothing and reaches no handler but [`on_misdirected`].

use std::sync::{Arc, Mutex, PoisonError};

use scion_core::Failure;

use super::kept;

/// The key of a payload that names the person it is for.
pub const WHOM_KEY: &str = "scion_for";

type Hear = Arc<dyn Fn(&str) + Send + Sync>;

struct State {
    /// What was said in this process. Empty is nobody.
    said: Option<String>,
    hear: Option<Hear>,
}

static STATE: Mutex<State> = Mutex::new(State { said: None, hear: None });

fn with_state<T>(f: impl FnOnce(&mut State) -> T) -> T {
    f(&mut STATE.lock().unwrap_or_else(PoisonError::into_inner))
}

/// Who is signed in: empty for nobody, and `None` when the app has never said it, on this phone.
fn who() -> Option<String> {
    with_state(|state| state.said.clone()).or_else(kept::who)
}

/// Says who is signed in, by a name that the server knows and writes into its pushes: an id, and no address, because
/// Apple, Google and the phone's log can see it. Call it after a sign-in and at every start with one, in `on_launch`.
///
/// From then on a push that names somebody else is dropped, and one that names nobody goes through. An app that never
/// calls this gets every push. [`scion_core::signed_out`] forgets the name, and then every named push is for somebody else.
///
/// # Errors
/// [`Failure::Blocked`] when somebody else is signed in: what they left is still there, so call
/// [`scion_core::signed_out`] first. Nothing has changed then. Otherwise when it could not be written down.
pub fn signed_in(name: &str) -> Result<(), Failure> {
    if name.is_empty() {
        return Err(Failure::Failed("nobody has an empty name; for a sign-out there is `signed_out()`".to_owned()));
    }
    if who().is_some_and(|before| !before.is_empty() && before != name) {
        return Err(Failure::Blocked(
            "somebody else is signed in, and what they left is still here: call `signed_out()` first".to_owned(),
        ));
    }
    say(name)
}

fn say(name: &str) -> Result<(), Failure> {
    with_state(|state| state.said = Some(name.to_owned()));
    kept::keep_who(name)
}

/// Host only: writes down what the app said before the host had said where.
pub(super) fn settle() {
    if let Some(name) = with_state(|state| state.said.clone()) {
        let _ = kept::keep_who(&name);
    }
}

/// For a sign-out. An app that never named anybody goes on getting every push.
pub(super) fn nobody() -> Result<(), Failure> {
    if who().is_some() { say("") } else { Ok(()) }
}

/// Registers who hears that a push for somebody else came, with the name of that person and nothing of what it said: the
/// server still thinks that this phone is theirs, and the app can tell it.
pub fn on_misdirected(callback: impl Fn(&str) + Send + Sync + 'static) {
    with_state(|state| state.hear = Some(Arc::new(callback)));
}

/// The name in `payload_json`, if it is that of somebody else.
pub(super) fn somebody_else(payload_json: &str) -> Option<String> {
    // Most payloads name nobody, and are not read twice.
    if !payload_json.contains(WHOM_KEY) {
        return None;
    }
    let payload: serde_json::Value = serde_json::from_str(payload_json).ok()?;
    let named = payload.get(WHOM_KEY)?.as_str().filter(|name| !name.is_empty())?;
    (who()? != named).then(|| named.to_owned())
}

/// Host only: whether a push with this payload is for somebody else.
#[doc(hidden)]
#[must_use]
pub fn is_misdirected(payload_json: &str) -> bool {
    somebody_else(payload_json).is_some()
}

/// Host only: as [`is_misdirected`], and drops it. The app is told, so ask once for each.
#[doc(hidden)]
#[must_use]
pub fn drop_misdirected(payload_json: &str) -> bool {
    let Some(name) = somebody_else(payload_json) else { return false };
    if let Some(hear) = with_state(|state| state.hear.clone()) {
        scion_core::crash::guard_mut("push::on_misdirected", || (), || hear(&name));
    }
    true
}

/// As a new process finds it.
#[cfg(test)]
pub(super) fn another_process() {
    with_state(|state| *state = State { said: None, hear: None });
}
