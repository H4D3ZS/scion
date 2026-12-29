//! Dual-target parity: proves that an app compiled into the store binary and the same app compiled
//! to a `.wasm` OTA patch draw the same screens, and that the patch stays inside [`OtaLimits`].

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use scion_core::{
    EventKind, EventPayload, HandlerId, LifecycleEvent, MutationOp, NodeId, Runtime, Viewport, WidgetKind,
    node_id_to_u64,
};
use scion_layout::{LayoutEngine, MockTextMeasurer};
use serde::Serialize;

use crate::manager::{OtaBootOutcome, OtaManager};
use crate::{
    AppIdentity, OtaError, OtaLimits, OtaSession, PatchTarget, generate_keypair, sign_patch,
};

/// Share of each [`OtaLimits`] budget a patch may use. Going over a budget on a device rolls the
/// patch back, so the script has to leave room for data bigger than it covers.
pub const MAX_BUDGET_USE: f64 = 0.9;

const MAX_REPORTED_DIFFERENCES: usize = 10;

/// One step of a deterministic parity script. Nodes are named by their `.tag(...)`.
#[derive(Clone, Debug, PartialEq)]
pub enum ParityStep {
    /// Taps a node.
    Tap(String),
    /// Replaces the text of an input.
    Type {
        /// Input to edit.
        tag: String,
        /// New text.
        text: String,
    },
    /// Advances the virtual clock by this many milliseconds.
    AdvanceClock(u64),
    /// Changes the viewport, such as rotating the device or switching to a right-to-left language.
    SetViewport(Viewport),
    /// Moves the app between foreground and background.
    Lifecycle(LifecycleEvent),
}

/// Result of [`run_dual_target_parity`].
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DualTargetReport {
    /// `true` when both targets matched after every step and the patch stayed within its budgets.
    pub passed: bool,
    /// Frames compared: the first one, then one per script step.
    pub frames_compared: usize,
    /// Views on screen at the end of the script.
    pub views: usize,
    /// What went wrong, if anything.
    pub failures: Vec<String>,
    /// Most `wasmi` fuel one call used.
    pub peak_fuel: u64,
    /// Fuel each call may use.
    pub fuel_budget: u64,
    /// Guest memory at the end of the script, which never shrinks.
    pub memory_bytes: usize,
    /// Memory the guest may use.
    pub memory_budget_bytes: usize,
}

impl DualTargetReport {
    /// Creates a failed report explaining why parity could not be checked.
    pub fn not_run(reason: impl Into<String>) -> Self {
        let limits = OtaLimits::default();
        Self {
            passed: false,
            frames_compared: 0,
            views: 0,
            failures: vec![reason.into()],
            peak_fuel: 0,
            fuel_budget: limits.fuel_per_dispatch,
            memory_bytes: 0,
            memory_budget_bytes: limits.memory_bytes(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct View {
    kind: WidgetKind,
    children: Vec<NodeId>,
    /// Latest op of each kind applied to the view.
    properties: BTreeMap<String, MutationOp>,
}

/// The view hierarchy a platform mounter would build from a stream of [`MutationOp`]s.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ViewTree {
    views: BTreeMap<NodeId, View>,
    /// One-shot commands such as navigation and haptics, in order.
    commands: Vec<MutationOp>,
}

impl ViewTree {
    /// Creates an empty tree.
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of live views.
    pub fn len(&self) -> usize {
        self.views.len()
    }

    /// Returns `true` when no views are mounted.
    pub fn is_empty(&self) -> bool {
        self.views.is_empty()
    }

    /// Applies one frame.
    pub fn apply(&mut self, ops: &[MutationOp]) {
        for op in ops {
            self.apply_op(op);
        }
    }

    fn apply_op(&mut self, op: &MutationOp) {
        let (id, property) = match op {
            MutationOp::CreateView { id, kind } => {
                let view = View {
                    kind: *kind,
                    children: Vec::new(),
                    properties: BTreeMap::new(),
                };
                self.views.insert(*id, view);
                return;
            }
            // An exiting view is no longer part of the tree the two sides have to agree on.
            MutationOp::DestroyView { id } | MutationOp::RetainGhost { id, .. } => {
                self.views.remove(id);
                return;
            }
            MutationOp::AttachChild {
                parent,
                child,
                index,
            } => {
                if let Some(view) = self.views.get_mut(parent) {
                    view.children.retain(|c| c != child);
                    view.children.insert((*index).min(view.children.len()), *child);
                }
                return;
            }
            MutationOp::DetachChild { parent, child } => {
                if let Some(view) = self.views.get_mut(parent) {
                    view.children.retain(|c| c != child);
                }
                return;
            }
            MutationOp::BindEvent { id, event, .. } => (id, format!("BindEvent({event:?})")),
            MutationOp::UpdateListItem { id, slot_index, .. } => {
                (id, format!("UpdateListItem({slot_index})"))
            }
            MutationOp::SetFrame { id, .. } => (id, "SetFrame".into()),
            MutationOp::SetContentSize { id, .. } => (id, "SetContentSize".into()),
            MutationOp::SetText { id, .. } => (id, "SetText".into()),
            MutationOp::SetTextStyle { id, .. } => (id, "SetTextStyle".into()),
            MutationOp::SetBackground { id, .. } => (id, "SetBackground".into()),
            MutationOp::SetVisibility { id, .. } => (id, "SetVisibility".into()),
            MutationOp::SetImage { id, .. } => (id, "SetImage".into()),
            MutationOp::SetAccessibility { id, .. } => (id, "SetAccessibility".into()),
            MutationOp::BindListTemplate { id, .. } => (id, "BindListTemplate".into()),
            MutationOp::SetImagePlaceholder { id, .. } => (id, "SetImagePlaceholder".into()),
            MutationOp::SetPlaceholder { id, .. } => (id, "SetPlaceholder".into()),
            MutationOp::SetTextInsets { id, .. } => (id, "SetTextInsets".into()),
            MutationOp::SetSurface { id, .. } => (id, "SetSurface".into()),
            MutationOp::SetControl { id, .. } => (id, "SetControl".into()),
            MutationOp::SetA11yState { id, .. } => (id, "SetA11yState".into()),
            MutationOp::SetA11yTree { id, .. } => (id, "SetA11yTree".into()),
            MutationOp::SetReturnKeyType { id, .. } => (id, "SetReturnKeyType".into()),
            MutationOp::SetRefreshing { id, .. } => (id, "SetRefreshing".into()),
            MutationOp::SetTransform { id, .. } => (id, "SetTransform".into()),
            MutationOp::SetProgress { id, .. } => (id, "SetProgress".into()),
            MutationOp::SetScrollAxis { id, .. } => (id, "SetScrollAxis".into()),
            MutationOp::LoadWebView { id, .. } => (id, "LoadWebView".into()),
            MutationOp::BindPlatformView { id, .. } => (id, "BindPlatformView".into()),
            MutationOp::UpdatePlatformView { id, .. } => (id, "UpdatePlatformView".into()),
            MutationOp::PushRoute { .. }
            | MutationOp::PopRoute { .. }
            | MutationOp::PresentSheet { .. }
            | MutationOp::DismissSheet { .. }
            | MutationOp::RegisterFont { .. }
            | MutationOp::SetFocus { .. }
            | MutationOp::PresentOverlay { .. }
            | MutationOp::DismissOverlay { .. }
            | MutationOp::PerformHaptic { .. }
            | MutationOp::AnnounceScreen { .. } => {
                self.commands.push(op.clone());
                return;
            }
        };
        if let Some(view) = self.views.get_mut(id) {
            view.properties.insert(property, op.clone());
        }
    }

    /// Describes how `other` differs from this tree, naming the first few differences.
    pub fn differences(&self, other: &Self) -> Vec<String> {
        let mut out = Vec::new();
        let ids: std::collections::BTreeSet<_> =
            self.views.keys().chain(other.views.keys()).collect();
        for id in ids {
            let node = node_id_to_u64(*id);
            match (self.views.get(id), other.views.get(id)) {
                (Some(a), Some(b)) if a == b => {}
                (Some(a), Some(b)) => {
                    if (a.kind, &a.children) != (b.kind, &b.children) {
                        out.push(format!(
                            "view {node}: native is {:?} with children {:?}, wasm is {:?} with {:?}",
                            a.kind, a.children, b.kind, b.children
                        ));
                    }
                    let names: std::collections::BTreeSet<_> =
                        a.properties.keys().chain(b.properties.keys()).collect();
                    for name in names {
                        let (x, y) = (a.properties.get(name), b.properties.get(name));
                        if x != y {
                            out.push(format!("view {node}: native {x:?}, wasm {y:?}"));
                        }
                    }
                }
                (Some(a), None) => out.push(format!("view {node} ({:?}) is native-only", a.kind)),
                (None, Some(b)) => out.push(format!("view {node} ({:?}) is wasm-only", b.kind)),
                (None, None) => {}
            }
        }
        if self.commands != other.commands {
            out.push(format!(
                "commands: native {:?}, wasm {:?}",
                self.commands, other.commands
            ));
        }
        out.truncate(MAX_REPORTED_DIFFERENCES);
        out
    }
}

/// The app running as native code, flushed the way the iOS and Android hosts flush it.
struct NativeApp {
    runtime: Runtime,
    layout: LayoutEngine,
    measurer: MockTextMeasurer,
}

impl NativeApp {
    fn new(viewport: Viewport, builder: impl FnOnce(&mut Runtime)) -> Self {
        let mut runtime = Runtime::with_viewport(viewport);
        builder(&mut runtime);
        Self {
            runtime,
            layout: LayoutEngine::new(),
            measurer: MockTextMeasurer::new(),
        }
    }

    fn flush(&mut self) -> Vec<MutationOp> {
        let mut ops = self.runtime.flush_mutations();
        if self.runtime.is_layout_dirty() || !ops.is_empty() {
            ops.extend(self.layout.compute(&mut self.runtime, &mut self.measurer));
        }
        ops
    }

    fn handler(&self, tag: &str, event: EventKind) -> Result<HandlerId, String> {
        self.runtime
            .nodes()
            .find(|(_, node)| node.tag.as_deref() == Some(tag))
            .and_then(|(_, node)| node.event_handlers.get(&event).copied())
            .ok_or_else(|| format!("no node tagged '{tag}' handles {event:?}"))
    }
}

/// Runs `script` against the app built by `builder` and against `wasm`, the same app compiled to
/// `wasm32-unknown-unknown`, comparing what each draws after every step.
///
/// The patch goes through [`OtaManager`] exactly as it would on a device: signed, verified, then
/// interpreted by `wasmi` under `limits`.
pub fn run_dual_target_parity(
    wasm: &[u8],
    limits: OtaLimits,
    viewport: Viewport,
    builder: impl FnOnce(&mut Runtime),
    script: &[ParityStep],
) -> Result<DualTargetReport, OtaError> {
    let mut native = NativeApp::new(viewport, builder);
    let mut native_tree = ViewTree::new();
    native_tree.apply(&native.flush());
    let first_frame = native_tree.clone();

    let (mut guest, guest_ops) = boot(wasm, limits, viewport)?;
    let mut guest_tree = ViewTree::new();
    guest_tree.apply(&guest_ops);

    let mut failures = native_tree.differences(&guest_tree);
    let mut frames_compared = 1;
    for (index, step) in script.iter().enumerate() {
        if !failures.is_empty() {
            break;
        }
        match run_step(step, &mut native, &mut guest) {
            Ok((native_ops, guest_ops)) => {
                native_tree.apply(&native_ops);
                guest_tree.apply(&guest_ops);
            }
            Err(e) => {
                failures.push(format!("step {} ({step:?}): {e}", index + 1));
                break;
            }
        }
        frames_compared += 1;
        for difference in native_tree.differences(&guest_tree) {
            failures.push(format!("step {} ({step:?}): {difference}", index + 1));
        }
    }
    if failures.is_empty() && !script.is_empty() && native_tree == first_frame {
        failures.push("the script changed nothing on screen, so it proves nothing".to_string());
    }

    let (peak_fuel, memory_bytes) = (guest.peak_fuel_used(), guest.memory_bytes());
    for (what, used, budget) in [
        ("fuel", peak_fuel, limits.fuel_per_dispatch),
        ("memory", memory_bytes as u64, limits.memory_bytes() as u64),
    ] {
        if used as f64 > budget as f64 * MAX_BUDGET_USE {
            failures.push(format!(
                "patch used {used} of {budget} {what}, over {:.0}% of its budget",
                MAX_BUDGET_USE * 100.0
            ));
        }
    }
    Ok(DualTargetReport {
        passed: failures.is_empty(),
        frames_compared,
        views: native_tree.len(),
        failures,
        peak_fuel,
        fuel_budget: limits.fuel_per_dispatch,
        memory_bytes,
        memory_budget_bytes: limits.memory_bytes(),
    })
}

fn run_step(
    step: &ParityStep,
    native: &mut NativeApp,
    guest: &mut OtaSession,
) -> Result<(Vec<MutationOp>, Vec<MutationOp>), String> {
    let guest_ops = match step {
        ParityStep::Tap(tag) => {
            let handler = native.handler(tag, EventKind::Tap)?;
            native.runtime.dispatch_event(handler, EventPayload::Click);
            guest.dispatch_event(handler, EventPayload::Click)
        }
        ParityStep::Type { tag, text } => {
            let handler = native.handler(tag, EventKind::TextChanged)?;
            let payload = EventPayload::Text(text.clone());
            native.runtime.dispatch_event(handler, payload.clone());
            guest.dispatch_event(handler, payload)
        }
        ParityStep::AdvanceClock(ms) => {
            native.runtime.advance_clock(*ms);
            guest.advance_clock(*ms)
        }
        ParityStep::SetViewport(viewport) => {
            native.runtime.set_viewport(*viewport);
            guest.on_viewport(viewport)
        }
        ParityStep::Lifecycle(event) => {
            native.runtime.dispatch_lifecycle(*event);
            guest.on_lifecycle(*event)
        }
    };
    Ok((native.flush(), guest_ops.map_err(|e| e.to_string())?))
}

/// Deletes its directory when dropped.
struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn boot(
    wasm: &[u8],
    limits: OtaLimits,
    viewport: Viewport,
) -> Result<(OtaSession, Vec<MutationOp>), OtaError> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("scion-parity-{}-{nanos}", std::process::id()));
    let state = TempDir(dir);

    let (secret, public) = generate_keypair()?;
    let (app_id, channel, native) = ("scion.parity", "parity", "1.0.0");
    let manifest = sign_patch(
        &secret,
        &PatchTarget::new(app_id, channel, native),
        "1.0.1",
        wasm,
    );
    let outcome = OtaManager::new(&state.0, public, AppIdentity::new(app_id, channel, native))
        .with_limits(limits)
        .boot_and_mount(
            &manifest,
            wasm,
            viewport,
            Box::new(MockTextMeasurer::new()),
            |_| Ok(()),
            |_| Vec::new(),
        );
    match outcome {
        OtaBootOutcome::OtaActive {
            session,
            initial_ops,
            ..
        } => Ok((*session, initial_ops)),
        OtaBootOutcome::NativeFallback { reason, .. } => Err(reason),
    }
}
