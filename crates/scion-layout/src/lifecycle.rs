//! App-level lifecycle requests shared between `scion_ui` and the native mounters.
//!
//! [`request_rebuild`] asks the platform shell to tear down the current UI tree and re-run the
//! app's root builder on its next frame: a live theme / preset switch, a locale change, or a
//! "reset demo" button. Any state the app wants to keep across the rebuild lives outside the
//! runtime (e.g. a `thread_local!` the builder reads).

use std::cell::Cell;

thread_local! {
    static REBUILD: Cell<bool> = const { Cell::new(false) };
}

/// Requests a full UI rebuild on the next frame.
pub fn request_rebuild() {
    REBUILD.with(|r| r.set(true));
}

/// Takes (and clears) a pending rebuild request. Called by platform shells once per frame.
#[must_use]
pub fn take_rebuild_request() -> bool {
    REBUILD.with(|r| r.replace(false))
}

/// Whether a rebuild waits for the next frame. A platform shell keeps asking for frames while it does.
#[must_use]
pub fn rebuild_requested() -> bool {
    REBUILD.with(Cell::get)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_is_taken_once() {
        assert!(!take_rebuild_request());
        request_rebuild();
        assert!(rebuild_requested());
        assert!(take_rebuild_request());
        assert!(!rebuild_requested());
        assert!(!take_rebuild_request());
    }
}
