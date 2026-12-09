//! Platform-independent helpers for `scion-ios`: RGBA color conversion, UIKit font weights,
//! Dynamic Type scaling, viewport normalization, parent-relative frame resolution, and
//! main-thread event queue marshaling.
//!
//! This module is 100% safe Rust and compiles on all host platforms for unit testing.

use std::collections::{HashMap, VecDeque};

use scion_core::{EventPayload, Frame, HandlerId, Insets, MutationOp, NodeId, Runtime, Viewport};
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

/// Maps an Apple `UIContentSizeCategory` identifier string to a Dynamic Type `font_scale` multiplier.
///
/// `UIContentSizeCategoryLarge` (Apple's default body category) maps to `1.0`.
pub fn content_size_category_to_font_scale(category: &str) -> f32 {
    match category {
        "UICTContentSizeCategoryXS" => 0.82,
        "UICTContentSizeCategoryS" => 0.88,
        "UICTContentSizeCategoryM" => 0.94,
        "UICTContentSizeCategoryL" | "_UICTContentSizeCategoryUnspecified" => 1.0,
        "UICTContentSizeCategoryXL" => 1.12,
        "UICTContentSizeCategoryXXL" => 1.24,
        "UICTContentSizeCategoryXXXL" => 1.35,
        "UICTContentSizeCategoryAccessibilityM" => 1.5,
        "UICTContentSizeCategoryAccessibilityL" => 1.7,
        "UICTContentSizeCategoryAccessibilityXL" => 1.9,
        "UICTContentSizeCategoryAccessibilityXXL" => 2.15,
        "UICTContentSizeCategoryAccessibilityXXXL" => 2.35,
        _ => 1.0,
    }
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
        let list = self.children_of.entry(parent).or_default();
        if !list.contains(&child) {
            list.push(child);
        }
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
        let layout_ops = layout.compute(runtime, measurer);
        ops.extend(layout_ops);
    }
    ops
}
