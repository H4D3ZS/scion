//! Whom a push is for. A phone changes hands, and a push for the last person can still arrive: the server had sent it, or
//! has not heard of the sign-out. The server names the person in the payload ([`WHOM_KEY`]), the app says who is signed in
//! ([`signed_in`]), and what is for somebody else opens nothing and reaches no handler but [`on_misdirected`].

use std::sync::{Arc, Mutex, PoisonError};

use scion_core::{Failure, SignedOut, signed_out};

use super::kept;

/// The key of a payload that names the person it is for.
pub const WHOM_KEY: &str = "scion_for";

type Hear = Arc<dyn Fn(&str) + Send + Sync>;

struct State {
    /// What was said in this process before the host had said where things are kept, or where nothing is.
    said: Option<String>,
    /// Whether the host has: from then on the name on disk is the one that counts.
    is_settled: bool,
    hear: Option<Hear>,
}

const UNSETTLED: State = State { said: None, is_settled: false, hear: None };

static STATE: Mutex<State> = Mutex::new(UNSETTLED);

fn with_state<T>(f: impl FnOnce(&mut State) -> T) -> T {
    f(&mut STATE.lock().unwrap_or_else(PoisonError::into_inner))
}

/// Who is signed in: empty for nobody, and `None` when the app has never said it, on this phone.
fn who() -> Option<String> {
    match (kept::who(), with_state(|state| state.said.clone())) {
        (None, said) => said,
        // Two names, and nothing has been cleared yet: a push for either is for somebody else.
        (Some(kept), Some(said)) if kept != said => Some(String::new()),
        (kept, _) => kept,
    }
}

/// Who pushes are for, by the name that [`signed_in`] was given: empty after a sign-out, and `None` when nobody was ever
/// named. It is kept over the end of the app.
#[must_use]
pub fn person() -> Option<String> {
    who()
}

/// Says who is signed in, by a name that the server knows and writes into its pushes: an id, and no address, because
/// Apple, Google and the phone's log can see it. **Call it once, after a sign-in**: the name is kept.
///
/// From then on a push that names somebody else is dropped, and one that names nobody goes through. An app that never
/// calls this gets every push. [`signed_out`] forgets the name, and then every named push is for somebody else.
///
/// The answer is `None` as it should be. `Some` is that **somebody else was still signed in**: the app has forgotten
/// [`signed_out`] on the way, so it was done here, the app starts over, and this is what it could not clear.
///
/// **Not in `on_launch`.** What runs there runs before the app knows who uses it, so a call there never takes the place of a
/// name that is kept. If it says another one, what the kept one left is cleared, and nobody is signed in until the app
/// says it while it runs. A sign-out is not undone there either.
///
/// # Errors
/// When the name could not be written down. Nothing has changed then, but for what was cleared.
pub fn signed_in(name: &str) -> Result<Option<SignedOut>, Failure> {
    if name.is_empty() {
        return Err(Failure::Failed("nobody has an empty name; for a sign-out there is `signed_out()`".to_owned()));
    }
    if !with_state(|state| state.is_settled) {
        // Held against what is kept by `settle`.
        with_state(|state| state.said = Some(name.to_owned()));
        return Ok(None);
    }
    let before = who();
    let cleared = before.as_ref().is_some_and(|before| !before.is_empty() && before != name).then(signed_out);
    if before.as_deref() != Some(name) {
        say(name)?;
    }
    Ok(cleared)
}

fn say(name: &str) -> Result<(), Failure> {
    if !kept::keep_who(name)? {
        with_state(|state| state.said = Some(name.to_owned()));
    }
    Ok(())
}

/// Host only: where things are kept is known, every part has said how it is cleared, and no handler has begun. Holds what
/// the app said before against the name that is kept.
pub(super) fn settle() {
    let said = with_state(|state| {
        state.is_settled = true;
        state.said.take()
    });
    let Some(said) = said else { return };
    match kept::who() {
        None => {
            if let Err(why) = say(&said) {
                eprintln!("[scion] who is signed in is not on disk: {}", why.message());
            }
        }
        Some(kept) if kept == said => {}
        Some(kept) if kept.is_empty() => eprintln!(
            "[scion] push::signed_in was called before the app was up, for somebody who has signed out since: it does not \
             count. Call it after a sign-in"
        ),
        Some(_) => {
            // No name in the log. There is no app yet that could start over, so that one is not left.
            let left = signed_out().left.into_iter().filter(|part| part.what != "the screens");
            let left: Vec<_> = left.map(|part| format!("; {} is still there: {}", part.what, part.why.message())).collect();
            eprintln!(
                "[scion] push::signed_in was called before the app was up, for somebody else than who was signed in here. What \
                 that one left is cleared, and nobody is signed in until the app says it while it runs{}",
                left.concat()
            );
        }
    }
}

/// For a sign-out. An app that never named anybody goes on getting every push.
pub(super) fn nobody() -> Result<(), Failure> {
    if who().is_some() { say("") } else { Ok(()) }
}

/// Registers who hears that a push for somebody else came, with the name of that person and nothing of what it said: the
/// server still thinks that this phone is theirs, and the app can tell it. The name is empty if it could not be read.
pub fn on_misdirected(callback: impl Fn(&str) + Send + Sync + 'static) {
    with_state(|state| state.hear = Some(Arc::new(callback)));
}

/// The name in `payload_json`, if it is that of somebody else. **What names somebody in a way that cannot be read is for
/// somebody else**: an empty name, `null`, a list.
pub(super) fn somebody_else(payload_json: &str) -> Option<String> {
    use serde_json::Value;
    // Most payloads name nobody, and are not read twice.
    if !payload_json.contains(WHOM_KEY) {
        return None;
    }
    let who = who()?;
    let Ok(payload) = serde_json::from_str::<Value>(payload_json) else { return Some(String::new()) };
    let named = match payload.get(WHOM_KEY)? {
        Value::String(name) => name.clone(),
        // A server without the crate writes the id as its database has it.
        Value::Number(number) => number.to_string(),
        _ => String::new(),
    };
    (named.is_empty() || named != who).then_some(named)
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
    with_state(|state| *state = UNSETTLED);
}
