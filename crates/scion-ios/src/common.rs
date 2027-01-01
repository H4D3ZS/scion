//! Platform-independent helpers for `scion-ios`: RGBA color conversion, UIKit font weights,
//! Dynamic Type scaling, viewport normalization, parent-relative frame resolution, and
//! main-thread event queue marshaling.
//!
//! This module is 100% safe Rust and compiles on all host platforms for unit testing.

use std::collections::{HashMap, VecDeque};

use scion_core::{
    A11yRole, A11yState, A11yTree, ControlStyle, EventPayload, Frame, HandlerId, Insets, MutationOp,
    NodeId, Runtime, SpringConfig, Viewport, WidgetKind,
};
use scion_layout::{LayoutEngine, TextMeasurer};

/// Normalized sRGB + alpha color components in `0.0..=1.0` for `UIColor`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RgbaColor {
    /// Red channel in `0.0..=1.0`.
    pub r: f64,
    /// Green channel in `0.0..=1.0`.
    pub g: f64,
    /// Blue channel in `0.0..=1.0`.
    pub b: f64,
    /// Alpha channel in `0.0..=1.0`.
    pub a: f64,
}

/// Converts a packed `0xRRGGBBAA` color into normalized `UIColor` channel floats (`0.0..=1.0`).
#[inline]
pub fn rgba_u32_to_components(rgba: u32) -> RgbaColor {
    let r = ((rgba >> 24) & 0xFF) as f64 / 255.0;
    let g = ((rgba >> 16) & 0xFF) as f64 / 255.0;
    let b = ((rgba >> 8) & 0xFF) as f64 / 255.0;
    let a = (rgba & 0xFF) as f64 / 255.0;
    RgbaColor { r, g, b, a }
}

/// Maps CSS numeric font weight (`100..=900`) to Apple's `UIFontWeight` floating-point scale.
#[inline]
pub fn css_weight_to_uikit_weight(weight: u16) -> f64 {
    match weight {
        0..=149 => -0.8,    // UIFontWeightUltraLight
        150..=249 => -0.6,  // UIFontWeightThin
        250..=349 => -0.4,  // UIFontWeightLight
        350..=449 => 0.0,   // UIFontWeightRegular
        450..=549 => 0.23,  // UIFontWeightMedium
        550..=649 => 0.3,   // UIFontWeightSemibold
        650..=749 => 0.4,   // UIFontWeightBold
        750..=849 => 0.56,  // UIFontWeightHeavy
        _ => 0.62,          // UIFontWeightBlack
    }
}

/// `weight` for someone who has Bold Text on: a step up for what is regular, less for what is bold already, as
/// the system's own text does it.
#[must_use]
pub fn bolder(weight: u16) -> u16 {
    match weight {
        0..=399 => weight + 200,
        400..=599 => weight.max(500) + 100,
        _ => (weight + 100).min(900),
    }
}

/// Maps an Apple `UIContentSizeCategory` identifier string to a Dynamic Type `font_scale` multiplier.
///
/// The size of body text at that setting over the 17 points of the default one, from the Dynamic Type
/// tables of Apple's Human Interface Guidelines (Typography). Apple lets its headings grow by less; a text
/// style that should do so has a cap of its own (`scion:cap=`).
pub fn content_size_category_to_font_scale(category: &str) -> f32 {
    let body = match category {
        "UICTContentSizeCategoryXS" => 14.0,
        "UICTContentSizeCategoryS" => 15.0,
        "UICTContentSizeCategoryM" => 16.0,
        "UICTContentSizeCategoryXL" => 19.0,
        "UICTContentSizeCategoryXXL" => 21.0,
        "UICTContentSizeCategoryXXXL" => 23.0,
        "UICTContentSizeCategoryAccessibilityM" => 28.0,
        "UICTContentSizeCategoryAccessibilityL" => 33.0,
        "UICTContentSizeCategoryAccessibilityXL" => 40.0,
        "UICTContentSizeCategoryAccessibilityXXL" => 47.0,
        "UICTContentSizeCategoryAccessibilityXXXL" => 53.0,
        // `UICTContentSizeCategoryL`, `_UICTContentSizeCategoryUnspecified`, and one that is new.
        _ => 17.0,
    };
    body / 17.0
}

/// Sanitizes raw UIKit window/screen metrics into a valid [`Viewport`].
pub fn normalize_viewport(
    width: f32,
    height: f32,
    scale_factor: f32,
    font_scale: f32,
    dark_mode: bool,
    safe_insets: Insets,
    keyboard_height: f32,
) -> Viewport {
    let clean_pos = |v: f32, fallback: f32| {
        if v.is_finite() && v > 0.0 { v } else { fallback }
    };
    let clean_non_neg = |v: f32| {
        if v.is_finite() && v > 0.0 { v } else { 0.0 }
    };
    Viewport {
        width: clean_pos(width, 375.0),
        height: clean_pos(height, 812.0),
        scale_factor: clean_pos(scale_factor, 2.0),
        font_scale: clean_pos(font_scale, 1.0),
        dark_mode,
        safe_insets: Insets {
            top: clean_non_neg(safe_insets.top),
            bottom: clean_non_neg(safe_insets.bottom),
            left: clean_non_neg(safe_insets.left),
            right: clean_non_neg(safe_insets.right),
        },
        keyboard_height: clean_non_neg(keyboard_height),
        ..Viewport::default()
    }
}

/// Converts absolute screen-space [`Frame`]s emitted by `scion-layout` into parent-relative
/// local frames required by `UIView::setFrame(CGRect)`.
#[derive(Clone, Debug, Default)]
pub struct FrameResolver {
    parent_of: HashMap<NodeId, NodeId>,
    children_of: HashMap<NodeId, Vec<NodeId>>,
    abs_frames: HashMap<NodeId, Frame>,
}

impl FrameResolver {
    /// Creates an empty [`FrameResolver`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Records `child` as a subview of `parent` and returns `child`'s updated parent-relative
    /// frame if `child` already has a screen-space frame.
    pub fn attach(&mut self, parent: NodeId, child: NodeId) -> Option<Frame> {
        if let Some(old_parent) = self.parent_of.insert(child, parent)
            && let Some(list) = self.children_of.get_mut(&old_parent) {
                list.retain(|&c| c != child);
            }
        // It is in no list now: every list has the children that say so in `parent_of`. To look for it would be to walk over all of them.
        self.children_of.entry(parent).or_default().push(child);
        self.local_frame(child)
    }

    /// Detaches `child` from `parent`.
    pub fn detach(&mut self, parent: NodeId, child: NodeId) {
        if self.parent_of.get(&child) == Some(&parent) {
            self.parent_of.remove(&child);
        }
        if let Some(list) = self.children_of.get_mut(&parent) {
            list.retain(|&c| c != child);
        }
    }

    /// Removes all tracking state for a destroyed node.
    pub fn remove(&mut self, id: NodeId) {
        if let Some(parent) = self.parent_of.remove(&id)
            && let Some(list) = self.children_of.get_mut(&parent) {
                list.retain(|&c| c != id);
            }
        if let Some(children) = self.children_of.remove(&id) {
            for child in children {
                self.parent_of.remove(&child);
            }
        }
        self.abs_frames.remove(&id);
    }

    /// Stores `id`'s new screen-space `abs_frame` and returns `(local_frame, direct_child_updates)`
    /// so `id` and any already-positioned direct children maintain exact parent-relative coordinates.
    pub fn set_abs_frame(&mut self, id: NodeId, abs_frame: Frame) -> (Frame, Vec<(NodeId, Frame)>) {
        self.abs_frames.insert(id, abs_frame);
        let local = self.local_frame(id).unwrap_or(abs_frame);

        let mut child_updates = Vec::new();
        if let Some(children) = self.children_of.get(&id) {
            for &child in children {
                if let Some(child_local) = self.local_frame(child) {
                    child_updates.push((child, child_local));
                }
            }
        }
        (local, child_updates)
    }

    /// Computes `id`'s parent-relative [`Frame`] from stored screen-space frames.
    pub fn local_frame(&self, id: NodeId) -> Option<Frame> {
        let abs = *self.abs_frames.get(&id)?;
        let (px, py) = self
            .parent_of
            .get(&id)
            .and_then(|pid| self.abs_frames.get(pid))
            .map(|pf| (pf.x, pf.y))
            .unwrap_or((0.0, 0.0));
        Some(Frame {
            x: abs.x - px,
            y: abs.y - py,
            width: abs.width,
            height: abs.height,
        })
    }
}

/// Which nodes animate their layout changes, and the parent-relative frame each was last given.
#[derive(Clone, Debug, Default)]
pub struct FlipTracker {
    springs: HashMap<NodeId, SpringConfig>,
    previous: HashMap<NodeId, Frame>,
}

impl FlipTracker {
    /// Animates `id`'s layout changes with `spring` from now on. `current` is the frame it already
    /// has: a mount applies frames before it registers transitions, and without it the node's first
    /// move would have nothing to start from.
    pub fn register(&mut self, id: NodeId, spring: SpringConfig, current: Option<Frame>) {
        self.springs.insert(id, spring);
        if let Some(frame) = current {
            self.previous.insert(id, frame);
        }
    }

    /// Records `id`'s new frame. Returns the frame it had and the spring to play when it is
    /// registered and the change is visible.
    pub fn moved(&mut self, id: NodeId, next: Frame) -> Option<(Frame, SpringConfig)> {
        let &spring = self.springs.get(&id)?;
        let old = self.previous.insert(id, next)?;
        let moved = (old.x - next.x).abs() > 0.5
            || (old.y - next.y).abs() > 0.5
            || (old.width - next.width).abs() > 0.5
            || (old.height - next.height).abs() > 0.5;
        moved.then_some((old, spring))
    }

    /// The registered springs.
    #[must_use]
    pub const fn springs(&self) -> &HashMap<NodeId, SpringConfig> {
        &self.springs
    }

    /// Forgets a destroyed node.
    pub fn remove(&mut self, id: NodeId) {
        self.springs.remove(&id);
        self.previous.remove(&id);
    }

    /// Forgets every node.
    pub fn clear(&mut self) {
        self.springs.clear();
        self.previous.clear();
    }
}

/// A view's transform (`a b c d tx ty`) and opacity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// `CGAffineTransform` components in declaration order.
    pub matrix: [f64; 6],
    /// Opacity.
    pub alpha: f64,
}

impl Pose {
    /// This pose scaled by `by` about the view's centre.
    #[must_use]
    pub fn scaled(self, by: f64) -> Self {
        let [a, b, c, d, tx, ty] = self.matrix;
        Self {
            matrix: [a * by, b * by, c * by, d * by, tx, ty],
            ..self
        }
    }

    /// The transform that takes [`Self::scaled`] back off a view that rested in this pose and now
    /// is in `shown`, leaving it where it has moved to. `None` when it no longer shows the scale.
    #[must_use]
    pub fn unscaled(self, by: f64, shown: Self) -> Option<[f64; 6]> {
        let scaled = self.scaled(by).matrix;
        let still = scaled[..4]
            .iter()
            .zip(&shown.matrix[..4])
            .all(|(&x, &y)| near(x, y));
        let [a, b, c, d, ..] = self.matrix;
        still.then_some([a, b, c, d, shown.matrix[4], shown.matrix[5]])
    }

    /// This pose under a finger: scaled to 0.96 about the view's centre, at 0.85 of its opacity.
    #[must_use]
    pub fn pressed(self) -> Self {
        Self {
            alpha: self.alpha * 0.85,
            ..self.scaled(0.96)
        }
    }

    /// What to put back when the finger lifts off a view that rested in this pose and now is in
    /// `shown`. A part that no longer shows its pressed value was changed during the press and
    /// keeps the change.
    #[must_use]
    pub fn release(self, shown: Self) -> (Option<[f64; 6]>, Option<f64>) {
        (
            self.unscaled(0.96, shown),
            near(self.pressed().alpha, shown.alpha).then_some(self.alpha),
        )
    }
}

/// Equal up to the single precision layers store opacity in.
fn near(x: f64, y: f64) -> bool {
    (x - y).abs() < 1e-3
}

/// Where one VoiceOver swipe moves a slider that is at `value`: a tenth of its range, as UIKit moves
/// it, and at least one step, since a smaller move would snap back.
#[must_use]
pub fn nudged(slider: &ControlStyle, value: f32, up: bool) -> f32 {
    let by = ((slider.max - slider.min) / 10.0).max(slider.step);
    slider.snap(if up { value + by } else { value - by })
}

/// What VoiceOver says of a node's [`A11yState`], next to the trait of its role.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpokenState<'a> {
    /// It is switched on and off, so VoiceOver reads a [`Self::value`] of `1` or `0` as "on" or
    /// "off" in the user's language.
    pub toggle: bool,
    /// It is the current one of several.
    pub selected: bool,
    /// Read after the name.
    pub value: Option<&'a str>,
}

impl<'a> SpokenState<'a> {
    /// How a node with `role` in `state` is read.
    #[must_use]
    pub fn new(role: A11yRole, state: &'a A11yState) -> Self {
        // UIKit has no radio button: the chosen one is the selected one.
        let radio = role == A11yRole::Radio;
        let on = state.checked.filter(|_| !radio);
        Self {
            toggle: on.is_some() || matches!(role, A11yRole::Switch | A11yRole::Checkbox),
            selected: state.selected == Some(true) || (radio && state.checked == Some(true)),
            value: on.map(|on| if on { "1" } else { "0" }).or(state.value.as_deref()),
        }
    }
}

/// UIKit container grouping for non-leaf accessibility containers (`UIAccessibilityContainerType`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum IosA11yContainer {
    /// No special container grouping.
    #[default]
    None,
    /// Semantic container (`UIAccessibilityContainerTypeSemanticGroup`) — sheets, dialogs, alerts,
    /// labeled containers whose children remain VoiceOver-navigable.
    SemanticGroup,
    /// List container (`UIAccessibilityContainerTypeList`).
    List,
}

/// Resolved UIKit accessibility tree flags for one mounted view.
///
/// Kept pure so VoiceOver container/leaf/modal/hidden semantics are unit-tested on the host.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IosA11yNode {
    /// `UIView.isAccessibilityElement`: leaf/atomic element (hides subviews from VoiceOver).
    pub is_element: bool,
    /// `UIView.accessibilityElementsHidden`: hides this view and its subviews from VoiceOver.
    pub elements_hidden: bool,
    /// `UIView.accessibilityViewIsModal`: traps VoiceOver inside this view while visible.
    pub is_modal: bool,
    /// `UIAccessibilityContainerType` for non-leaf containers.
    pub container: IosA11yContainer,
}

impl IosA11yNode {
    /// Resolves how UIKit should expose a view of `kind` with the given accessibility metadata.
    ///
    /// Crucially, containers (`View`, `Screen`, `ScrollView`, `LazyList`) that hold navigable
    /// children (overlays, modals, sheets, dialogs, lists, alert containers, plain labeled boxes)
    /// NEVER set `is_element = true`, because UIKit hides all subviews of an accessibility element.
    #[must_use]
    pub fn resolve(
        kind: WidgetKind,
        role: A11yRole,
        tree: A11yTree,
        is_overlay: bool,
        has_label: bool,
    ) -> Self {
        match tree {
            A11yTree::Hidden => Self {
                is_element: false,
                elements_hidden: true,
                is_modal: false,
                container: IosA11yContainer::None,
            },
            A11yTree::Group => Self {
                is_element: true,
                elements_hidden: false,
                is_modal: false,
                container: IosA11yContainer::None,
            },
            A11yTree::Modal => Self {
                is_element: false,
                elements_hidden: false,
                is_modal: true,
                container: IosA11yContainer::SemanticGroup,
            },
            A11yTree::Auto => {
                if is_overlay {
                    return Self {
                        is_element: false,
                        elements_hidden: false,
                        is_modal: true,
                        container: IosA11yContainer::SemanticGroup,
                    };
                }
                let is_container = matches!(
                    kind,
                    WidgetKind::Screen | WidgetKind::View | WidgetKind::ScrollView | WidgetKind::LazyList
                );
                if is_container {
                    let atomic_role = matches!(
                        role,
                        A11yRole::Button
                            | A11yRole::Header
                            | A11yRole::Text
                            | A11yRole::Image
                            | A11yRole::Link
                            | A11yRole::Tab
                            | A11yRole::Switch
                            | A11yRole::Checkbox
                            | A11yRole::Radio
                            | A11yRole::Slider
                    );
                    if atomic_role {
                        Self {
                            is_element: true,
                            elements_hidden: false,
                            is_modal: false,
                            container: IosA11yContainer::None,
                        }
                    } else {
                        let container = if role == A11yRole::List || kind == WidgetKind::LazyList {
                            IosA11yContainer::List
                        } else if role == A11yRole::Alert || has_label {
                            IosA11yContainer::SemanticGroup
                        } else {
                            IosA11yContainer::None
                        };
                        Self {
                            is_element: false,
                            elements_hidden: false,
                            is_modal: false,
                            container,
                        }
                    }
                } else {
                    let is_element = match kind {
                        WidgetKind::Image => has_label || role == A11yRole::Image,
                        WidgetKind::Shimmer | WidgetKind::MetalSurface => has_label || role != A11yRole::None,
                        _ => true,
                    };
                    Self {
                        is_element,
                        elements_hidden: false,
                        is_modal: false,
                        container: IosA11yContainer::None,
                    }
                }
            }
        }
    }
}

/// A native UIKit control event queued for deterministic dispatch into `scion-core`.
#[derive(Clone, Debug, PartialEq)]
pub struct PendingEvent {
    /// Registered Rust handler ID from `MutationOp::BindEvent`.
    pub handler_id: HandlerId,
    /// Typed event payload (`EventPayload::Click`, `EventPayload::Text`, etc.).
    pub payload: EventPayload,
}

/// FIFO queue marshaling UIKit target-action callbacks into [`Runtime::dispatch_event`].
#[derive(Clone, Debug, Default)]
pub struct EventQueue {
    events: VecDeque<PendingEvent>,
}

impl EventQueue {
    /// Creates an empty [`EventQueue`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Enqueues a native control event.
    pub fn push(&mut self, handler_id: HandlerId, payload: EventPayload) {
        self.events.push_back(PendingEvent {
            handler_id,
            payload,
        });
    }

    /// Returns the number of queued events awaiting dispatch.
    #[inline]
    pub fn len(&self) -> usize {
        self.events.len()
    }

    /// Returns `true` when no events are queued.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// Drains all queued events in FIFO order.
    pub fn drain_all(&mut self) -> Vec<PendingEvent> {
        self.events.drain(..).collect()
    }

    /// Dispatches all queued events into `runtime`, returning the number of handled events.
    pub fn flush_into(&mut self, runtime: &mut Runtime) -> usize {
        let mut dispatched = 0;
        while let Some(ev) = self.events.pop_front() {
            if runtime.dispatch_event(ev.handler_id, ev.payload) {
                dispatched += 1;
            }
        }
        dispatched
    }
}

/// Runs one complete deterministic iOS frame pass:
/// 1. Drains queued native events into `runtime`.
/// 2. Flushes reactive `MutationOp` diffs from `runtime`.
/// 3. Recomputes `taffy` geometry via `layout` and `measurer` if layout is dirty or ops changed.
///
/// Returns the combined ordered `Vec<MutationOp>` ready for `IosMounter::apply_ops`.
pub fn flush_frame_cycle(
    runtime: &mut Runtime,
    layout: &mut LayoutEngine,
    measurer: &mut impl TextMeasurer,
    events: &mut EventQueue,
) -> Vec<MutationOp> {
    events.flush_into(runtime);
    let mut ops = runtime.flush_mutations();
    if runtime.is_layout_dirty() || !ops.is_empty() {
        scion_layout::register_fonts(&ops, measurer);
        let layout_ops = layout.compute(runtime, measurer);
        ops.extend(layout_ops);
    }
    ops
}

/// What an embedding controller may do with the one runtime of the process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmbedSlot {
    /// It shows the runtime already.
    Mine,
    /// It may boot one, in the place of one that is off the screen.
    Free,
    /// The app's own window, or another controller on screen, shows it.
    Taken,
}

/// The slot of the controller `number`. `running` is the runtime there is, with the controller that
/// shows it (`None` for the app's own window) and whether its view is in a window.
#[must_use]
pub fn embed_slot(number: u64, running: Option<(Option<u64>, bool)>) -> EmbedSlot {
    match running {
        None => EmbedSlot::Free,
        Some((Some(owner), _)) if owner == number => EmbedSlot::Mine,
        Some((Some(_), false)) => EmbedSlot::Free,
        Some(_) => EmbedSlot::Taken,
    }
}
