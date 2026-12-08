//! `scion-core` — Flat `SlotMap<NodeId, UiNode>` arena, `Copy` [`Signal<T>`] handles with
//! fine-grained dependency tracking, responsive [`Viewport`], seekable [`VirtualClock`],
//! and minimal-delta [`MutationOp`] emission.
//!
//! All code in `scion-core` is 100% Safe Rust (`#![forbid(unsafe_code)]`) with zero
//! procedural macros and zero nested generic widget types.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod clock;
mod id;
mod mutation;
mod node;
mod signal;
mod runtime;
mod viewport;

pub use crate::clock::VirtualClock;
pub use crate::id::{
    HandlerId, NodeId, SignalId, TimerId, node_id_from_i32_pair, node_id_from_u64,
    node_id_to_i32_pair, node_id_to_u64, signal_id_from_u64, signal_id_to_u64,
};
pub use crate::mutation::{EventKind, EventPayload, MutationOp, WidgetKind};
pub use crate::node::{
    Align, BackgroundStyle, ContainerKind, Dimension, Frame, Justify, KeyboardBehavior,
    LayoutStyle, NodePatch, ResponsiveCondition, ResponsiveRule, ResponsiveStyle, ScrollAxis, Size,
    TextStyle, UiNode, VisibilityStyle,
};
pub use crate::runtime::{NodeBuilder, Runtime, UiContext};
pub use crate::signal::Signal;
pub use crate::viewport::{FluidValue, Insets, Orientation, SizeClass, SizeTier, ThemeStyle, Viewport};
