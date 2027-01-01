//! Native kinetic motion and signature micro-interactions (`scion_ui::motion`).
//!
//! Every effect here runs on the OS compositor: `scion_ui` only *describes* motion, as a
//! [`MotionCommand`] queued for the platform mounter, or as node state the mounter reads
//! (staggered entrance). iOS plays them with Core Animation keyframes and
//! `UIViewPropertyAnimator` springs on the `CADisplayLink`-paced render loop; Android uses
//! `ViewPropertyAnimator` / `ObjectAnimator` on the `Choreographer`. Gesture-driven behaviours
//! (swipe rows, parallax headers) track touches and scroll offsets natively, with no Rust
//! round-trip per frame.
//!
//! | Primitive | What it does |
//! |---|---|
//! | [`Spring`] | `snappy` / `bouncy` / `gentle` / `sheet` presets → `TransitionSpec` + `SpringSpec` |
//! | [`Kinetic::interactive_press`] | spring scale-to-`0.96` on touch-down, back on release |
//! | [`staggered_entrance`] / [`Kinetic::entrance`] | fade + 12pt rise + `0.97 → 1.0` cascade |
//! | [`animated_counter`] | odometer-rolling tabular numerals on every value change |
//! | [`like_burst`] | heart pop `1.0 → 1.32 → 1.0` with a medium haptic and a rolling count |
//! | [`swipe_action_row`] | swipe-to-reveal action pills, rubber band, haptic detent |
//! | [`parallax_scroll_header`] | stretchy cover on pull-down, parallax + bar title fade on scroll |
//! | [`pull_to_refresh`] | native rubber-band refresh control bound to an async flag |

use std::cell::Cell;
use std::rc::Rc;

use scion_core::{
    A11yRole, Align, Dimension, HapticStyle, Insets, Justify, NodeBuilder, NodeId, ScrollAxis,
    Signal, TextAlign, UiContext,
};
pub use scion_layout::motion::{MotionCommand, MotionKind, MotionTransform, Spring};

// Canonical Rust-driven motion engine (`scion::motion::*`). `MotionTransform` is intentionally not
// re-exported here — the layout one above keeps that name; reach the engine transform via
// `scion_core::MotionTransform` when needed.
pub use scion_core::motion::{
    flip_delta, pan_release, Channel, Curve, Decay, DerivedMotion, Driver, Ease, Extrapolate,
    FrameRateHint, MotionBatch, MotionClock, MotionColor, MotionEngine, MotionFrame, MotionLink, MotionPriority,
    MotionRequest, PanMotionAxis, PanMotionConfig, PanStart, Play, PlayId, PlayTarget, PlayTrack, Preset,
    PresetTrack, ReduceMotionPolicy, ReleasePhysics, RepeatCount, ResolvedPreset,
    ScrollMotionBinding, ScrollStop, SpringConfig, Timeline, TimelineStep, Timing, TrackId, ZoomMotionConfig,
};
pub use crate::motion_compose::{
    Keyframe, Motion, NodeMotion, PlayHandle, animate, parallel, sequence, stagger,
};
pub use scion_layout::motion::reduced_motion;

use crate::fit::Fit;
use crate::icon::Icon;
use crate::theme::Theme;
use crate::typography::{TextStyle, Typography};

/// Default delay between consecutive items of a [`staggered_entrance`].
pub const DEFAULT_STAGGER_MS: u32 = 35;
/// Vertical distance an entering item rises.
pub const ENTRANCE_OFFSET: f32 = 12.0;
/// Starting scale of an entering item.
pub const ENTRANCE_SCALE: f32 = 0.97;
/// Touch-down compression of an [`Kinetic::interactive_press`] control.
pub const PRESS_SCALE: f32 = 0.96;
/// Peak scale of a [`like_burst`] pop.
pub const LIKE_PEAK: f32 = 1.32;

/// Queues `kind` for `node` (played by the native mounter after the current frame).
pub fn play(node: NodeId, kind: MotionKind) {
    scion_layout::motion::enqueue(MotionCommand {
        node,
        kind,
        haptic: None,
    });
}

/// Queues `kind` for `node` together with a haptic fired as it starts.
pub fn play_with_haptic(node: NodeId, kind: MotionKind, haptic: HapticStyle) {
    scion_layout::motion::enqueue(MotionCommand {
        node,
        kind,
        haptic: Some(haptic),
    });
}

/// Keyframed scale pop (`1.0 → peak → 0.96 → 1.0`).
pub fn pop(node: NodeId, peak: f32) {
    play(node, MotionKind::Pop { peak });
}

/// Short horizontal error shake with a warning haptic.
pub fn shake(node: NodeId) {
    play_with_haptic(node, MotionKind::Shake, HapticStyle::Warning);
}

/// Repeating opacity / scale pulse (`period_ms` per cycle, phase-shifted by `delay_ms`).
pub fn pulse(node: NodeId, period_ms: u32, delay_ms: u32) {
    play(
        node,
        MotionKind::Pulse {
            period_ms,
            delay_ms,
            min_opacity: 0.3,
        },
    );
}

/// Scrolls `node`'s native scroll view to vertical offset `y` (clamped to its content). It goes
/// through the real `UIScrollView` / `ScrollView`, so delegates, live-scroll recycling and
/// parallax react exactly as they do to a finger.
pub fn scroll_to(node: NodeId, y: f32, animated: bool) {
    play(node, MotionKind::ScrollTo { y, animated });
}

/// Scrolls `node`'s native horizontal scroll view to horizontal offset `x` (clamped to its
/// content), used by paged carousels and horizontal rails.
pub fn scroll_to_x(node: NodeId, x: f32, animated: bool) {
    play(node, MotionKind::ScrollToX { x, animated });
}

/// Springs `node`'s compositor transform to `to`.
pub fn animate_to(node: NodeId, to: MotionTransform, spring: Spring) {
    play(node, MotionKind::Animate { to, spring });
}

/// Kinetic modifiers for any [`NodeBuilder`].
pub trait Kinetic<'a> {
    /// Spring-compresses the node on touch-down and springs it back on release.
    ///
    /// A native control (a `Button`) already runs the platform's own press animation, so this
    /// changes nothing there; it is plain tappable views that need asking.
    fn interactive_press(self) -> Self;

    /// [`Self::interactive_press`]. `spring` is not used and never was: a host presses on a spring
    /// of its own, and the command that asks it to has no room for another.
    ///
    /// For a press on a spring of your own, animate the node yourself:
    /// `animate(node).scale(PRESS_SCALE).spring(..)`, see [`animate`].
    #[deprecated(note = "the spring is ignored; use `interactive_press`, or `animate(node).scale(..).spring(..)` for a spring of your own")]
    fn press_spring(self, spring: Spring) -> Self;

    /// Cascading entrance for the `index`-th item: fade + 12pt rise + `0.97 → 1.0`, starting
    /// `index * stagger_ms` after the node first appears (and again whenever it is re-shown,
    /// e.g. after a filter change).
    fn entrance(self, index: usize, stagger_ms: u32) -> Self;
}

impl<'a> Kinetic<'a> for NodeBuilder<'a> {
    fn interactive_press(self) -> Self {
        // The hosts learn about press feedback the same way they learn about every other motion,
        // over the motion channel. The ring is left fully transparent because what this builder
        // promises is the compression, not a themed ring; `Tactile::touch_feedback` is the one
        // that draws a ring in the theme's colour.
        play(
            self.id(),
            MotionKind::TouchFeedback { style: scion_layout::motion::FeedbackStyle::Compress, color: 0 },
        );
        self
    }

    fn press_spring(self, _spring: Spring) -> Self {
        self.interactive_press()
    }

    fn entrance(self, index: usize, stagger_ms: u32) -> Self {
        self.entrance_stagger(index, stagger_ms)
    }
}

/// Declarative entrance / exit / layout-transition modifiers driving the retained
/// [`MotionEngine`]. Each enqueues a [`MotionRequest`] the platform host drains after the frame's
/// mutation ops: `.entering` plays once when the node first mounts, `.exiting` registers the exit
/// the host plays on the departed view when a rebuild removes the node, and `.layout_transition` registers
/// the FLIP spring the host plays when the node's layout rect changes.
pub trait MotionModifiers<'a> {
    /// Plays `preset` when this node first appears (fade/slide/zoom in).
    ///
    /// Content a rebuild brings back does not enter again; see [`Self::exiting`] for how the
    /// rebuilt node is recognized.
    #[track_caller]
    fn entering(self, preset: Preset) -> Self;
    /// Registers `preset` to play when this node goes: a rebuild leaves it out, or its key left a [`keyed`](UiContext::keyed) list.
    ///
    /// Rebuilt content is matched to what was there by position among siblings of the same kind,
    /// or by [`tag`](NodeBuilder::tag) when it has one. Give list items a distinct tag each:
    /// without one, removing the first item reads as removing the last.
    #[track_caller]
    fn exiting(self, preset: Preset) -> Self;
    /// Registers a FLIP spring so layout rect changes animate smoothly instead of snapping.
    fn layout_transition(self, spring: SpringConfig) -> Self;

    /// Makes this node draggable with a velocity-preserving release (spring snap or momentum
    /// decay). The host attaches a native pan recognizer; see [`PanMotionConfig`]. With
    /// [`after_long_press`](PanMotionConfig::after_long_press) a finger has to rest on it first, so that the page it is in
    /// still scrolls.
    fn on_pan_motion(self, config: PanMotionConfig) -> Self;

    /// Lets two fingers zoom this node, and turn it if the config says so, with a double tap that goes closer and back.
    /// Zoomed in, one finger moves it, and until then a finger is the page's. Give it the size of its place and clip that
    /// place: `scion_ui`'s `zoomable_image` does both. The drag is part of it, so do not add
    /// [`on_pan_motion`](Self::on_pan_motion). iOS and Android; in a browser the page itself is what two fingers zoom.
    fn on_zoom_motion(self, config: ZoomMotionConfig) -> Self;

    /// Links this scroll container's offset to derived channel animations on a target node
    /// (collapsing header, parallax hero, fade-in bar); see [`ScrollMotionBinding`]. Call it once for
    /// each target. Mark what only decorates as [`decorative`](ScrollMotionBinding::decorative).
    fn on_scroll_motion(self, binding: ScrollMotionBinding) -> Self;

    /// Moves this node along with `channel` of `source`, whatever moves that: a finger, the spring
    /// after it, or a [`Motion`]. Each stop maps values of `channel` to values of a channel here.
    ///
    /// ```no_run
    /// # use scion_core::NodeId;
    /// # use scion_ui::motion::{Channel, MotionModifiers, ScrollStop};
    /// # fn demo(cx: &mut scion_core::UiContext<'_>, sheet: NodeId) {
    /// // The backdrop clears as the sheet is dragged down.
    /// let clears = ScrollStop::new(Channel::Opacity, vec![0.0, 400.0], vec![1.0, 0.0]);
    /// cx.view(|_| {}).background(0x0000_0066).follows(sheet, Channel::TranslateY, vec![clears]);
    /// # }
    /// ```
    ///
    /// A motion of its own takes a property of this node over while it plays. To follow a node that
    /// follows another one itself, ask after that one did.
    fn follows(self, source: NodeId, channel: Channel, maps: Vec<ScrollStop>) -> Self;
}

impl<'a> MotionModifiers<'a> for NodeBuilder<'a> {
    #[track_caller]
    fn entering(self, preset: Preset) -> Self {
        scion_core::request_motion(MotionRequest::Enter { node: self.id(), preset });
        self.mark_motion_site()
    }

    #[track_caller]
    fn exiting(self, preset: Preset) -> Self {
        scion_core::request_motion(MotionRequest::Exit { node: self.id(), preset });
        self.mark_motion_site()
    }

    fn layout_transition(self, spring: SpringConfig) -> Self {
        scion_core::request_motion(MotionRequest::LayoutTransition { node: self.id(), spring });
        self
    }

    fn on_pan_motion(self, config: PanMotionConfig) -> Self {
        scion_core::request_motion(MotionRequest::PanMotion { node: self.id(), config });
        self
    }

    fn on_zoom_motion(self, config: ZoomMotionConfig) -> Self {
        scion_core::request_motion(MotionRequest::ZoomMotion { node: self.id(), config });
        self
    }

    fn on_scroll_motion(self, binding: ScrollMotionBinding) -> Self {
        scion_core::request_motion(MotionRequest::ScrollMotion { node: self.id(), binding });
        self
    }

    fn follows(self, source: NodeId, channel: Channel, maps: Vec<ScrollStop>) -> Self {
        scion_core::follow_motion(MotionLink::new(source, channel, self.id(), maps));
        self
    }
}

/// Mounts `items` with a cascading entrance: `build(cx, i, item)` mounts one item and returns
/// its builder; each item enters `stagger_ms` after the previous one.
pub fn staggered_entrance<T>(
    cx: &mut UiContext<'_>,
    items: &[T],
    stagger_ms: u32,
    mut build: impl for<'b, 'c> FnMut(&'b mut UiContext<'c>, usize, &T) -> NodeBuilder<'b>,
) {
    for (i, item) in items.iter().enumerate() {
        build(cx, i, item).entrance(i, stagger_ms);
    }
}

/// By when a figure has rolled out, whatever happened to its motion.
const ROLLED_MS: u64 = 1_000;

/// A rolling tabular counter: shows `format(value())`, and when the value changes the old figure rolls out as the new one rolls
/// in, from below when it grows and from above when it shrinks.
///
/// One line high, and as wide as the figure it shows. A screen reader reads the new figure and never the old one. Under reduced
/// motion one fades into the other.
pub fn animated_counter<'a>(
    cx: &'a mut UiContext<'_>,
    value: impl Fn() -> f64 + 'static,
    format: impl Fn(f64) -> String + 'static,
    style: TextStyle,
) -> NodeBuilder<'a> {
    let style = style.tabular();
    let left = cx.component_state(String::new());
    let last: Rc<Cell<Option<f64>>> = Rc::new(Cell::new(None));
    let rolls: Rc<Cell<u32>> = Rc::new(Cell::new(0));
    cx.zstack(move |cx| {
        let old = cx
            .text(String::new())
            .text_style(style)
            .max_lines(1)
            .a11y_hidden(true)
            .hidden(true)
            .reactive(move |patch| {
                let text = left.get();
                patch.set_hidden(text.is_empty());
                patch.set_text(text);
            })
            .id();
        cx.text(String::new()).text_style(style).max_lines(1).reactive(move |patch| {
            let v = value();
            let shown = last.replace(Some(v));
            patch.set_text(format(v));
            let Some(shown) = shown.filter(|shown| (shown - v).abs() > f64::EPSILON) else { return };
            left.set(format(shown));
            rolls.set(rolls.get().wrapping_add(1));
            let line = patch.frame().map_or(style.size, |frame| frame.height).max(1.0);
            let from = if v > shown { line } else { -line };
            let (state, roll) = (Rc::clone(&rolls), rolls.get());
            let gone = Rc::new(move || {
                if state.get() == roll && left.with_untracked(|left| !left.is_empty()) {
                    left.set(String::new());
                }
            });
            // Where nothing plays motions, in a test or an audit, no roll ever ends, and the old figure would stay.
            let late = Rc::clone(&gone);
            scion_core::after_ms(ROLLED_MS, move || late());
            let _ = parallel([
                animate(patch.id()).from_translate_y(from).translate_y(0.0).from_opacity(0.0).opacity(1.0),
                animate(old).from_translate_y(0.0).translate_y(-from).from_opacity(1.0).opacity(0.0),
            ])
            .on_complete(move |_| gone())
            .play();
        });
    })
    .tag(scion_core::native::CLIP)
}

/// A like toggle: outline heart that pops to a filled heart (`1.0 → 1.32 → 1.0`, medium
/// haptic) with a rolling count beside it. `base` is the count excluding the viewer.
pub fn like_burst<'a>(
    cx: &'a mut UiContext<'_>,
    liked: Signal<bool>,
    base: u64,
    theme: Theme,
) -> NodeBuilder<'a> {
    let heart: Rc<Cell<Option<NodeId>>> = Rc::new(Cell::new(None));
    let heart_for_tap = Rc::clone(&heart);
    cx.hstack(move |cx| {
        let id = cx
            .zstack(move |cx| {
                Icon::system("heart", 22.0, theme.ink_secondary)
                    .mount(cx)
                    .reactive(move |patch| patch.set_hidden(liked.get()));
                Icon::system("heart.fill", 22.0, theme.danger)
                    .mount(cx)
                    .reactive(move |patch| patch.set_hidden(!liked.get()));
            })
            .width(Dimension::Px(22.0))
            .height(Dimension::Px(22.0))
            .id();
        heart.set(Some(id));
        animated_counter(
            cx,
            move || (base + u64::from(liked.get())) as f64,
            |v| crate::blocks::compact_count(v as u64),
            TextStyle::label(theme),
        );
    })
    .tag("like-burst")
    .a11y_label("Like")
    .a11y_role(A11yRole::Button)
    .align_items(Align::Center)
    .gap(6.0)
    .min_height(theme.min_hit)
    .min_width(Dimension::Px(theme.min_hit))
    .interactive_press()
    .on_tap(move || {
        let now_liked = !liked.get_untracked();
        liked.set(now_liked);
        if let (true, Some(id)) = (now_liked, heart_for_tap.get()) {
            play_with_haptic(id, MotionKind::Pop { peak: LIKE_PEAK }, HapticStyle::Medium);
        }
    })
}

/// One action pill revealed by a [`swipe_action_row`].
#[derive(Clone)]
pub struct SwipeAction {
    label: String,
    symbol: String,
    fill: u32,
    on_tap: Rc<dyn Fn()>,
}

impl SwipeAction {
    /// An action with a label, platform symbol, and fill color (ink is derived for legibility).
    pub fn new(
        label: impl Into<String>,
        symbol: impl Into<String>,
        fill: u32,
        on_tap: impl Fn() + 'static,
    ) -> Self {
        Self {
            label: label.into(),
            symbol: symbol.into(),
            fill,
            on_tap: Rc::new(on_tap),
        }
    }

    /// "Archive" in the theme's info color.
    pub fn archive(theme: Theme, on_tap: impl Fn() + 'static) -> Self {
        Self::new("Archive", "archivebox.fill", theme.info, on_tap)
    }

    /// "Delete" in the theme's danger color.
    pub fn delete(theme: Theme, on_tap: impl Fn() + 'static) -> Self {
        Self::new("Delete", "trash.fill", theme.danger, on_tap)
    }

    /// "Favorite" in the theme's warning (amber) color.
    pub fn favorite(theme: Theme, on_tap: impl Fn() + 'static) -> Self {
        Self::new("Favorite", "star.fill", theme.warning, on_tap)
    }
}

impl std::fmt::Debug for SwipeAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SwipeAction")
            .field("label", &self.label)
            .finish_non_exhaustive()
    }
}

/// Width of each revealed action pill.
pub const SWIPE_ACTION_WIDTH: f32 = 76.0;

/// A row whose `content` slides left under a horizontal swipe to reveal `actions` (Archive,
/// Delete, Favorite…). Natively tracked with rubber-band resistance past the reveal width and a
/// haptic detent when the reveal crosses it; releases spring open or closed. VoiceOver reaches
/// the actions as ordinary buttons.
pub fn swipe_action_row<'a>(
    cx: &'a mut UiContext<'_>,
    actions: Vec<SwipeAction>,
    theme: Theme,
    content: impl FnOnce(&mut UiContext<'_>),
) -> NodeBuilder<'a> {
    let actions_width = SWIPE_ACTION_WIDTH * actions.len() as f32;
    // A pill is as wide as the finger pulls it. Where one word is wider, all of them show a larger symbol alone, and the word
    // is what a screen reader says.
    let caption = TextStyle::caption(theme).weight(700);
    let fit = Fit::of(cx.viewport());
    let has_words = actions.iter().all(|action| fit.word(&action.label, caption) <= SWIPE_ACTION_WIDTH);
    let content_id: Rc<Cell<Option<NodeId>>> = Rc::new(Cell::new(None));
    let content_slot = Rc::clone(&content_id);
    let row = cx
        .zstack(move |cx| {
            cx.hstack(move |cx| {
                for action in actions {
                    let ink = crate::blocks::ink_on(action.fill);
                    let run = Rc::clone(&action.on_tap);
                    let symbol = action.symbol.clone();
                    let label = action.label.clone();
                    cx.vstack(move |cx| {
                        Icon::system(symbol, if has_words { 20.0 } else { 28.0 }, ink).mount(cx);
                        if has_words {
                            cx.text(label).text_style(caption.color(ink));
                        }
                    })
                    .a11y_label(action.label)
                    .a11y_role(A11yRole::Button)
                    .justify_content(Justify::Center)
                    .align_items(Align::Center)
                    .gap(2.0)
                    .width(Dimension::Px(SWIPE_ACTION_WIDTH))
                    .height(Dimension::Percent(100.0))
                    .min_height(theme.min_hit)
                    .flex_shrink(0.0)
                    .background(action.fill)
                    .haptic(HapticStyle::Medium)
                    .on_tap(move || run());
                }
            })
            .justify_content(Justify::End)
            .width(Dimension::Percent(100.0))
            .height(Dimension::Percent(100.0));
            let id = cx
                .vstack(content)
                .background(theme.surface_elevated)
                .width(Dimension::Percent(100.0))
                .id();
            content_slot.set(Some(id));
        })
        .tag("swipe-action-row")
        .corner_radius(theme.radius_card.min(14.0))
        .width(Dimension::Percent(100.0));
    if let Some(content) = content_id.get() {
        play(
            row.id(),
            MotionKind::AttachSwipeRow {
                content,
                actions_width,
            },
        );
    }
    row
}

/// A scroll view with a stretchy parallax header: pulling down scales the `header` (anchored at
/// its top edge), scrolling up moves it at half speed while a compact bar with `title` fades in
/// over it. Everything tracks the native scroll offset at display rate.
///
/// Shorthand for [`ParallaxHeader::new`] with no room reserved in the compact bar.
pub fn parallax_scroll_header<'a>(
    cx: &'a mut UiContext<'_>,
    header_height: f32,
    title: impl Into<String>,
    theme: Theme,
    header: impl FnOnce(&mut UiContext<'_>),
    body: impl FnOnce(&mut UiContext<'_>),
) -> NodeBuilder<'a> {
    ParallaxHeader::new(header_height, title, theme).mount(cx, header, body)
}

/// A [`parallax_scroll_header`] that can keep room for the controls floating over it.
///
/// A screen whose media runs under the status bar usually floats a back control, and sometimes an
/// action or two, over the picture — they have to be reachable while the header is open. Once the
/// header collapses, those controls sit on top of the compact bar, and a title that starts at the
/// left edge ends up underneath the back control. [`room_for_chrome`](Self::room_for_chrome)
/// reserves that much space at **both** ends of the bar and centres the title between them, which
/// is where a native collapsing header puts it.
#[derive(Clone, Debug)]
pub struct ParallaxHeader {
    header_height: f32,
    title: String,
    theme: Theme,
    chrome: f32,
    collapsed: Option<Signal<bool>>,
}

impl ParallaxHeader {
    /// A header `header_height` points tall whose compact bar reads `title`.
    #[must_use]
    pub fn new(header_height: f32, title: impl Into<String>, theme: Theme) -> Self {
        Self { header_height, title: title.into(), theme, chrome: 0.0, collapsed: None }
    }

    /// Keeps `points` clear at each end of the compact bar for the controls floating over it, and
    /// centres the title in what is left.
    #[must_use]
    pub const fn room_for_chrome(mut self, points: f32) -> Self {
        self.chrome = points;
        self
    }

    /// Keeps `collapsed` true while the compact bar has taken the place of the header. What stands over both, such as the
    /// clock of the status bar, is on a picture before that and on the bar after it.
    #[must_use]
    pub const fn track_collapse(mut self, collapsed: Signal<bool>) -> Self {
        self.collapsed = Some(collapsed);
        self
    }

    /// Mounts the scroll view, its stretchy `header`, and the `body` under it.
    pub fn mount<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        header: impl FnOnce(&mut UiContext<'_>),
        body: impl FnOnce(&mut UiContext<'_>),
    ) -> NodeBuilder<'a> {
        parallax_header(cx, self, header, body)
    }
}

fn parallax_header<'a>(
    cx: &'a mut UiContext<'_>,
    settings: ParallaxHeader,
    header: impl FnOnce(&mut UiContext<'_>),
    body: impl FnOnce(&mut UiContext<'_>),
) -> NodeBuilder<'a> {
    let ParallaxHeader { header_height, title, theme, chrome, collapsed } = settings;
    // Over a header with controls on it the bar comes as the last of the header goes under it, and not before: a dark title on a
    // photograph cannot be read, and the controls stand there already.
    // It takes 16 points to come, and somebody may stop in the middle of them.
    const EARLY: f32 = 4.0;
    const LATE: f32 = 12.0;
    let bar_height = cx.viewport().safe_insets.top + theme.min_hit + 2.0 * theme.s;
    let full = (header_height - bar_height).max(EARLY);
    let ids: Rc<Cell<Option<(NodeId, NodeId, NodeId)>>> = Rc::new(Cell::new(None));
    let slot = Rc::clone(&ids);
    let root = cx
        .zstack(move |cx| {
            let mut header_id = None;
            let scroll = cx
                .scroll_view(ScrollAxis::Vertical, |cx| {
                    header_id = Some(
                        cx.zstack(header)
                            .tag("parallax-header")
                            .width(Dimension::Percent(100.0))
                            .height(Dimension::Px(header_height))
                            .id(),
                    );
                    cx.vstack(body).width(Dimension::Percent(100.0));
                })
                .width(Dimension::Percent(100.0))
                .height(Dimension::Percent(100.0));
            let scroll = match collapsed {
                Some(collapsed) => scroll
                    .tag(crate::virtualize::LIVE_SCROLL_TAG)
                    .on_event(scion_core::EventKind::Scroll, move |payload| {
                        if let scion_core::EventPayload::Scroll { y, .. } = payload {
                            collapsed.set_if_changed(y > full + EARLY);
                        }
                    }),
                None => scroll,
            }
            .id();
            let bar = cx
                .vstack(move |cx| {
                    // On an immersive screen the page owns the status-bar strip, so the bar that
                    // pins itself to the top edge keeps that strip clear itself; on a screen that
                    // has already padded the page down this is nothing at all.
                    cx.view(|_| {})
                        .tag(scion_layout::SAFE_TOP_IF_IMMERSIVE_TAG)
                        .width(Dimension::Percent(100.0))
                        .a11y_hidden(true);
                    cx.hstack(move |cx| {
                        cx.text(title)
                            // Between buttons it is as large as a bar has it.
                            .text_style(if chrome > 0.0 { TextStyle::title(theme).size(17.0).weight(600) } else { TextStyle::title(theme) })
                            // One line: the whole title stands large in the header that has scrolled away.
                            .max_lines(1)
                            .text_align(if chrome > 0.0 { TextAlign::Center } else { TextAlign::Start })
                            .flex_grow(1.0)
                            .min_width(Dimension::Px(0.0));
                    })
                    .align_items(Align::Center)
                    .min_height(theme.min_hit)
                    .padding(Insets {
                        top: theme.s,
                        bottom: theme.s,
                        left: theme.l + chrome,
                        right: theme.l + chrome,
                    })
                    .width(Dimension::Percent(100.0));
                })
                .tag("parallax-title-bar")
                .align_self(Align::Start)
                .background(theme.surface_elevated)
                .width(Dimension::Percent(100.0))
                .opacity(0.0)
                .id();
            if let Some(h) = header_id {
                slot.set(Some((scroll, h, bar)));
            }
        })
        .tag("parallax-scroll-header")
        .width(Dimension::Percent(100.0))
        .flex_grow(1.0)
        .min_height(Dimension::Px(0.0));
    if let Some((scroll, header, bar)) = ids.get() {
        play(
            scroll,
            MotionKind::AttachParallax {
                header,
                title: (chrome == 0.0).then_some(bar),
                header_height,
            },
        );
        if chrome > 0.0 {
            let fade = ScrollStop::new(Channel::Opacity, vec![full - EARLY, full + LATE], vec![0.0, 1.0]);
            let binding = ScrollMotionBinding::new(bar, ScrollAxis::Vertical, vec![fade]);
            scion_core::request_motion(MotionRequest::ScrollMotion { node: scroll, binding });
        }
    }
    root
}

/// A vertical scroller with the native rubber-band refresh control: pulling past the threshold
/// calls `on_refresh` (start async work and set `refreshing` to `true`); setting `refreshing`
/// back to `false` when the work completes springs the control closed.
pub fn pull_to_refresh<'a>(
    cx: &'a mut UiContext<'_>,
    refreshing: Signal<bool>,
    on_refresh: impl Fn() + 'static,
    body: impl FnOnce(&mut UiContext<'_>),
) -> NodeBuilder<'a> {
    cx.scroll_view(ScrollAxis::Vertical, body)
        .tag("pull-to-refresh")
        .refreshing(refreshing)
        .on_refresh(on_refresh)
}

/// Code that hands a press spring over is told that nobody takes it.
///
/// ```compile_fail
/// #![deny(deprecated)]
/// # use scion_ui::motion::{Kinetic, Spring};
/// # scion_core::Runtime::new().build(|cx| {
/// cx.view(|_| {}).press_spring(Spring::bouncy());
/// # });
/// ```
///
/// The same code compiles when the warning is let through, so that is what stopped it:
///
/// ```
/// #![allow(deprecated)]
/// # use scion_ui::motion::{Kinetic, Spring};
/// # scion_core::Runtime::new().build(|cx| {
/// cx.view(|_| {}).press_spring(Spring::bouncy());
/// # });
/// ```
#[cfg(doctest)]
struct APressSpringIsRefused;

#[cfg(test)]
mod tests {
    use super::*;
    use scion_core::{Runtime, Viewport};

    /// The figures of a counter that are on the screen: the text, how far from its line, and how opaque.
    fn figures(rt: &Runtime, host: &scion_core::MotionHost) -> Vec<(String, f32, f32)> {
        let seen = rt.nodes().filter(|(_, node)| node.text.as_deref().is_some_and(|text| !text.is_empty()) && !node.visibility.hidden);
        let mut seen: Vec<_> = seen
            .map(|(id, node)| {
                let pose = host.engine().pose(id);
                (node.text.clone().unwrap_or_default(), pose.map_or(0.0, |p| p.translate_y), pose.map_or(1.0, |p| p.opacity))
            })
            .collect();
        seen.sort_by(|a, b| a.0.cmp(&b.0));
        seen
    }

    /// The dark title of a page came while its photograph was still under it.
    #[test]
    fn a_bar_over_a_picture_comes_when_the_picture_has_gone() {
        let _ = scion_core::motion::drain_requests();
        let _ = scion_layout::motion::drain();
        let safe_insets = Insets { top: 62.0, ..Insets::ZERO };
        let mut rt = Runtime::with_viewport(Viewport { width: 402.0, height: 874.0, safe_insets, ..Viewport::default() });
        rt.build(|cx| {
            ParallaxHeader::new(460.0, "Coastal Portugal", Theme::light()).room_for_chrome(114.0).mount(cx, |_| {}, |_| {});
        });
        let _ = rt.flush_mutations();
        let parallax = scion_layout::motion::drain();
        assert!(parallax.iter().any(|c| matches!(c.kind, MotionKind::AttachParallax { title: None, .. })), "the host fades nothing itself");
        let fades = scion_core::motion::drain_requests().into_iter().find_map(|request| match request {
            MotionRequest::ScrollMotion { binding, .. } => Some(binding.maps),
            _ => None,
        });
        let bar = 62.0 + 44.0 + 2.0 * Theme::light().s;
        assert_eq!(fades.expect("a fade")[0].input, [460.0 - bar - 4.0, 460.0 - bar + 12.0]);
    }

    #[test]
    fn the_old_figure_of_a_counter_leaves_as_the_new_one_comes() {
        let _ = scion_core::drain_requests();
        let mut rt = Runtime::with_viewport(Viewport::default());
        let n = rt.create_signal(5i64);
        rt.build(|cx| {
            cx.screen(|cx| {
                animated_counter(cx, move || n.get() as f64, |v| format!("{v:.0}"), TextStyle::body(Theme::light()));
            });
        });
        let mut host = scion_core::MotionHost::new();
        let mut frame = |rt: &mut Runtime, ms: u64| {
            for _ in 0..2 {
                let _ = host.observe(&mut rt.flush_mutations());
                host.drain_requests();
            }
            host.advance(rt, ms);
            let _ = host.observe(&mut rt.flush_mutations());
            figures(rt, &host)
        };
        assert_eq!(frame(&mut rt, 16), [("5".to_owned(), 0.0, 1.0)], "nothing rolls on the first render");
        n.set(9);
        let seen = frame(&mut rt, 64);
        assert_eq!((seen.len(), &*seen[0].0, &*seen[1].0), (2, "5", "9"), "{seen:?}");
        assert!(seen[0].1 < 0.0 && seen[1].1 > 0.0, "up and out, and in from below: {seen:?}");
        assert!(seen[0].2 < 1.0 && seen[1].2 > 0.0 && seen[1].2 < 1.0, "{seen:?}");
        n.set(2);
        let seen = frame(&mut rt, 64);
        assert!(seen.iter().any(|(text, y, _)| text == "9" && *y > 0.0) && seen.iter().any(|(text, y, _)| text == "2" && *y < 0.0), "{seen:?}");
        let seen = frame(&mut rt, 2000);
        assert_eq!(seen, [("2".to_owned(), 0.0, 1.0)], "one figure at rest");
    }

    #[test]
    fn the_pinned_title_bar_clears_the_status_bar_on_an_immersive_screen() {
        // The parallax header is an edge-to-edge pattern: its cover runs under the status bar, so
        // the compact bar that fades in over it would too, and the title would sit in the notch.
        let _ = scion_layout::motion::drain();
        let vp = scion_core::Viewport {
            width: 375.0,
            height: 812.0,
            safe_insets: scion_core::Insets { top: 47.0, bottom: 34.0, left: 0.0, right: 0.0 },
            ..scion_core::Viewport::default()
        };
        for (tag, clear) in [(Some(scion_layout::SAFE_SIDES_TAG), true), (None, false)] {
            let mut rt = Runtime::with_viewport(vp);
            rt.build(|cx| {
                let screen = cx.screen(|cx| {
                    parallax_scroll_header(cx, 220.0, "Kyoto", Theme::light(), |_| {}, |_| {});
                });
                let screen = match tag {
                    Some(tag) => screen.tag(tag),
                    None => screen,
                };
                screen.width(Dimension::Percent(100.0)).height(Dimension::Percent(100.0));
            });
            let title = rt
                .nodes()
                .find(|(_, n)| n.text.as_deref() == Some("Kyoto"))
                .map(|(id, _)| id)
                .expect("the bar's title");
            let mut layout = scion_layout::LayoutEngine::new();
            let _ = rt.flush_mutations();
            let _ = layout.compute(&mut rt, &mut scion_layout::MockTextMeasurer::new());
            let frame = layout.frame(title).expect("a frame for the title");
            assert!(
                frame.y >= vp.safe_insets.top - 0.5,
                "an {} screen put the title at {:.1}pt, under the {:.1}pt status bar",
                if clear { "immersive" } else { "ordinary" },
                frame.y,
                vp.safe_insets.top
            );
        }
        let _ = scion_layout::motion::drain();
    }

    #[test]
    fn rows_and_headers_attach_native_behaviours() {
        let _ = scion_layout::motion::drain();
        let mut rt = Runtime::with_viewport(Viewport::default());
        let theme = Theme::light();
        rt.build(|cx| {
            cx.screen(|cx| {
                swipe_action_row(
                    cx,
                    vec![SwipeAction::archive(theme, || {}), SwipeAction::delete(theme, || {})],
                    theme,
                    |cx| {
                        cx.text("Row");
                    },
                );
                parallax_scroll_header(cx, 220.0, "Title", theme, |_| {}, |_| {});
            });
        });
        let cmds = scion_layout::motion::drain();
        assert!(cmds.iter().any(|c| matches!(c.kind, MotionKind::AttachSwipeRow { actions_width, .. } if (actions_width - 152.0).abs() < 0.1)));
        assert!(cmds.iter().any(|c| matches!(c.kind, MotionKind::AttachParallax { header_height, title: Some(_), .. } if (header_height - 220.0).abs() < 0.1)));
    }

    #[test]
    fn a_backdrop_follows_the_sheet_it_belongs_to_through_a_drag_and_a_rebuild() {
        use scion_core::{MotionHost, PanPhase, PanSample};
        let build = |rt: &mut Runtime, clear_at: f32| {
            rt.build(|cx| {
                let mut ids = (NodeId::default(), NodeId::default());
                cx.screen(|cx| {
                    let config = PanMotionConfig::new(PanMotionAxis::Y).bounds_y(0.0, 400.0).snap_y(vec![0.0, 400.0]);
                    ids.0 = cx.view(|_| {}).on_pan_motion(config).id();
                    let clears = ScrollStop::new(Channel::Opacity, vec![0.0, clear_at], vec![1.0, 0.0]);
                    ids.1 = cx.view(|_| {}).follows(ids.0, Channel::TranslateY, vec![clears]).id();
                });
                ids
            })
        };
        let mut rt = Runtime::with_viewport(Viewport::default());
        let mut host = MotionHost::new();
        let (sheet, backdrop) = build(&mut rt, 400.0);
        host.observe(&mut rt.flush_mutations());
        host.advance(&mut rt, 16);
        let drag = |host: &mut MotionHost, rt: &mut Runtime, sheet, ty| {
            for (phase, ty) in [(PanPhase::Began, 0.0), (PanPhase::Changed, ty)] {
                host.push_pan_sample(PanSample { node: sheet, phase, tx: 0.0, ty, vx: 0.0, vy: 0.0 });
            }
            host.advance(rt, 16);
        };
        let opacity = |host: &MotionHost, node| host.engine().pose(node).map(|pose| pose.opacity);
        drag(&mut host, &mut rt, sheet, 100.0);
        assert_eq!(opacity(&host, backdrop), Some(0.75));

        // The new tree reuses the ids, and says something else about them.
        let mut fresh = Runtime::with_viewport(Viewport::default());
        let (sheet, backdrop) = build(&mut fresh, 200.0);
        let _ = host.begin_rebuild(&rt, &fresh);
        host.observe(&mut fresh.flush_mutations());
        let _ = host.finish_rebuild(&fresh);
        host.advance(&mut fresh, 16);
        assert_eq!(opacity(&host, backdrop), Some(1.0), "the new sheet is at rest");
        drag(&mut host, &mut fresh, sheet, 100.0);
        assert_eq!(opacity(&host, backdrop), Some(0.5));
    }

    /// `.interactive_press()` is the most-recommended motion builder in the generated docs and the
    /// agent skills, and it is reached 47 times across the framework and its applications. It has
    /// to reach a host, the way every other motion builder does: through the motion channel.
    #[test]
    fn a_pressed_node_asks_a_host_for_press_feedback() {
        let _ = scion_layout::motion::drain();
        let mut rt = Runtime::with_viewport(Viewport::default());
        let pressed = rt.build(|cx| cx.view(|_| {}).interactive_press().id());
        let cmds = scion_layout::motion::drain();
        assert!(
            cmds.iter().any(|c| c.node == pressed),
            "interactive_press queued nothing for a host to do: {cmds:?}"
        );
    }
}
