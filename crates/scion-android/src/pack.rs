//! Packed-array JNI wire protocol, parent-relative `FrameResolver`, viewport normalization,
//! and host-testable frame cycle for `scion-android`.
//!
//! This module is 100% safe Rust and compiles on all host platforms so every `MutationOp`
//! variant and frame-packing edge case is covered by unit tests without an Android device.

use std::collections::{HashMap, VecDeque};

use scion_core::{
    EventKind, EventPayload, Frame, HandlerId, Insets, MutationOp, NodeId, Runtime, Viewport,
    WidgetKind, node_id_from_i32_pair, node_id_to_i32_pair,
};
use scion_layout::{LayoutEngine, TextMeasurer};

/// Opcode tag for [`MutationOp::CreateView`].
pub const OP_CREATE_VIEW: i32 = 1;
/// Opcode tag for [`MutationOp::DestroyView`].
pub const OP_DESTROY_VIEW: i32 = 2;
/// Opcode tag for [`MutationOp::AttachChild`].
pub const OP_ATTACH_CHILD: i32 = 3;
/// Opcode tag for [`MutationOp::DetachChild`].
pub const OP_DETACH_CHILD: i32 = 4;
/// Opcode tag for [`MutationOp::SetFrame`].
pub const OP_SET_FRAME: i32 = 5;
/// Opcode tag for [`MutationOp::SetContentSize`].
pub const OP_SET_CONTENT_SIZE: i32 = 6;
/// Opcode tag for [`MutationOp::SetText`].
pub const OP_SET_TEXT: i32 = 7;
/// Opcode tag for [`MutationOp::SetTextStyle`].
pub const OP_SET_TEXT_STYLE: i32 = 8;
/// Opcode tag for [`MutationOp::SetBackground`].
pub const OP_SET_BACKGROUND: i32 = 9;
/// Opcode tag for [`MutationOp::SetVisibility`].
pub const OP_SET_VISIBILITY: i32 = 10;
/// Opcode tag for [`MutationOp::BindEvent`].
pub const OP_BIND_EVENT: i32 = 11;

/// Three flat primitive buffers representing an entire frame's [`MutationOp`] delta,
/// flushed across the Android JNI boundary in a single `applyBatch(int[], float[], String[])` call.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PackedBatch {
    /// Flat integer command stream (opcode tags, generational `NodeId` high/low pairs,
    /// `HandlerId` high/low pairs, RGBA colors, widget/event codes, and string table indices).
    pub opcodes: Vec<i32>,
    /// Flat float payload stream (`x`, `y`, `width`, `height`, `font_size`, `corner_radius`,
    /// `border_width`, `opacity`).
    pub floats: Vec<f32>,
    /// Deduplicated UTF-8 string table referenced by index in [`Self::opcodes`].
    pub strings: Vec<String>,
}

impl PackedBatch {
    /// Returns `true` when no mutation operations were encoded in this batch.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.opcodes.is_empty()
    }
}

/// Errors returned when decoding a malformed [`PackedBatch`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PackError {
    /// Opcode stream ended unexpectedly before all arguments were read.
    UnexpectedEndOfOpcodes,
    /// Float stream ended unexpectedly before all float operands were read.
    UnexpectedEndOfFloats,
    /// Unknown opcode tag encountered.
    UnknownOpcode(i32),
    /// Unknown [`WidgetKind`] discriminant encountered.
    UnknownWidgetKind(i32),
    /// Unknown [`EventKind`] discriminant encountered.
    UnknownEventKind(i32),
    /// String table index out of bounds.
    InvalidStringIndex(i32),
}

/// Encodes a [`WidgetKind`] into its compact wire `i32` code.
#[inline]
pub const fn widget_kind_to_code(kind: WidgetKind) -> i32 {
    match kind {
        WidgetKind::Screen => 0,
        WidgetKind::View => 1,
        WidgetKind::Text => 2,
        WidgetKind::Button => 3,
        WidgetKind::TextInput => 4,
        WidgetKind::ScrollView => 5,
        WidgetKind::LazyList => 6,
        WidgetKind::MetalSurface => 7,
    }
}

/// Decodes a wire `i32` code back into a [`WidgetKind`].
#[inline]
pub const fn code_to_widget_kind(code: i32) -> Result<WidgetKind, PackError> {
    match code {
        0 => Ok(WidgetKind::Screen),
        1 => Ok(WidgetKind::View),
        2 => Ok(WidgetKind::Text),
        3 => Ok(WidgetKind::Button),
        4 => Ok(WidgetKind::TextInput),
        5 => Ok(WidgetKind::ScrollView),
        6 => Ok(WidgetKind::LazyList),
        7 => Ok(WidgetKind::MetalSurface),
        other => Err(PackError::UnknownWidgetKind(other)),
    }
}

/// Encodes an [`EventKind`] into its compact wire `i32` code.
#[inline]
pub const fn event_kind_to_code(event: EventKind) -> i32 {
    match event {
        EventKind::Tap => 0,
        EventKind::TextChanged => 1,
        EventKind::FocusChanged => 2,
        EventKind::Scroll => 3,
        EventKind::Submit => 4,
    }
}

/// Decodes a wire `i32` code back into an [`EventKind`].
#[inline]
pub const fn code_to_event_kind(code: i32) -> Result<EventKind, PackError> {
    match code {
        0 => Ok(EventKind::Tap),
        1 => Ok(EventKind::TextChanged),
        2 => Ok(EventKind::FocusChanged),
        3 => Ok(EventKind::Scroll),
        4 => Ok(EventKind::Submit),
        other => Err(PackError::UnknownEventKind(other)),
    }
}

/// Splits a 64-bit [`HandlerId`] into `(high, low)` 32-bit signed integers.
#[inline]
pub const fn handler_id_to_i32_pair(id: HandlerId) -> (i32, i32) {
    let hi = (id >> 32) as u32 as i32;
    let lo = (id & 0xFFFF_FFFF) as u32 as i32;
    (hi, lo)
}

/// Reconstructs a 64-bit [`HandlerId`] from `(high, low)` 32-bit signed integers.
#[inline]
pub const fn handler_id_from_i32_pair(hi: i32, lo: i32) -> HandlerId {
    ((hi as u32 as u64) << 32) | (lo as u32 as u64)
}

/// Converts Scion's `0xRRGGBBAA` color to Android's `0xAARRGGBB` `ColorInt` (`i32`).
#[inline]
pub const fn rgba_to_android_argb(rgba: u32) -> i32 {
    let argb = ((rgba & 0xFF) << 24) | (rgba >> 8);
    argb as i32
}

/// Converts Android's `0xAARRGGBB` `ColorInt` back to Scion's `0xRRGGBBAA` `u32`.
#[inline]
pub const fn android_argb_to_rgba(argb: i32) -> u32 {
    let raw = argb as u32;
    (raw << 8) | (raw >> 24)
}

/// Packs a slice of [`MutationOp`]s verbatim into a [`PackedBatch`] without transforming
/// coordinates, deduplicating UTF-8 strings into `strings`.
pub fn pack_raw(ops: &[MutationOp]) -> PackedBatch {
    let mut batch = PackedBatch::default();
    let mut string_index: HashMap<&str, i32> = HashMap::new();

    for op in ops {
        encode_op(op, &mut batch, &mut string_index);
    }

    batch
}

fn intern_string<'a>(
    text: &'a str,
    batch: &mut PackedBatch,
    table: &mut HashMap<&'a str, i32>,
) -> i32 {
    if let Some(&idx) = table.get(text) {
        return idx;
    }
    let idx = batch.strings.len() as i32;
    batch.strings.push(text.to_owned());
    table.insert(text, idx);
    idx
}

fn encode_op<'a>(
    op: &'a MutationOp,
    batch: &mut PackedBatch,
    string_table: &mut HashMap<&'a str, i32>,
) {
    match op {
        MutationOp::CreateView { id, kind } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            batch
                .opcodes
                .extend_from_slice(&[OP_CREATE_VIEW, hi, lo, widget_kind_to_code(*kind)]);
        }
        MutationOp::DestroyView { id } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            batch.opcodes.extend_from_slice(&[OP_DESTROY_VIEW, hi, lo]);
        }
        MutationOp::AttachChild {
            parent,
            child,
            index,
        } => {
            let (phi, plo) = node_id_to_i32_pair(*parent);
            let (chi, clo) = node_id_to_i32_pair(*child);
            batch
                .opcodes
                .extend_from_slice(&[OP_ATTACH_CHILD, phi, plo, chi, clo, *index as i32]);
        }
        MutationOp::DetachChild { parent, child } => {
            let (phi, plo) = node_id_to_i32_pair(*parent);
            let (chi, clo) = node_id_to_i32_pair(*child);
            batch
                .opcodes
                .extend_from_slice(&[OP_DETACH_CHILD, phi, plo, chi, clo]);
        }
        MutationOp::SetFrame {
            id,
            x,
            y,
            width,
            height,
        } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            batch.opcodes.extend_from_slice(&[OP_SET_FRAME, hi, lo]);
            batch.floats.extend_from_slice(&[*x, *y, *width, *height]);
        }
        MutationOp::SetContentSize { id, width, height } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            batch
                .opcodes
                .extend_from_slice(&[OP_SET_CONTENT_SIZE, hi, lo]);
            batch.floats.extend_from_slice(&[*width, *height]);
        }
        MutationOp::SetText { id, text } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            let sidx = intern_string(text.as_str(), batch, string_table);
            batch
                .opcodes
                .extend_from_slice(&[OP_SET_TEXT, hi, lo, sidx]);
        }
        MutationOp::SetTextStyle {
            id,
            font_size,
            weight,
            color_rgba,
        } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            batch.opcodes.extend_from_slice(&[
                OP_SET_TEXT_STYLE,
                hi,
                lo,
                *weight as i32,
                *color_rgba as i32,
            ]);
            batch.floats.push(*font_size);
        }
        MutationOp::SetBackground {
            id,
            color_rgba,
            corner_radius,
            border_width,
            border_rgba,
        } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            batch.opcodes.extend_from_slice(&[
                OP_SET_BACKGROUND,
                hi,
                lo,
                *color_rgba as i32,
                *border_rgba as i32,
            ]);
            batch
                .floats
                .extend_from_slice(&[*corner_radius, *border_width]);
        }
        MutationOp::SetVisibility {
            id,
            hidden,
            opacity,
        } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            batch.opcodes.extend_from_slice(&[
                OP_SET_VISIBILITY,
                hi,
                lo,
                if *hidden { 1 } else { 0 },
            ]);
            batch.floats.push(*opacity);
        }
        MutationOp::BindEvent {
            id,
            event,
            handler_id,
        } => {
            let (hi, lo) = node_id_to_i32_pair(*id);
            let (hhi, hlo) = handler_id_to_i32_pair(*handler_id);
            batch.opcodes.extend_from_slice(&[
                OP_BIND_EVENT,
                hi,
                lo,
                event_kind_to_code(*event),
                hhi,
                hlo,
            ]);
        }
    }
}

/// Decodes a [`PackedBatch`] back into a `Vec<MutationOp>`, validating stream bounds and tags.
pub fn unpack_batch(batch: &PackedBatch) -> Result<Vec<MutationOp>, PackError> {
    let mut ops = Vec::new();
    let mut oi = 0usize;
    let mut fi = 0usize;

    let next_i32 = |oi: &mut usize| -> Result<i32, PackError> {
        let v = *batch
            .opcodes
            .get(*oi)
            .ok_or(PackError::UnexpectedEndOfOpcodes)?;
        *oi += 1;
        Ok(v)
    };
    let next_f32 = |fi: &mut usize| -> Result<f32, PackError> {
        let v = *batch
            .floats
            .get(*fi)
            .ok_or(PackError::UnexpectedEndOfFloats)?;
        *fi += 1;
        Ok(v)
    };

    while oi < batch.opcodes.len() {
        let tag = next_i32(&mut oi)?;
        match tag {
            OP_CREATE_VIEW => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let kind = code_to_widget_kind(next_i32(&mut oi)?)?;
                ops.push(MutationOp::CreateView { id, kind });
            }
            OP_DESTROY_VIEW => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                ops.push(MutationOp::DestroyView { id });
            }
            OP_ATTACH_CHILD => {
                let parent = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let child = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let index = next_i32(&mut oi)? as usize;
                ops.push(MutationOp::AttachChild {
                    parent,
                    child,
                    index,
                });
            }
            OP_DETACH_CHILD => {
                let parent = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let child = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                ops.push(MutationOp::DetachChild { parent, child });
            }
            OP_SET_FRAME => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let x = next_f32(&mut fi)?;
                let y = next_f32(&mut fi)?;
                let width = next_f32(&mut fi)?;
                let height = next_f32(&mut fi)?;
                ops.push(MutationOp::SetFrame {
                    id,
                    x,
                    y,
                    width,
                    height,
                });
            }
            OP_SET_CONTENT_SIZE => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let width = next_f32(&mut fi)?;
                let height = next_f32(&mut fi)?;
                ops.push(MutationOp::SetContentSize { id, width, height });
            }
            OP_SET_TEXT => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let sidx = next_i32(&mut oi)?;
                let text = usize::try_from(sidx)
                    .ok()
                    .and_then(|i| batch.strings.get(i))
                    .ok_or(PackError::InvalidStringIndex(sidx))?
                    .clone();
                ops.push(MutationOp::SetText { id, text });
            }
            OP_SET_TEXT_STYLE => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let weight = next_i32(&mut oi)? as u16;
                let color_rgba = next_i32(&mut oi)? as u32;
                let font_size = next_f32(&mut fi)?;
                ops.push(MutationOp::SetTextStyle {
                    id,
                    font_size,
                    weight,
                    color_rgba,
                });
            }
            OP_SET_BACKGROUND => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let color_rgba = next_i32(&mut oi)? as u32;
                let border_rgba = next_i32(&mut oi)? as u32;
                let corner_radius = next_f32(&mut fi)?;
                let border_width = next_f32(&mut fi)?;
                ops.push(MutationOp::SetBackground {
                    id,
                    color_rgba,
                    corner_radius,
                    border_width,
                    border_rgba,
                });
            }
            OP_SET_VISIBILITY => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let hidden = next_i32(&mut oi)? != 0;
                let opacity = next_f32(&mut fi)?;
                ops.push(MutationOp::SetVisibility {
                    id,
                    hidden,
                    opacity,
                });
            }
            OP_BIND_EVENT => {
                let id = node_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                let event = code_to_event_kind(next_i32(&mut oi)?)?;
                let handler_id = handler_id_from_i32_pair(next_i32(&mut oi)?, next_i32(&mut oi)?);
                ops.push(MutationOp::BindEvent {
                    id,
                    event,
                    handler_id,
                });
            }
            other => return Err(PackError::UnknownOpcode(other)),
        }
    }

    Ok(ops)
}

/// Converts absolute screen-space [`Frame`]s emitted by `scion-layout` into parent-relative
/// dp frames required by Android `FrameLayout.LayoutParams`.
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

    /// Records `child` under `parent` and returns `child`'s parent-relative frame if already known.
    pub fn attach(&mut self, parent: NodeId, child: NodeId) -> Option<Frame> {
        if let Some(old_parent) = self.parent_of.insert(child, parent) {
            if let Some(list) = self.children_of.get_mut(&old_parent) {
                list.retain(|&c| c != child);
            }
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

    /// Removes all hierarchy and frame tracking for a destroyed node.
    pub fn remove(&mut self, id: NodeId) {
        if let Some(parent) = self.parent_of.remove(&id) {
            if let Some(list) = self.children_of.get_mut(&parent) {
                list.retain(|&c| c != id);
            }
        }
        if let Some(children) = self.children_of.remove(&id) {
            for child in children {
                self.parent_of.remove(&child);
            }
        }
        self.abs_frames.remove(&id);
    }

    /// Stores `id`'s new screen-space `abs_frame` and returns `(local_frame, direct_child_updates)`.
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

/// Stateful frame packer transforming screen-space [`MutationOp`] deltas into parent-relative
/// Android `FrameLayout` commands packed into a single [`PackedBatch`].
#[derive(Clone, Debug, Default)]
pub struct AndroidFramePacker {
    resolver: FrameResolver,
}

impl AndroidFramePacker {
    /// Creates a new [`AndroidFramePacker`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Resolves screen-space frames into parent-relative Android dp coordinates and encodes
    /// all operations into one [`PackedBatch`].
    pub fn pack_frame(&mut self, ops: &[MutationOp]) -> PackedBatch {
        let mut resolved = Vec::with_capacity(ops.len());
        for op in ops {
            match op {
                MutationOp::AttachChild {
                    parent,
                    child,
                    index,
                } => {
                    resolved.push(MutationOp::AttachChild {
                        parent: *parent,
                        child: *child,
                        index: *index,
                    });
                    if let Some(local) = self.resolver.attach(*parent, *child) {
                        resolved.push(MutationOp::SetFrame {
                            id: *child,
                            x: local.x,
                            y: local.y,
                            width: local.width,
                            height: local.height,
                        });
                    }
                }
                MutationOp::DetachChild { parent, child } => {
                    self.resolver.detach(*parent, *child);
                    resolved.push(op.clone());
                }
                MutationOp::DestroyView { id } => {
                    self.resolver.remove(*id);
                    resolved.push(op.clone());
                }
                MutationOp::SetFrame {
                    id,
                    x,
                    y,
                    width,
                    height,
                } => {
                    let (local, child_updates) = self.resolver.set_abs_frame(
                        *id,
                        Frame {
                            x: *x,
                            y: *y,
                            width: *width,
                            height: *height,
                        },
                    );
                    resolved.push(MutationOp::SetFrame {
                        id: *id,
                        x: local.x,
                        y: local.y,
                        width: local.width,
                        height: local.height,
                    });
                    for (cid, cf) in child_updates {
                        resolved.push(MutationOp::SetFrame {
                            id: cid,
                            x: cf.x,
                            y: cf.y,
                            width: cf.width,
                            height: cf.height,
                        });
                    }
                }
                other => resolved.push(other.clone()),
            }
        }
        pack_raw(&resolved)
    }
}

/// Sanitizes raw Android window/DisplayMetrics inputs into a valid [`Viewport`].
pub fn normalize_viewport(
    width: f32,
    height: f32,
    density: f32,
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
        width: clean_pos(width, 412.0),
        height: clean_pos(height, 915.0),
        scale_factor: clean_pos(density, 2.625),
        font_scale: clean_pos(font_scale, 1.0),
        dark_mode,
        safe_insets: Insets {
            top: clean_non_neg(safe_insets.top),
            bottom: clean_non_neg(safe_insets.bottom),
            left: clean_non_neg(safe_insets.left),
            right: clean_non_neg(safe_insets.right),
        },
        keyboard_height: clean_non_neg(keyboard_height),
    }
}

/// A native Android widget event queued for dispatch into `scion-core`.
#[derive(Clone, Debug, PartialEq)]
pub struct PendingEvent {
    /// Registered Rust handler ID from `MutationOp::BindEvent`.
    pub handler_id: HandlerId,
    /// Event payload (`EventPayload::Click`, `EventPayload::Text`, etc.).
    pub payload: EventPayload,
}

/// FIFO queue marshaling Android listener callbacks into [`Runtime::dispatch_event`].
#[derive(Clone, Debug, Default)]
pub struct EventQueue {
    events: VecDeque<PendingEvent>,
}

impl EventQueue {
    /// Creates an empty [`EventQueue`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Enqueues a native Android event.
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

    /// Dispatches all queued events into `runtime`, returning the count handled.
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

/// Runs one complete deterministic Android frame pass (drain events -> flush core ops ->
/// recompute `taffy` geometry -> pack into 3 primitive arrays).
pub fn flush_frame_batch(
    runtime: &mut Runtime,
    layout: &mut LayoutEngine,
    measurer: &mut impl TextMeasurer,
    events: &mut EventQueue,
    packer: &mut AndroidFramePacker,
) -> PackedBatch {
    events.flush_into(runtime);
    let mut ops = runtime.flush_mutations();
    if runtime.is_layout_dirty() || !ops.is_empty() {
        let layout_ops = layout.compute(runtime, measurer);
        ops.extend(layout_ops);
    }
    packer.pack_frame(&ops)
}
