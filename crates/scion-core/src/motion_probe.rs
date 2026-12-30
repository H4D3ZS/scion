//! Acceptance instrumentation for the motion engine (`motion-acceptance` feature).
//!
//! `examples/motion-acceptance` runs the same scenarios on every platform. This is the contract
//! between that app and a platform host: once per displayed frame the host hands the app a
//! [`Snapshot`] of what its **native views** show, and the app answers with [`Command`]s that
//! inject gestures where the OS recognizers would have reported them.
//!
//! The feature is not a default of any crate and nothing else enables it, so a normal build
//! contains none of this. It is separate from `devtools` because the HUD and the DevTools socket
//! would perturb what is being measured.

use std::cell::{Cell, RefCell};

use crate::id::NodeId;
use crate::motion::{Channel, MotionEngine, MotionFrame, PanSample};
use crate::viewport::Viewport;

/// What a native view shows, read back from the platform after the engine's values were applied.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewReadback {
    /// Layout position inside the parent, before the transform (points).
    pub x: f32,
    /// Layout position inside the parent, before the transform (points).
    pub y: f32,
    /// Layout width (points).
    pub width: f32,
    /// Layout height (points).
    pub height: f32,
    /// Transform translation X (points).
    pub translate_x: f32,
    /// Transform translation Y (points).
    pub translate_y: f32,
    /// Transform scale X.
    pub scale_x: f32,
    /// Transform scale Y.
    pub scale_y: f32,
    /// Transform rotation (degrees).
    pub rotate_deg: f32,
    /// View opacity.
    pub opacity: f32,
    /// The box the view covers with its transform applied, relative to its parent (points). It
    /// does not depend on which point the platform scales about.
    pub shown: ShownRect,
}

/// `x`, `y`, `width` and `height` of a transformed view inside its parent, in points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ShownRect {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub width: f32,
    /// Height.
    pub height: f32,
}

impl ViewReadback {
    /// A view at `(x, y, width, height)` with no transform and full opacity.
    #[must_use]
    pub fn at(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
            translate_x: 0.0,
            translate_y: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            rotate_deg: 0.0,
            opacity: 1.0,
            shown: ShownRect { x, y, width, height },
        }
    }

    /// Replaces the transform with the one an affine matrix `[a b c d tx ty]` describes, which is
    /// how UIKit and CSS report it.
    #[must_use]
    pub fn with_affine(mut self, [a, b, c, d, tx, ty]: [f64; 6]) -> Self {
        self.translate_x = tx as f32;
        self.translate_y = ty as f32;
        self.scale_x = a.hypot(b) as f32;
        self.scale_y = c.hypot(d) as f32;
        self.rotate_deg = b.atan2(a).to_degrees() as f32;
        self
    }

    /// The value shown for an engine `channel`; `None` for the corner radius, which is not read.
    #[must_use]
    pub fn value(&self, channel: Channel) -> Option<f32> {
        Some(match channel {
            Channel::TranslateX => self.translate_x,
            Channel::TranslateY => self.translate_y,
            Channel::ScaleX => self.scale_x,
            Channel::ScaleY => self.scale_y,
            Channel::RotateDeg => self.rotate_deg,
            Channel::Opacity => self.opacity,
            Channel::CornerRadius => return None,
        })
    }
}

/// One watched node: its view, and the engine's own idea of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NodeState {
    /// The node.
    pub node: NodeId,
    /// Its native view, or `None` when the host has none mounted for it.
    pub view: Option<ViewReadback>,
    /// The last values the engine emitted for it, or `None` if it never drove the node.
    pub engine: Option<MotionFrame>,
}

/// Running totals since launch. A scenario reports the difference across its run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counters {
    /// Callbacks the framework's own frame loop received (not the probe's).
    pub loop_frames: u64,
    /// Frames in which the engine stepped.
    pub motion_frames: u64,
    /// Time the engine was stepped by (µs), as its host told it. A host's frame loop and the probe are two
    /// callbacks of the display, and on a late frame they can be told different times.
    pub stepped_us: u64,
    /// Bytes of motion batch handed to the platform.
    pub batch_bytes: u64,
    /// Times the motion buffer had to be reallocated.
    pub buffer_reallocs: u64,
    /// JNI calls the bridge made (Android only).
    pub jni_calls: u64,
}

/// What a platform host reports once per displayed frame.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    /// The display's own timestamp for this frame, in seconds.
    pub now_s: f64,
    /// Time from one refresh to the next at the display's current rate (ms).
    pub budget_ms: f32,
    /// Every watched node, in [`watch`] order.
    pub nodes: Vec<NodeState>,
    /// Views the host keeps mounted for nodes that left the tree.
    pub ghosts: Vec<ViewReadback>,
    /// Native views mounted for live nodes.
    pub mounted_views: usize,
    /// Tracks the engine is integrating.
    pub active_tracks: usize,
    /// Whether the engine has nothing to do.
    pub engine_idle: bool,
    /// Whether the framework's frame loop is asking for frames.
    pub loop_running: bool,
    /// Resident memory (bytes), where the platform exposes it.
    pub memory_bytes: Option<u64>,
    /// CPU time the process has used (ms), where the platform exposes it.
    pub cpu_ms: Option<f64>,
    /// Whether a script, not the OS, caused the last lifecycle transition (Web only).
    pub scripted_lifecycle: bool,
}

/// What the platform says about its own views, read only when the app asks with [`want_details`].
///
/// Reading it costs far more than a [`Snapshot`], so an app that measures frames never asks.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Details {
    /// The viewport the app is laid out for.
    pub viewport: Viewport,
    /// Pixels per point according to the platform, not to the viewport.
    pub scale: f32,
    /// Every watched node with a view, in [`watch`] order.
    pub views: Vec<(NodeId, ViewDetail)>,
}

/// One native view as the platform describes it, in points of the platform's own scale.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ViewDetail {
    /// Where the view is in the window.
    pub window: ShownRect,
    /// The part of it that its parents and the window leave visible. `None` when it or a parent is
    /// hidden, or when nothing of it is left.
    pub seen: Option<ShownRect>,
    /// Set for a scroll container, and for a platform view that holds one.
    pub scroll: Option<ScrollDetail>,
    /// Set for a text and for a button.
    pub text: Option<TextDetail>,
}

/// Where a native scroll container is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollDetail {
    /// Offset X.
    pub x: f32,
    /// Offset Y.
    pub y: f32,
    /// Width of what it scrolls.
    pub content_width: f32,
    /// Height of what it scrolls.
    pub content_height: f32,
}

/// The text a native view draws.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TextDetail {
    /// Size of the font it draws with, the system text size included.
    pub font_size: f32,
    /// Width of the widest line, padding included.
    pub needed_width: f32,
    /// Height the text takes at the view's width, padding included.
    pub needed_height: f32,
}

/// What the app asks a host to do after a frame.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// Queue a pan sample exactly where the OS recognizer queues its own.
    Pan(PanSample),
    /// Queue a scroll offset exactly where the scroll view's delegate queues its own.
    Scroll {
        /// The scroll container.
        node: NodeId,
        /// Offset X (points).
        x: f32,
        /// Offset Y (points).
        y: f32,
    },
    /// Stop one channel where it is ([`MotionEngine::stop_channel`]).
    StopChannel(NodeId, Channel),
    /// Set the reduced-motion preference where the OS setting is delivered; `None` re-reads the OS.
    ReduceMotion(Option<bool>),
    /// Lay the app out at this size (points); `None` returns to the real window.
    Viewport(Option<(f32, f32)>),
    /// Flush the reactive graph, as the end of a native event handler does.
    Flush,
    /// Print one line of the report.
    Line(String),
}

/// Facts about the run that do not change after launch.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Environment {
    /// `ios`, `android` or `web`.
    pub platform: &'static str,
    /// OS and device, or the browser's user agent.
    pub device: String,
    /// Process (or navigation) start to the first frame, in ms.
    pub startup_ms: Option<f64>,
    /// How `startup_ms` was measured.
    pub startup_method: &'static str,
    /// Whether the OS reduced-motion setting was on at launch.
    pub reduce_motion: bool,
    /// How each number was measured, one `metric: clock and method` per entry.
    pub methods: Vec<&'static str>,
}

type Driver = Box<dyn FnMut(&Snapshot) -> Vec<Command>>;

thread_local! {
    static WATCHED: RefCell<Vec<NodeId>> = const { RefCell::new(Vec::new()) };
    static DRIVER: RefCell<Option<Driver>> = const { RefCell::new(None) };
    static ENVIRONMENT: RefCell<Environment> = RefCell::new(Environment::default());
    static COUNTERS: Cell<Counters> = const { Cell::new(Counters {
        loop_frames: 0,
        motion_frames: 0,
        stepped_us: 0,
        batch_bytes: 0,
        buffer_reallocs: 0,
        jni_calls: 0,
    }) };
    static STEP_US: RefCell<Vec<f32>> = const { RefCell::new(Vec::new()) };
    static WANTED: Cell<bool> = const { Cell::new(false) };
    static DETAILS: RefCell<Option<Details>> = const { RefCell::new(None) };
}

/// Replaces the nodes whose views the next [`Snapshot`]s report. Call again after every rebuild.
pub fn watch(nodes: Vec<NodeId>) {
    WATCHED.with(|w| *w.borrow_mut() = nodes);
}

/// The nodes a host must read back.
#[must_use]
pub fn watched() -> Vec<NodeId> {
    WATCHED.with(|w| w.borrow().clone())
}

/// Reads every watched node through `view` and pairs it with the engine's pose.
pub fn read_nodes(engine: &MotionEngine, mut view: impl FnMut(NodeId) -> Option<ViewReadback>) -> Vec<NodeState> {
    watched()
        .into_iter()
        .map(|node| NodeState { node, view: view(node), engine: engine.pose(node).copied() })
        .collect()
}

/// Installs the app's per-frame driver.
pub fn install(driver: impl FnMut(&Snapshot) -> Vec<Command> + 'static) {
    DRIVER.with(|d| *d.borrow_mut() = Some(Box::new(driver)));
}

/// Whether an app installed a driver, so a host only starts its probe for the acceptance app.
#[must_use]
pub fn installed() -> bool {
    DRIVER.with(|d| d.borrow().is_some())
}

/// Hands `snapshot` to the driver and returns what it wants done. The host must not be holding its
/// own state: the driver reads and writes signals.
pub fn tick(snapshot: &Snapshot) -> Vec<Command> {
    DRIVER.with(|d| d.borrow_mut().as_mut().map(|driver| driver(snapshot)).unwrap_or_default())
}

/// Records the launch facts. A host calls this before the first [`tick`].
pub fn set_environment(environment: Environment) {
    ENVIRONMENT.with(|e| *e.borrow_mut() = environment);
}

/// The launch facts the host recorded.
#[must_use]
pub fn environment() -> Environment {
    ENVIRONMENT.with(|e| e.borrow().clone())
}

/// Totals since launch.
#[must_use]
pub fn counters() -> Counters {
    COUNTERS.with(Cell::get)
}

/// Adds to the running totals.
pub fn count(add: impl FnOnce(&mut Counters)) {
    COUNTERS.with(|c| {
        let mut counters = c.get();
        add(&mut counters);
        c.set(counters);
    });
}

/// Records how long one engine step plus its native apply took, in microseconds.
pub fn record_step(us: f32) {
    STEP_US.with(|s| s.borrow_mut().push(us));
}

/// Takes the step times recorded since the last call.
#[must_use]
pub fn take_steps() -> Vec<f32> {
    STEP_US.with(|s| std::mem::take(&mut *s.borrow_mut()))
}

/// Asks the host for [`Details`], which [`take_details`] returns in the next [`tick`].
pub fn want_details() {
    WANTED.with(|w| w.set(true));
}

/// Whether the app asked for [`Details`] since the host last looked.
#[must_use]
pub fn details_wanted() -> bool {
    WANTED.with(|w| w.replace(false))
}

/// Records what the host read. A host calls this before the [`tick`] that reports it.
pub fn set_details(details: Details) {
    DETAILS.with(|d| *d.borrow_mut() = Some(details));
}

/// Takes what the host read, once.
#[must_use]
pub fn take_details() -> Option<Details> {
    DETAILS.with(|d| d.borrow_mut().take())
}

/// Splits `line` for a device log that truncates long entries: every part but the last has a `+` on
/// its first word, and joining what follows that word gives the line back.
#[must_use]
pub fn log_parts(line: &str, max_bytes: usize) -> Vec<String> {
    let (word, mut rest) = line.split_once(' ').unwrap_or(("", line));
    let mut parts = Vec::new();
    while rest.len() > max_bytes {
        let end = rest.floor_char_boundary(max_bytes);
        if end == 0 {
            break;
        }
        let (part, tail) = rest.split_at(end);
        parts.push(format!("{word}+ {part}"));
        rest = tail;
    }
    parts.push(format!("{word} {rest}"));
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_line_splits_into_parts_that_join_back() {
        assert_eq!(log_parts("P {\"a\":1}", 100), ["P {\"a\":1}"]);
        let line = "P one two°three";
        let parts = log_parts(line, 8);
        assert!(parts.iter().all(|p| p.len() <= 11), "{parts:?}");
        assert!(parts.len() > 1);
        let mut joined = String::from("P ");
        for (i, part) in parts.iter().enumerate() {
            let prefix = if i + 1 == parts.len() { "P " } else { "P+ " };
            joined.push_str(part.strip_prefix(prefix).unwrap());
        }
        assert_eq!(joined, line);
    }

    #[test]
    fn an_affine_matrix_decodes_back_to_the_channels_that_built_it() {
        let (sx, sy, deg) = (1.2_f64, 0.8_f64, 30.0_f64);
        let (sin, cos) = deg.to_radians().sin_cos();
        let v = ViewReadback::at(1.0, 2.0, 3.0, 4.0).with_affine([sx * cos, sx * sin, -sy * sin, sy * cos, 5.0, -6.0]);
        for (channel, want) in [
            (Channel::TranslateX, 5.0),
            (Channel::TranslateY, -6.0),
            (Channel::ScaleX, 1.2),
            (Channel::ScaleY, 0.8),
            (Channel::RotateDeg, 30.0),
            (Channel::Opacity, 1.0),
        ] {
            assert!((v.value(channel).unwrap() - want).abs() < 1e-4, "{channel:?}");
        }
        assert_eq!(v.value(Channel::CornerRadius), None);
    }

    #[test]
    fn details_are_read_once_for_each_request() {
        assert!(!details_wanted());
        want_details();
        assert!(details_wanted());
        assert!(!details_wanted());
        assert_eq!(take_details(), None);
        set_details(Details { scale: 3.0, ..Details::default() });
        assert_eq!(take_details().map(|d| d.scale), Some(3.0));
        assert_eq!(take_details(), None);
    }

    #[test]
    fn a_missing_view_is_reported_as_missing_not_as_identity() {
        let node = crate::id::node_id_from_i32_pair(0, 1);
        watch(vec![node]);
        let mut engine = MotionEngine::new();
        engine.set_channel_immediate(node, Channel::Opacity, 0.5);
        engine.step(0.016);
        let state = read_nodes(&engine, |_| None)[0];
        assert_eq!(state.view, None);
        assert_eq!(state.engine.map(|e| e.opacity), Some(0.5));
    }
}
