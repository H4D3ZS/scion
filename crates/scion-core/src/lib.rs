//! `scion-core` — Flat `SlotMap<NodeId, UiNode>` arena, `Copy` [`Signal<T>`] handles with
//! fine-grained dependency tracking, responsive [`Viewport`], seekable [`VirtualClock`],
//! and minimal-delta [`MutationOp`] emission.
//!
//! All code in `scion-core` is 100% Safe Rust (`#![forbid(unsafe_code)]`) with zero
//! procedural macros and zero nested generic widget types.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod account;
pub mod background;
mod clock;
mod exec;
mod failure;
pub mod exit;
pub mod crash;
pub mod devtools;
pub mod host;
pub mod ingress;
pub mod component;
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
pub mod motion_host;
#[cfg(feature = "motion-acceptance")]
pub mod motion_probe;
pub mod motion_wire;
mod mutation;
pub mod native;
pub mod responsive;
mod node;
mod perf;
mod query;
mod redact;
pub mod region;
mod restore;
mod runtime;
mod scope;
#[doc(hidden)]
pub mod secrets;
mod semantics;
mod signal;
mod store;
mod control;
mod surface;
mod symbols;
mod text_traits;
mod timer;
mod viewport;

pub use crate::account::{SCREENS, SCREENS_OF_THE_SYSTEM, SignedOut, StillThere, finish_sign_out, forgets, has_app, signed_out};
pub use crate::clock::VirtualClock;
pub use crate::exit::ExitPool;
pub use crate::embed::{
    GestureOwnership, NativeViewSlot, NavigationDecision, NavigationEvent, NavigationPhase, PlatformViewState,
    WebViewConfig, WebViewError, WebViewPolicy,
};
pub use crate::focus::{FocusManager, KEYBOARD_AVOIDANCE_MARGIN, keyboard_avoidance_offset};
pub use crate::lifecycle::{Arrivals, LaunchReason, LifecycleEvent, SnapshotError, StateSnapshot};
#[doc(hidden)]
pub use crate::lifecycle::{rebuild_requested, request_rebuild, take_rebuild_request};
pub use crate::locale::{
    LocaleStore, current_locale, register_translations, set_locale, tr_lookup, with_active_locale,
};
pub use crate::perf::{
    DirtyKind, FRAME_BUDGET_P99_MS, PanAxis, ScrollAxisLock, ScrollOwner, lock_pan_axis,
};
pub use crate::identity::{
    ElementFrame, IdentityReport, IdentityViolation, MIN_TOUCH_TARGET, PlatformFrames,
    audit_identity,
};
pub use crate::failure::Failure;
pub use crate::restore::{LeftOut, Restore};
pub use crate::query::{QUERY_DEADLINE_MS, Query, QueryState};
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
    flip_delta, flip_delta_centered, nearest_detent, pan_release, rubber_band, shown_rect, Channel, Curve, Decay, DerivedMotion,
    Driver, Ease, Extrapolate,
    FrameRateHint, GhostId, MotionBatch, MotionClock, MotionColor, MotionEngine, MotionFrame, MotionLink,
    MotionPriority, MotionRequest, MotionTransform, PanMotionAxis, PanMotionConfig, PanPhase,
    PanSample, PanStart, ShapeItem, shape_items, ZoomInput, ZoomMotionConfig, ZoomSample, Play, PlayId, PlayTarget, PlayTrack, Preset, PresetTrack,
    ReduceMotionPolicy, ReleasePhysics, RepeatCount, ResolvedPreset, ScrollMotionBinding,
    ScrollStop, SpringConfig, Timeline, TimelineStep, Timing, TrackId, DECELERATION_FAST, DECELERATION_NORMAL,
    MAX_FRAME_DT_SECS,
};
pub use crate::motion::{drain_requests, follow as follow_motion, pending_requests, request as request_motion};
pub use crate::motion_host::{GestureBind, MotionHost};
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
pub use crate::runtime::{
    HOOK_TAG, NodeBuilder, ROUTE_TAG, Runtime, UiContext, UiPoster, after_ms, frame_loop,
    on_play_end,
};
pub use crate::timer::{now_ms, sleep_ms};
pub use crate::semantics::{SemanticsIssue, SemanticsNode, SemanticsRole};
pub use crate::signal::{Signal, announce_screen, dismiss_keyboard};
pub use crate::symbols::{SYMBOL_DRAWINGS, SYMBOL_NAMES, has_symbol};
pub use crate::control::{A11yState, A11yTree, ControlStyle};
pub use crate::surface::{Corners, Gradient, GradientShape, GradientStop, Shadow, SurfaceStyle};
pub use crate::text_traits::{Capitals, Keyboard, TEXT_TRAITS_PREFIX, TextAlign, TextContent, TextEntry};
pub use crate::store::{
    Bloc, Effect, EffectContext, EffectDispatcher, MainThreadWaker, Selector, Store, StoreObserver,
    TaskHandle, TaskSpawner,
};
#[cfg(debug_assertions)]
pub use crate::store::{StoreDebugSnapshot, StoreTransitionRecord};
pub use crate::viewport::{
    Appearance, FluidValue, Insets, LayoutDirection, LogicalInsets, Orientation, SizeClass, SizeTier,
    ThemeStyle, Viewport,
};
