// Verified import map for Scion apps. Compiled by `cargo test -p scion --test ai_imports` and
// embedded verbatim in `llms.txt` (`scion docs --write`), so every name below exists.
#![allow(unused_imports, reason = "an import map: every name must resolve, none is used")]

// One import gives every widget, layout builder, hook, theme token, router type and
// `scion::net` function. Prefer it in app code.
use scion::prelude::*;

// The names generated apps use most, all re-exported by the prelude:
use scion::prelude::{
    // Arena, builders and reactivity (`Signal<T>` is a `Copy` handle).
    Runtime, UiContext, NodeBuilder, NodeId, Signal, Store, Bloc, Effect, Selector, Query, QueryState,
    // Layout values (`taffy` flexbox / grid underneath).
    Dimension, Align, Justify, Insets, ScrollAxis, KeyboardBehavior, Viewport, SizeClass,
    // Design tokens and text.
    Theme, Preset, TextStyle, Typography, ButtonVariant, StatusKind, Breakpoint, ResponsiveExt,
    // Containers with React Native / Flutter names.
    Row, Column, Stack, Spacer, Pressable, ScrollView, Modal, BottomSheet, VirtualList, VirtualGrid,
    PageScaffold, ResponsiveGrid, MasterDetail,
    // Widgets (free functions taking `cx` first and `theme` last).
    button, text_field, password_field, text_area, search_field, toggle_switch, checkbox,
    segmented_control, stepper, card, app_bar, app_bar_with_back, list_row, divider, avatar, badge, chip,
    empty_state, skeleton, status_banner, toast, alert_dialog, bottom_sheet, tab_dock,
    form_field, progress_bar, stat_tile, sticky_bar,
    // Motion, glass and GPU shaders.
    Kinetic, Tactile, Heroic, NativeChrome, Shaded, GlassBlur, Shader, Spring, MotionTransform,
    animate_to,
    // Navigation.
    Route, Router,
    // Networking (`scion::net`): await inside `cx.spawn`.
    fetch, sse, ws, Request, Response, Method, NetError, SseEvent,
};

// One server, with a deadline and an answer that says what became of a request.
use scion::net::{Client, Failure, Retry};
// WebSockets live in `scion::net::ws`.
use scion::net::ws::{Message, WebSocket, connect};

// Items that stay in their modules are named by their full path; they are not in the prelude.
// Hooks (`cx.use_state`, `cx.use_derived`, `cx.use_effect`, `cx.use_query`, `cx.spawn`,
// `cx.create_store`) are methods on `UiContext` and need no import.
use scion::virtualize::{virtual_grid, virtual_list}; // what `VirtualList` / `VirtualGrid` compile to
use scion::scion_layout::motion::{MotionCommand, VelocityTracker};
use scion::scion_core::display;

// Enterprise seams (Day-1 P1). `GestureOwnership` is in the prelude; the brownfield items live
// under `scion::brownfield`. `.test_id("checkout.pay")`, `.gesture_ownership(..)` and
// `cx.platform_view_with(slot, params)` are builder / context methods and need no import.
use scion::prelude::GestureOwnership;
use scion::brownfield::{HostEvent, emit_event, host_props, register_screen, take_events};
