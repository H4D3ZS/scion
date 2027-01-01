//! # Scion, batteries included
//!
//! Native iOS and Android apps in 100% Safe Rust: authentic `UIKit` / Android views, laid out by
//! `taffy`, driven by `Copy` signals. One dependency, one import:
//!
//! ```toml
//! [dependencies]
//! scion = { path = "../scion/crates/scion" }   # every widget, preset, animation and shader
//! ```
//!
//! ```
//! use scion::prelude::*;
//!
//! pub fn build_app(rt: &mut Runtime) {
//!     rt.build(|cx| {
//!         let theme = Preset::Shadcn.resolve(cx);
//!         let count = cx.use_state(0);
//!         PageScaffold::new(theme).mount(cx, move |cx| {
//!             cx.reactive_text(move || format!("Tapped {} times", count.get()))
//!                 .text_style(TextStyle::title(theme));
//!             button(cx, "Tap me", ButtonVariant::Primary, theme)
//!                 .on_tap(move || count.update(|n| *n += 1));
//!         });
//!     });
//! }
//! # build_app(&mut Runtime::new());
//! ```
//!
//! The [`cookbook`] has a short copy-paste example for every major widget and domain block, and
//! `docs/MIGRATION.md` maps React Native and Flutter concepts to Scion.
//!
//! ## Features
//!
//! `default = ["full", "net"]` turns everything on. `default-features = false` keeps only the
//! arena, signals, hooks and layout engine ([`scion_core`], [`scion_layout`]); add `ui` for the
//! widget facade, `net` for [`net`], or any of `components`, `presets`, `motion`, `physics`, `glass`, `shaders`, `social`,
//! `commerce`, `chat`, `dashboard`, `kit` to re-export that module at `scion::<name>`. `ota` adds
//! the opt-in hotfix engine and is never on by default.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub use scion_core;
pub use scion_layout;
pub use scion_platform;

/// Persistent storage: a typed key-value store ([`storage::kv`]) and, behind the `sdk-sqlite`
/// feature, a versioned SQLite helper. An app keeps its own data here rather than reaching into
/// `scion_platform`.
pub use scion_platform::storage;

/// One person signs out, and the next one finds nothing of theirs.
pub use scion_platform::{may_hold_former_data, signed_out};

/// Native OS SDK surfaces (`scion::sdk::permissions`, `::push`, `::haptics`), each behind its
/// `sdk-*` feature. The platform host installs the real backend at boot; a desktop/test host gets
/// a safe no-op fallback.
#[cfg(any(
    feature = "sdk-permissions", feature = "sdk-notifications", feature = "sdk-haptics",
    feature = "sdk-secure-store", feature = "sdk-filesystem", feature = "sdk-sqlite",
    feature = "sdk-clipboard", feature = "sdk-device", feature = "sdk-network",
    feature = "sdk-biometrics", feature = "sdk-location", feature = "sdk-share",
    feature = "sdk-browser", feature = "sdk-system-ui", feature = "sdk-document-picker",
    feature = "sdk-camera", feature = "sdk-photos", feature = "sdk-media-library",
    feature = "sdk-audio", feature = "sdk-video", feature = "sdk-background-tasks", feature = "sdk-app-group",
    feature = "sdk-transfers"
))]
pub mod sdk {
    /// How a question to the phone can fail: the photo picker, the camera, biometrics and the others that call back.
    #[cfg(any(
        feature = "sdk-biometrics", feature = "sdk-location", feature = "sdk-document-picker",
        feature = "sdk-camera", feature = "sdk-photos", feature = "sdk-media-library",
        feature = "sdk-audio", feature = "sdk-video"
    ))]
    pub use scion_platform::sdk::SdkError;
    #[cfg(feature = "sdk-haptics")]
    pub use scion_platform::sdk::haptics;
    #[cfg(feature = "sdk-permissions")]
    pub use scion_platform::sdk::permissions;
    #[cfg(feature = "sdk-notifications")]
    pub use scion_platform::sdk::push;
    #[cfg(feature = "sdk-notifications")]
    pub use scion_platform::sdk::notifications;
    #[cfg(feature = "sdk-background-push")]
    pub use scion_platform::sdk::background_push;
    #[cfg(feature = "sdk-secure-store")]
    pub use scion_platform::sdk::secure_store;
    #[cfg(feature = "sdk-filesystem")]
    pub use scion_platform::sdk::filesystem;
    #[cfg(all(feature = "sdk-sqlite", not(target_arch = "wasm32")))]
    pub use scion_platform::sdk::sqlite;
    #[cfg(feature = "sdk-clipboard")]
    pub use scion_platform::sdk::clipboard;
    #[cfg(feature = "sdk-device")]
    pub use scion_platform::sdk::device;
    #[cfg(feature = "sdk-network")]
    pub use scion_platform::sdk::network;
    #[cfg(feature = "sdk-biometrics")]
    pub use scion_platform::sdk::biometrics;
    #[cfg(feature = "sdk-location")]
    pub use scion_platform::sdk::location;
    #[cfg(feature = "sdk-share")]
    pub use scion_platform::sdk::share;
    #[cfg(feature = "sdk-browser")]
    pub use scion_platform::sdk::browser;
    #[cfg(feature = "sdk-system-ui")]
    pub use scion_platform::sdk::system_ui;
    #[cfg(feature = "sdk-document-picker")]
    pub use scion_platform::sdk::document_picker;
    #[cfg(feature = "sdk-camera")]
    pub use scion_platform::sdk::camera;
    #[cfg(feature = "sdk-photos")]
    pub use scion_platform::sdk::photos;
    #[cfg(feature = "sdk-media-library")]
    pub use scion_platform::sdk::media_library;
    #[cfg(feature = "sdk-audio")]
    pub use scion_platform::sdk::audio;
    #[cfg(feature = "sdk-video")]
    pub use scion_platform::sdk::video;
    #[cfg(feature = "sdk-background-tasks")]
    pub use scion_platform::sdk::background_tasks;
    #[cfg(feature = "sdk-app-group")]
    pub use scion_platform::sdk::app_group;
    #[cfg(feature = "sdk-transfers")]
    pub use scion_platform::sdk::transfers;
}

#[cfg(feature = "ui")]
pub use scion_ui;
#[cfg(feature = "ui")]
pub use scion_ui::{android_entry, run_app};

/// Benchmark scenarios `scion bench` mounts in place of the app (`SCION_BENCH=<scenario>`). An
/// app calls [`bench::mount_from_env`] first thing in its entry point to support them.
#[cfg(feature = "ui")]
pub use scion_ui::bench;

/// Familiar React Native / Flutter names (`Row`, `Column`, `Pressable`, `VirtualList`, `Modal`).
#[cfg(feature = "ui")]
pub use scion_ui::ergonomics;
/// `Theme`: color, type, spacing and radius tokens, plus contrast helpers.
#[cfg(feature = "ui")]
pub use scion_ui::theme;
/// Type scale and `TextStyle`.
#[cfg(feature = "ui")]
pub use scion_ui::typography;
/// `PageScaffold`, breakpoints and responsive grids.
#[cfg(feature = "ui")]
pub use scion_ui::responsive;
/// Recycled `virtual_list` / `virtual_grid`.
#[cfg(feature = "ui")]
pub use scion_ui::virtualize;
/// Styled, tappable runs of text.
#[cfg(feature = "ui")]
pub use scion_ui::rich;
/// Streaming Markdown (`pulldown-cmark`) and collapsible unified-diff views.
#[cfg(feature = "ui")]
pub use scion_ui::markdown;
/// Keyboard-aware multi-line composer with model pills, voice trigger, and Send/Stop.
#[cfg(feature = "ui")]
pub use scion_ui::composer;
/// Shared-element hero morphs.
#[cfg(feature = "ui")]
pub use scion_ui::hero;
/// Embedding one Scion screen in an existing native app: `register_screen`, host props and
/// events (`ScionViewController` / `ScionFragment` are the containers).
#[cfg(feature = "ui")]
pub use scion_ui::brownfield;

/// Core widgets: buttons, fields, cards, sheets, dialogs, tab docks.
#[cfg(feature = "components")]
pub use scion_ui::components;
/// The seven curated design systems (`Preset`) and their themes.
#[cfg(feature = "presets")]
pub use scion_ui::presets;
/// Springs, entrances, staggering, swipe actions, counters.
#[cfg(feature = "motion")]
pub use scion_ui::motion;
/// Touch-origin feedback, rubber banding, predictive back, `SpringTracker`.
#[cfg(feature = "physics")]
pub use scion_ui::physics;
/// Frosted and Liquid Glass surfaces (`GlassBlur`, `NativeChrome`).
#[cfg(feature = "glass")]
pub use scion_ui::chrome as glass;
/// Live GPU shader surfaces (Metal / AGSL).
#[cfg(feature = "shaders")]
pub use scion_ui::shader as shaders;
/// Feeds, stories, posts, comments, profiles.
#[cfg(feature = "social")]
pub use scion_ui::blocks::social;
/// Listings, carousels, checkout, order tracking.
#[cfg(feature = "commerce")]
pub use scion_ui::blocks::commerce;
/// Conversations, bubbles, typing indicators, composer.
#[cfg(feature = "chat")]
pub use scion_ui::blocks::chat;
/// Metric cards, ledgers, key-value rows.
#[cfg(feature = "dashboard")]
pub use scion_ui::blocks::dashboard;
/// shadcn-style kit: command palette, popovers, accordion, data table, breadcrumbs.
#[cfg(feature = "kit")]
pub use scion_ui::kit;

/// `async` HTTP, Server-Sent Events and WebSockets over the OS network stack. Await them in
/// `cx.spawn`, which runs on the UI thread, so results go straight into signals; a task (and its
/// requests) is cancelled when the view that spawned it is removed.
///
/// ```no_run
/// use scion::prelude::*;
///
/// #[derive(serde::Deserialize)]
/// struct User {
///     name: String,
/// }
///
/// # fn demo(rt: &mut Runtime) {
/// rt.build(|cx| {
///     let name = cx.use_state(String::from("Loading…"));
///     cx.screen(|cx| {
///         cx.spawn(async move {
///             let user = fetch(Request::get("https://api.example.com/me")).await;
///             match user.and_then(|res| res.json::<User>()) {
///                 Ok(user) => name.set(user.name),
///                 Err(e) => name.set(format!("Offline: {}", e.text())),
///             }
///         });
///         cx.reactive_text(move || name.get());
///     });
/// });
/// # }
/// ```
#[cfg(feature = "net")]
pub use scion_net as net;

#[cfg(feature = "ui")]
pub mod cookbook;

/// `use scion::prelude::*;` — every widget, block, preset, animation, shader and hook.
pub mod prelude {
    #[cfg(feature = "ui")]
    pub use scion_ui::prelude::*;

    #[cfg(not(feature = "ui"))]
    pub use scion_core::*;
    #[cfg(not(feature = "ui"))]
    pub use scion_platform::signed_out;
    #[cfg(not(feature = "ui"))]
    pub use scion_layout::{GridColumns, LayoutEngine, MockTextMeasurer, TextMeasurer, TextTraits};

    #[cfg(feature = "net")]
    pub use crate::net::{self, Method, NetError, Request, Response, SseEvent, fetch, sse, ws};
}

/// Compiles and runs every recipe in `ai/SKILL.md`, the coding-agent skill, as a doctest with
/// warnings denied, so neither the skill nor training data built from it can go stale.
#[cfg(all(doctest, feature = "full", feature = "net"))]
#[doc(test(attr(deny(warnings))))]
#[doc = include_str!("../bundled/SKILL.md")]
pub struct AiSkill;

/// Compiles every Rust snippet in `docs/MIGRATION.md` as a doctest.
#[cfg(all(doctest, feature = "full"))]
#[doc = include_str!("../bundled/MIGRATION.md")]
pub struct MigrationGuide;
