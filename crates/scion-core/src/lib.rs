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
mod runtime;
mod signal;
mod store;
mod viewport;

pub use crate::clock::VirtualClock;
pub use crate::id::{
    HandlerId, NodeId, SignalId, StoreId, TimerId, node_id_from_i32_pair, node_id_from_u64,
    node_id_to_i32_pair, node_id_to_u64, signal_id_from_u64, signal_id_to_u64, store_id_from_u64,
    store_id_to_u64,
};
pub use crate::mutation::{
    A11yRole, ContentMode, EventKind, EventPayload, ImageSource, MutationOp, TransitionSpec,
    WidgetKind,
};
pub use crate::node::{
    Align, BackgroundStyle, ContainerKind, Dimension, Frame, Justify, KeyboardBehavior,
    LayoutStyle, NodePatch, ResponsiveCondition, ResponsiveRule, ResponsiveStyle, ScrollAxis, Size,
    TextStyle, UiNode, VisibilityStyle,
};
pub use crate::runtime::{NodeBuilder, Runtime, UiContext};
pub use crate::signal::Signal;
pub use crate::store::{
    Bloc, Effect, EffectContext, EffectDispatcher, Selector, Store, StoreObserver,
};
#[cfg(debug_assertions)]
pub use crate::store::{StoreDebugSnapshot, StoreTransitionRecord};
pub use crate::viewport::{FluidValue, Insets, Orientation, SizeClass, SizeTier, ThemeStyle, Viewport};
