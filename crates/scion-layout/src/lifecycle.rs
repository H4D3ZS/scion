//! App-level lifecycle requests shared between `scion_ui` and the native mounters.
//!
//! [`request_rebuild`] asks the platform shell to tear down the current UI tree and re-run the
//! app's root builder on its next frame: a live theme / preset switch, a locale change, or a
//! "reset demo" button. Any state the app wants to keep across the rebuild lives outside the
//! runtime (e.g. a `thread_local!` the builder reads).

pub use scion_core::{rebuild_requested, request_rebuild, take_rebuild_request};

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
