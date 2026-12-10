//! `scion dev` hot reload and hot restart of a `wasmi` guest (debug builds or the `devtools`
//! feature only).
//!
//! [`HotSwap`] mirrors what the native mounter shows ([`HotSwap::observe`] every applied batch),
//! and [`HotSwap::swap`] replaces the running guest (or the native app on the first reload):
//!
//! 1. snapshot the old guest's keyed state (reload only; a restart starts from `main()`),
//! 2. instantiate the new module in a fresh store and hand it the snapshot,
//! 3. run its `scion_init`, which restores matching state before the first frame,
//! 4. on success, tear the old code down (native: tasks, timers, frame loops; guest: the caller
//!    drops the old session, whose network bridge cancels its open requests and sockets),
//! 5. reconcile the first frame against the mounted views so only what changed is sent.
//!
//! Any failure leaves the old code running and returns a [`HotDiagnostic`] for the banner.

use scion_core::hot::protocol::{DiagnosticKind, HotDiagnostic};
use scion_core::hot::{ReconcileStats, RehydrateReport, ViewMirror, reconcile};
use scion_core::{MutationOp, Runtime, Viewport};
use scion_layout::TextMeasurer;

use crate::{OtaError, OtaLimits, OtaSession};

/// Limits for `scion dev` guests: debug modules are large and interpreted slowly, so they get far
/// more fuel and memory than a shipped OTA patch.
pub const DEV_LIMITS: OtaLimits = OtaLimits { fuel_per_dispatch: 4_000_000_000, memory_pages: 2048, max_ops_per_frame: 1_000_000 };

/// What is running before a swap.
pub enum Previous<'a> {
    /// A `scion dev` guest.
    Guest(&'a mut OtaSession),
    /// The natively compiled app (first reload of a session).
    Native(&'a mut Runtime),
}

/// A successful swap.
pub struct Swapped {
    /// The new guest; the caller drops the old one.
    pub session: OtaSession,
    /// Minimal ops patching the mounted views into the new first frame.
    pub ops: Vec<MutationOp>,
    /// What state was restored.
    pub report: RehydrateReport,
    /// View reuse counts.
    pub stats: ReconcileStats,
}

/// Host-side hot-reload controller.
#[derive(Clone, Debug, Default)]
pub struct HotSwap {
    mirror: ViewMirror,
}

impl HotSwap {
    /// A controller with nothing mounted yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records ops as the mounter applies them (every batch, native or guest).
    pub fn observe(&mut self, ops: &[MutationOp]) {
        self.mirror.apply(ops);
    }

    /// What the mounter shows.
    #[must_use]
    pub fn mirror(&self) -> &ViewMirror {
        &self.mirror
    }

    /// Replaces the running code with `wasm`. `preserve` keeps state (hot reload); otherwise the
    /// guest starts from scratch (hot restart). Apply [`Swapped::ops`] through the mounter (and
    /// [`Self::observe`] them) and drop the old session.
    ///
    /// # Errors
    /// The new module failed to instantiate or trapped in `scion_init`; the old code is untouched.
    pub fn swap(
        &mut self,
        mut previous: Previous<'_>,
        wasm: &[u8],
        viewport: &Viewport,
        measurer: Box<dyn TextMeasurer>,
        preserve: bool,
    ) -> Result<Swapped, HotDiagnostic> {
        let mut warnings = Vec::new();
        let snapshot = match (&mut previous, preserve) {
            (_, false) => None,
            (Previous::Native(rt), true) => Some(rt.hot_snapshot().to_bytes()),
            (Previous::Guest(old), true) => {
                match old.hot_snapshot() {
                    Ok(Some(bytes)) => Some(bytes),
                    Ok(None) => {
                        warnings.push("the running guest has no hot-reload exports; state was not preserved".to_string());
                        None
                    }
                    Err(err) => {
                        warnings.push(format!("could not snapshot the running guest ({err}); state was not preserved"));
                        None
                    }
                }
            }
        };
        let mut session = OtaSession::instantiate_dev(wasm, measurer).map_err(|e| trap(None, &e))?;
        if let Some(snapshot) = snapshot.as_deref() {
            match session.hot_prepare(snapshot) {
                Ok(true) => {}
                Ok(false) => warnings.push("the new guest has no hot-reload exports or rejected the snapshot; state was not preserved".to_string()),
                Err(err) => return Err(trap(Some(&session), &err)),
            }
        }
        let first_frame = session.init(viewport).map_err(|e| trap(Some(&session), &e))?;
        let mut report = if preserve { session.hot_report().ok().flatten().unwrap_or_default() } else { RehydrateReport::default() };
        report.warnings.splice(0..0, warnings);
        if let Previous::Native(rt) = previous {
            rt.hot_teardown();
        }
        let (ops, _, stats) = reconcile(&self.mirror, &first_frame);
        Ok(Swapped { session, ops, report, stats })
    }

    /// Patches design tokens in the running guest (state preserved, views adopted in place).
    ///
    /// # Errors
    /// The guest trapped during its rebuild.
    pub fn patch_tokens(&mut self, session: &mut OtaSession, tokens: &[(String, String)]) -> Result<Vec<MutationOp>, HotDiagnostic> {
        session.hot_tokens(tokens).map_err(|e| trap(Some(session), &e))
    }
}

/// A trap diagnostic, located at the guest's own panic message when it logged one
/// (`panicked at src/lib.rs:12:5: ...`).
fn trap(session: Option<&OtaSession>, err: &OtaError) -> HotDiagnostic {
    let panic = session.and_then(|s| s.logs().iter().rev().find_map(|(_, m)| m.strip_prefix("panicked at ").map(str::to_string)));
    if let Some(panic) = panic
        && let Some(diag) = parse_location(&panic)
    {
        return diag;
    }
    HotDiagnostic::new(DiagnosticKind::Trap, err.to_string())
}

/// Parses `file:line:col: message`.
fn parse_location(text: &str) -> Option<HotDiagnostic> {
    let (location, message) = text.split_once(": ")?;
    let mut parts = location.rsplitn(3, ':');
    let column = parts.next()?.parse().ok()?;
    let line = parts.next()?.parse().ok()?;
    let file = parts.next()?.to_string();
    Some(HotDiagnostic { kind: DiagnosticKind::Trap, file, line, column, message: message.to_string() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guest_panics_locate_the_diagnostic() {
        let diag = parse_location("src/lib.rs:42:9: index out of bounds").unwrap();
        assert_eq!((diag.file.as_str(), diag.line, diag.column), ("src/lib.rs", 42, 9));
        assert_eq!(diag.message, "index out of bounds");
        assert!(parse_location("no location here").is_none());
    }
}
