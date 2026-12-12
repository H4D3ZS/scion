//! Native kinetic motion and signature micro-interactions (`scion_ui::motion`).
//!
//! Every effect here runs on the OS compositor: `scion_ui` only *describes* motion, as a
//! [`MotionCommand`] queued for the platform mounter, or as node state the mounter reads (spring
//! press, staggered entrance). iOS plays them with Core Animation keyframes and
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
    Signal, UiContext,
};
pub use scion_layout::motion::{MotionCommand, MotionKind, MotionTransform, Spring};

// Canonical Rust-driven motion engine (`scion::motion::*`). `MotionTransform` is intentionally not
// re-exported here — the layout one above keeps that name; reach the engine transform via
// `scion_core::MotionTransform` when needed.
pub use scion_core::motion::{
    flip_delta, pan_release, Channel, Curve, Decay, DerivedMotion, Driver, Extrapolate,
    FrameRateHint, MotionBatch, MotionClock, MotionColor, MotionEngine, MotionFrame, MotionPriority,
    MotionRequest, PanMotionAxis, PanMotionConfig, Preset, PresetTrack, ReduceMotionPolicy,
    ReleasePhysics, RepeatCount, ResolvedPreset, ScrollMotionBinding, ScrollStop, SpringConfig,
    Timing, TrackId,
};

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

/// Springs `node`'s compositor transform to `to`.
pub fn animate_to(node: NodeId, to: MotionTransform, spring: Spring) {
    play(node, MotionKind::Animate { to, spring });
}

/// Kinetic modifiers for any [`NodeBuilder`].
pub trait Kinetic<'a> {
    /// Spring-compresses the control to `0.96` on touch-down and springs it back on release
    /// (the platform press animator honors the node's spring).
    fn interactive_press(self) -> Self;

    /// Same as [`Self::interactive_press`] with a specific spring.
    fn press_spring(self, spring: Spring) -> Self;

    /// Cascading entrance for the `index`-th item: fade + 12pt rise + `0.97 → 1.0`, starting
    /// `index * stagger_ms` after the node first appears (and again whenever it is re-shown,
    /// e.g. after a filter change).
    fn entrance(self, index: usize, stagger_ms: u32) -> Self;
}

impl<'a> Kinetic<'a> for NodeBuilder<'a> {
    fn interactive_press(self) -> Self {
        self.press_spring(Spring::snappy())
    }

    fn press_spring(self, spring: Spring) -> Self {
        self.spring(spring.physical())
    }

    fn entrance(self, index: usize, stagger_ms: u32) -> Self {
        self.entrance_stagger(index, stagger_ms)
    }
}

/// Declarative entrance / exit / layout-transition modifiers driving the retained
/// [`MotionEngine`]. Each enqueues a [`MotionRequest`] the platform host drains after the frame's
/// mutation ops: `.entering` plays once when the node first mounts, `.exiting` registers the exit
/// the host plays from the ghost pool when the node is removed, and `.layout_transition` registers
/// the FLIP spring the host plays when the node's layout rect changes.
pub trait MotionModifiers<'a> {
    /// Plays `preset` when this node first appears (fade/slide/zoom in).
    fn entering(self, preset: Preset) -> Self;
    /// Registers `preset` to play (from the host ghost pool) when this node is removed.
    fn exiting(self, preset: Preset) -> Self;
    /// Registers a FLIP spring so layout rect changes animate smoothly instead of snapping.
    fn layout_transition(self, spring: SpringConfig) -> Self;

    /// Makes this node draggable with a velocity-preserving release (spring snap or momentum
    /// decay). The host attaches a native pan recognizer; see [`PanMotionConfig`].
    fn on_pan_motion(self, config: PanMotionConfig) -> Self;

    /// Links this scroll container's offset to derived channel animations on a target node
    /// (collapsing header, parallax hero, fade-in bar); see [`ScrollMotionBinding`].
    fn on_scroll_motion(self, binding: ScrollMotionBinding) -> Self;
}

impl<'a> MotionModifiers<'a> for NodeBuilder<'a> {
    fn entering(self, preset: Preset) -> Self {
        scion_core::request_motion(MotionRequest::Enter { node: self.id(), preset });
        self
    }

    fn exiting(self, preset: Preset) -> Self {
        scion_core::request_motion(MotionRequest::Exit { node: self.id(), preset });
        self
    }

    fn layout_transition(self, spring: SpringConfig) -> Self {
        scion_core::request_motion(MotionRequest::LayoutTransition { node: self.id(), spring });
        self
    }

    fn on_pan_motion(self, config: PanMotionConfig) -> Self {
        scion_core::request_motion(MotionRequest::PanMotion { node: self.id(), config });
        self
    }

    fn on_scroll_motion(self, binding: ScrollMotionBinding) -> Self {
        scion_core::request_motion(MotionRequest::ScrollMotion { node: self.id(), binding });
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

/// A rolling tabular counter: re-renders `format(value())` whenever signals read in `value`
/// change, rolling the new digits in from below when the value grows and from above when it
/// shrinks.
pub fn animated_counter<'a>(
    cx: &'a mut UiContext<'_>,
    value: impl Fn() -> f64 + 'static,
    format: impl Fn(f64) -> String + 'static,
    style: TextStyle,
) -> NodeBuilder<'a> {
    let last: Rc<Cell<Option<f64>>> = Rc::new(Cell::new(None));
    cx.text(String::new())
        .text_style(style.tabular())
        .reactive(move |patch| {
            let v = value();
            if let Some(prev) = last.get()
                && (prev - v).abs() > f64::EPSILON
            {
                play(patch.id(), MotionKind::RollText { up: v > prev });
            }
            last.set(Some(v));
            patch.set_text(format(v));
        })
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
                        Icon::system(symbol, 20.0, ink).mount(cx);
                        cx.text(label)
                            .text_style(TextStyle::caption(theme).weight(700).color(ink));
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
pub fn parallax_scroll_header<'a>(
    cx: &'a mut UiContext<'_>,
    header_height: f32,
    title: impl Into<String>,
    theme: Theme,
    header: impl FnOnce(&mut UiContext<'_>),
    body: impl FnOnce(&mut UiContext<'_>),
) -> NodeBuilder<'a> {
    let title = title.into();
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
                .height(Dimension::Percent(100.0))
                .id();
            let bar = cx
                .hstack(move |cx| {
                    cx.text(title)
                        .text_style(TextStyle::title(theme))
                        .flex_grow(1.0);
                })
                .tag("parallax-title-bar")
                .align_items(Align::Center)
                .align_self(Align::Start)
                .min_height(theme.min_hit)
                .padding(Insets::symmetric(theme.s, theme.l))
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
                title: Some(bar),
                header_height,
            },
        );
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

#[cfg(test)]
mod tests {
    use super::*;
    use scion_core::{Runtime, Viewport};

    #[test]
    fn counter_rolls_up_and_down() {
        let _ = scion_layout::motion::drain();
        let mut rt = Runtime::with_viewport(Viewport::default());
        let n = rt.create_signal(5i64);
        rt.build(|cx| {
            cx.screen(|cx| {
                animated_counter(cx, move || n.get() as f64, |v| format!("{v:.0}"), TextStyle::body(Theme::light()));
            });
        });
        let _ = rt.flush_mutations();
        assert!(scion_layout::motion::drain().is_empty(), "no roll on first render");
        n.set(9);
        let _ = rt.flush_mutations();
        let rolled = scion_layout::motion::drain();
        assert!(matches!(rolled.as_slice(), [MotionCommand { kind: MotionKind::RollText { up: true }, .. }]));
        n.set(2);
        let _ = rt.flush_mutations();
        assert!(matches!(
            scion_layout::motion::drain().as_slice(),
            [MotionCommand { kind: MotionKind::RollText { up: false }, .. }]
        ));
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
}
