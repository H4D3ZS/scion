//! What the app was told, kept on the phone: much of it comes while there is no screen to show it on.

use std::sync::{Mutex, PoisonError};

use scion::storage::kv;

const KEY: &str = "heard";
const KEPT: usize = 40;

/// Handlers run on threads of their own, and two can end at the same time.
static WRITING: Mutex<()> = Mutex::new(());

type Changed = Box<dyn Fn() + Send + Sync>;
/// The screen that shows the lines, if there is one.
static CHANGED: Mutex<Option<Changed>> = Mutex::new(None);

/// Calls `changed` after every line, in place of an earlier one.
pub fn on_change(changed: impl Fn() + Send + Sync + 'static) {
    *CHANGED.lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(changed));
}

fn tell() {
    if let Some(changed) = &*CHANGED.lock().unwrap_or_else(PoisonError::into_inner) {
        changed();
    }
}

/// Adds a line, and writes it to the log.
pub fn note(line: impl Into<String>) {
    let line = line.into();
    println!("[notifications] {line}");
    {
        let _writing = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        let mut lines = all();
        lines.push(line);
        let extra = lines.len().saturating_sub(KEPT);
        lines.drain(..extra);
        if let Err(e) = kv().set(KEY, &lines) {
            println!("[notifications] the last line was not kept: {e}");
        }
    }
    tell();
}

/// Every line, the oldest first.
#[must_use]
pub fn all() -> Vec<String> {
    kv().get(KEY).ok().flatten().unwrap_or_default()
}

/// Forgets them.
pub fn clear() {
    {
        let _writing = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = kv().remove(KEY);
    }
    tell();
}
