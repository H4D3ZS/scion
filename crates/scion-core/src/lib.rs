//! `scion-core` — Flat `SlotMap<NodeId, UiNode>` arena, `Copy` [`Signal<T>`] handles with
//! fine-grained dependency tracking, responsive [`Viewport`], seekable [`VirtualClock`],
//! and minimal-delta [`MutationOp`] emission.
//!
//! All code in `scion-core` is 100% Safe Rust (`#![forbid(unsafe_code)]`) with zero
//! procedural macros and zero nested generic widget types.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod clock;
mod exec;
pub mod crash;
pub mod devtools;
pub mod host;
pub mod display;
#[cfg(any(debug_assertions, feature = "devtools"))]
pub mod hot;
mod embed;
mod focus;
mod id;
mod identity;
mod lifecycle;
mod locale;
mod media;
pub mod motion;
mod mutation;
pub mod responsive;
mod node;
mod perf;
mod query;
mod redact;
mod runtime;
mod semantics;
mod signal;
mod store;
mod viewport;

pub use crate::clock::VirtualClock;
pub use crate::embed::{
    GestureOwnership, NativeViewSlot, NavigationDecision, NavigationEvent, NavigationPhase, PlatformViewState,
    WebViewConfig, WebViewError, WebViewPolicy,
};
pub use crate::focus::{FocusManager, KEYBOARD_AVOIDANCE_MARGIN, keyboard_avoidance_offset};
pub use crate::lifecycle::{LifecycleEvent, SnapshotError, StateSnapshot};
pub use crate::locale::{
    LocaleStore, current_locale, register_translations, set_locale, tr_lookup, with_active_locale,
};
pub use crate::perf::{
    DirtyKind, FRAME_BUDGET_P99_MS, PanAxis, ScrollAxisLock, ScrollOwner, SharedElementDelta,
    keyboard_docked_offset,
    lock_pan_axis, shared_element_delta,
};
pub use crate::identity::{
    ElementFrame, IdentityReport, IdentityViolation, MIN_TOUCH_TARGET, PlatformFrames,
    audit_identity,
};
pub use crate::query::{Query, QueryState};
pub use crate::redact::{REDACTION_PLACEHOLDER, Redacted};
pub use crate::media::{
    DEFAULT_IMAGE_CACHE_BYTES, ImageCache, ImageCompletionSink, ImageDelivery, ImageFetcher,
    ImageLoadState, ImageLoader, MockImageFetcher, Rgba,
};
pub use crate::id::{
    HandlerId, NodeId, SignalId, StoreId, TimerId, node_id_from_i32_pair, node_id_from_u64,
    node_id_to_i32_pair, node_id_to_u64, signal_id_from_u64, signal_id_to_u64, store_id_from_u64,
    store_id_to_u64,
};
pub use crate::mutation::{
    A11yRole, ContentMode, EventKind, EventPayload, FontAsset, FontWeight, HapticStyle,
    ImageSource, IntoFontWeight, MutationOp, PanEvent, ProgressValue, ReturnKeyType, SpringSpec,
    SwipeDirection, TransitionSpec, WIRE_VERSION, WidgetKind,
};
pub use crate::motion::{
    flip_delta, pan_release, Channel, Curve, Decay, DerivedMotion, Driver, Extrapolate,
    FrameRateHint, GhostId, MotionBatch, MotionClock, MotionColor, MotionEngine, MotionFrame,
    MotionPriority, MotionRequest, MotionTransform, PanMotionAxis, PanMotionConfig, Preset, PresetTrack,
    ReduceMotionPolicy, ReleasePhysics, RepeatCount, ResolvedPreset, ScrollMotionBinding,
    ScrollStop, SpringConfig, Timing, TrackId, DECELERATION_FAST, DECELERATION_NORMAL,
    MAX_FRAME_DT_SECS,
};
pub use crate::motion::{drain_requests, pending_requests, request as request_motion};
pub use crate::responsive::{
    column_width, columns_for_min_width, fluid_font, HeightClass, ResponsiveValue, WidthClass,
    WindowSizeClass,
};
pub use crate::node::{
    Align, BackgroundStyle, ContainerKind, Dimension, Frame, Justify, KeyboardBehavior,
    LayoutStyle, NodePatch, ResponsiveCondition, ResponsiveRule, ResponsiveStyle, ScrollAxis, Size,
    ResolvedTextStyle, Transform, UiNode, VisibilityStyle,
};
pub use crate::exec::TaskId;
pub use crate::runtime::{HOOK_TAG, NodeBuilder, Runtime, UiContext, frame_loop};
pub use crate::semantics::{SemanticsIssue, SemanticsNode, SemanticsRole};
pub use crate::signal::Signal;
pub use crate::store::{
    Bloc, Effect, EffectContext, EffectDispatcher, MainThreadWaker, Selector, Store, StoreObserver,
    TaskHandle, TaskSpawner,
};
#[cfg(debug_assertions)]
pub use crate::store::{StoreDebugSnapshot, StoreTransitionRecord};
pub use crate::viewport::{
    FluidValue, Insets, LayoutDirection, LogicalInsets, Orientation, SizeClass, SizeTier,
    ThemeStyle, Viewport,
};
