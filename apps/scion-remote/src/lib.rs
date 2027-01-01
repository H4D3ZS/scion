//! Scion Remote — standalone 100% AOT (`--release`, zero `wasmi`, App Store Guideline 2.5.2
//! clean) native mobile coding-agent client built in Safe Rust.
//!
//! Unofficial client compatible with T3 Code and Paseo servers — original Scion branding only.

#![deny(unsafe_code)]
#![warn(missing_docs)]

use scion::prelude::*;
use scion_agent_cockpit::{CockpitHandles, build_cockpit_app};
use scion_agent_protocol::HostConnection;

/// Parses a `scion://connect?...` or server pairing deep link delivered by iOS/Android.
pub fn parse_remote_deep_link(url: &str) -> Result<HostConnection, String> {
    HostConnection::parse_pairing_input(url).map_err(|e| e.to_string())
}

/// Builds the standalone Scion Remote UI inside `rt`.
pub fn build_scion_remote(rt: &mut Runtime) -> CockpitHandles {
    build_cockpit_app(rt, "Scion Remote")
}

/// The app under the name every Scion app is built by, and by which `scion verify` opens it. [`build_scion_remote`] gives its handles as well.
pub fn build_app(rt: &mut Runtime) {
    let _ = build_scion_remote(rt);
}

scion::android_entry!(build_app);

#[cfg(test)]
mod tests {
    use super::*;
    use scion_agent_protocol::ProtocolKind;
    use scion_layout::{LayoutEngine, MockTextMeasurer};

    #[test]
    fn scion_remote_boots_cleanly_and_parses_deep_links() {
        let mut rt = Runtime::new();
        let _handles = build_scion_remote(&mut rt);
        let ops = rt.flush_mutations();
        let mut layout = LayoutEngine::new();
        let mut measurer = MockTextMeasurer::new();
        let frames = layout.compute(&mut rt, &mut measurer);
        assert!(!ops.is_empty());
        assert!(!frames.is_empty());

        let conn = parse_remote_deep_link(
            "scion://connect?protocol=paseo&url=tcp%3A%2F%2F100.64.0.10%3A6767",
        )
        .expect("parse deep link");
        assert_eq!(conn.protocol, ProtocolKind::PaseoDaemon);
        assert!(conn.is_tailscale);
    }
}
