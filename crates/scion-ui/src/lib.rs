//! Public user-facing facade crate for Project Scion (`use scion_ui::prelude::*;`).
//!
//! User applications depend only on `scion-ui`, staying 100% Safe Rust with zero
//! procedural macros and zero nested generic widget types.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

// App Store guideline 2.5.2: the interpreted hotfix engine (`wasmi`, behind `ota` and
// `hot-reload`) is for debug builds only (`scion dev`, Scion Go, the Simulator). A release build
// that enables it is refused here, so a shipped app is pure ahead-of-time native Rust.
#[cfg(all(feature = "ota", not(debug_assertions)))]
compile_error!(
    "the `ota` / `hot-reload` features (the wasmi interpreter) are debug-only: release builds ship pure AOT native Rust (App Store guideline 2.5.2). Drop the feature for `--release`."
);

use scion_core::Runtime;
#[cfg(not(any(target_os = "ios", target_os = "android")))]
use scion_core::{Insets, Viewport};
#[cfg(not(any(target_os = "ios", target_os = "android")))]
use scion_layout::{LayoutEngine, MockTextMeasurer};

// Lets kit modules (also the `scion ui eject` templates) use `scion_ui::...` paths.
extern crate self as scion_ui;

#[cfg(target_os = "android")]
#[doc(hidden)]
pub use scion_android as __android;

pub mod icon;
pub mod chrome;
pub mod theme;
pub mod responsive;
pub mod components;
pub mod typography;
pub mod presets;
pub mod adaptive;
pub mod controls;
pub mod blocks;
pub mod motion;
pub mod motion_compose;
pub mod motion_recipes;
pub mod shader;
pub mod hero;
pub mod gestures;
pub mod rich;
pub mod tonal;
pub mod physics;
pub mod kit;
pub mod ergonomics;
pub mod fit;
pub mod perf;
pub mod bench;
pub mod brownfield;
pub mod composer;
#[cfg(feature = "contracts")]
pub mod contracts;
pub mod charts;
pub mod markdown;
mod money;
pub mod native;
pub mod router_host;
pub mod validate;
pub mod virtualize;

/// Convenient glob import for Project Scion applications (`use scion_ui::prelude::*;`).
pub mod prelude {
    pub use crate::chrome::{GLASS_DOCK_TAG, GlassBlur, NativeChrome, SHEET_CONTENT_TAG};
    pub use crate::components::{
        AlertDialog, BottomSheet, Button, ButtonSize, ButtonVariant, Carousel, Checkbox, FormField,
        ListRow, MediaCard, PasswordField, ProductCard, ProgressBar, SearchBar, SegmentedControl,
        StatTile, StatusBanner, StatusKind, TabDock, TextArea, Toast, ToastItem, ToastQueue,
        ToggleSwitch, alert_dialog, app_bar, app_bar_with_back, avatar, avatar_reactive, badge,
        bottom_sheet, button, card, carousel, checkbox, chip, chip_colors, divider,
        divider_labeled, empty_state, form_field, large_title_bar, link_button, list_row, media_card,
        password_field, product_card, progress_bar, search_field, search_field_submitting, segmented_control,
        skeleton,
        stat_tile, status_banner, stepper, sticky_bar, swatch, swatch_style, tab_dock, text_area,
        text_field, toast, toast_host, toast_host_over, toggle_switch,
    };
    pub use crate::charts::{
        ChartBar, DonutSegment, LineSeries, bar_chart, donut_chart, line_chart, line_chart_from_zero,
    };
    pub use crate::money::money;
    pub use crate::fit::{Fit, edge_to_edge, fixed_place, in_room, row_or_column, title_that_fits, two_columns};
    pub use crate::icon::{Icon, chevron_back, chevron_forward};
    pub use crate::validate::{Field, Form, Rule};
    pub use crate::adaptive::{
        Density, NAV_RAIL_WIDTH, SCROLL_RESET_TAG, adaptive_nav, nav_rail, reset_scroll_on,
    };
    pub use crate::controls::{
        CalendarDate, SheetAction, TimeOfDay, action_sheet, avatar_stack, calendar_picker,
        calendar_picker_marked,
        date_picker_row, otp_pin_input, progress_ring, radio_group, select_picker, time_picker,
    };
    pub use crate::virtualize::{
        ListSection, SectionRow, VariableOffsets, sectioned_virtual_list, virtual_grid,
        virtual_list, virtual_list_variable, virtual_list_with_end_reached,
    };
    pub use crate::blocks::chat::{
        Conversation, GroupPosition, MessageDirection, Receipt, chat_input_dock,
        conversation_row, message_bubble, message_media_bubble, swipeable_conversation_row,
        typing_indicator,
    };
    pub use crate::blocks::commerce::{
        HeroSlide, Listing, PriceLine, ProductDetail, ReviewStats, Slot, TimelineStep,
        booking_slot_picker, filter_chip_rail, hero_carousel, listing_card,
        listing_card_with_detail, order_timeline, price_breakdown_card, product_detail,
        review_summary, sticky_checkout_bar,
    };
    pub use crate::blocks::dashboard::{
        LedgerItem, LiveValue, Metric, Trend, activity_ledger_row, data_list_card, key_value_row, metric_card,
    };
    pub use crate::blocks::social::{
        Comment, Lightbox, MediaTile, Post, Profile, StoryItem, comment_thread, composer_bar,
        media_collage, media_collage_with_lightbox, media_lightbox, post_card,
        post_card_with_lightbox, profile_cover, profile_header, reaction_pill_bar, story_rail,
    };
    pub use crate::blocks::{Tone, icon_button, ink_on, status_pill};
    pub use crate::motion::{
        DEFAULT_STAGGER_MS, Keyframe, Kinetic, Motion, MotionKind, MotionModifiers, MotionTransform,
        NodeMotion, ParallaxHeader, PlayHandle, Spring, SwipeAction, animate, animate_to,
        animated_counter, like_burst, parallax_scroll_header, parallel, pull_to_refresh, scroll_to,
        scroll_to_x, sequence, stagger, staggered_entrance, swipe_action_row,
    };
    pub use crate::motion_recipes::{
        Side, bounce, collapse, expand, fade_in, fade_out, pop_back, pop_out, press_down, press_up,
        push_in, push_under, scale_in, scale_out, shake as shake_motion, sheet_in, sheet_out,
        slide_in, slide_out, spring_entrance, stagger_entrance,
    };
    pub use crate::presets::{MATERIAL3_BASELINE_SEED, Preset};
    pub use crate::shader::{Shaded, Shader, ShaderPreset};
    pub use crate::hero::{HERO_SPRING, Heroic};
    pub use crate::physics::{FeedbackStyle, SpringTracker, Tactile};
    pub use crate::ergonomics::{
        Column, Modal, Pressable, Row, ScrollView, Spacer, Stack, VirtualGrid, VirtualList,
    };
    pub use crate::perf::ScionPerfOverlay;
    pub use crate::kit::accordion::accordion;
    pub use crate::kit::breadcrumb::breadcrumb;
    pub use crate::kit::command_palette::{Command, command_palette};
    pub use crate::kit::data_table::{TableColumn, data_table};
    pub use crate::kit::navigation_bar::navigation_bar;
    pub use crate::kit::popover::{MenuItem, dropdown_menu, popover};
    pub use crate::composer::{ComposerConfig, composer_dock};
    pub use crate::markdown::{
        InlineSpan, MarkdownBlock, MarkdownDoc, UnifiedDiffHunk, UnifiedDiffLine,
        UnifiedDiffLineKind, diff_view, escape_single_tildes, markdown_view, parse_diff_hunks,
        parse_markdown,
    };
    pub use crate::native::{
        NATIVE_TAB_BAR_HEIGHT, NativeAppBar, NativeTabs, native_action_sheet, native_action_sheet_from, native_calendar_picker, native_context_menu, native_date_picker,
        native_dropdown_menu, native_select_picker, native_stepper, native_tab_bar, native_tab_bar_height, native_time_picker,
        native_toolbar,
    };
    pub use crate::rich::{RichText, Span, linkify, reactive_rich_text, rich_text, sale_price};
    pub use crate::typography::{
        DISPLAY_SCALE_CAP, TextRole, TextStyle, Typography, reactive_styled_text, styled_text,
    };
    pub use crate::responsive::{
        AdaptiveScaffold, Breakpoint, ListDetailPane, MasterDetail, NavChrome, PageScaffold,
        ReadableContainer, ResponsiveExt, ResponsiveGrid,
    };
    pub use scion_core::{
        columns_for_min_width, fluid_font, HeightClass, ResponsiveValue, WidthClass,
        WindowSizeClass,
    };
    pub use crate::theme::{Elevated, Elevation, Theme, contrast_ratio, relative_luminance};
    pub use crate::run_app;
    pub use scion_layout::lifecycle::request_rebuild;
    pub use scion_core::*;
    // Over the core's, which knows no platform.
    pub use scion_platform::signed_out;
    pub use scion_layout::{
        ABOVE_BAR_TAG, OVER_PAGE_TAG, SAFE_BOTTOM_TAG, SAFE_NO_BOTTOM_TAG, SAFE_SIDES_TAG,
        SAFE_TOP_IF_IMMERSIVE_TAG, SAFE_TOP_TAG, UNDER_BAR_TAG,
    };
    pub use scion_layout::{
        GridColumns, LayoutEngine, MockTextMeasurer, TextMeasurer, TextTraits,
    };
    pub use scion_platform::{
        BiometricKind, Biometrics, CameraCapture, CapturedPhoto, Clipboard, Coordinates, DeepLinks,
        HapticStyle, Haptics, LifecycleEvent, Location, PermissionStatus, PlatformError, PushToken,
        SecureStorage, WebAuth, browser, qr, speech, storage,
    };
    // Host mocks of the capability traits: debug builds only, never in a shipped app.
    #[cfg(debug_assertions)]
    pub use scion_platform::{
        MockBiometrics, MockCameraCapture, MockDeepLinks, MockLocation, MockPushToken, MockWebAuth,
    };
    pub use crate::router_host::{RouterHost, TabBarStyle, TransitionStyle};
    pub use scion_router::{
        DeepLinkTarget, EntryId, Route, RouteEntry, RouteFixture, Router, RouterBloc, RouterEvent,
        RouterState, ScreenState, SheetPresentation, TransitionKind,
    };
    #[cfg(feature = "ota")]
    pub use scion_ota::{
        AppIdentity, OtaBootOutcome, OtaError, OtaManager, OtaSession, PatchManifest, TrustedKeys,
        configure_manager, configure_patch,
    };
}

/// Registers the entry point of a Project Scion app's library without introducing any proc-macros,
/// Gradle files, or Java/Kotlin boilerplate into user code: `JNI_OnLoad` on Android, and the
/// `scion_app_main` that the Xcode host project of `scion open ios` calls on iOS.
///
/// `launch` names a function that runs once per process, before the app is built and also when the
/// system starts the process for a background task and no screen follows. It is the place for
/// [`background::handle`](scion_core::background::handle). An app with a `main.rs` calls it there too,
/// before [`run_app`]:
///
/// ```
/// use scion_ui::prelude::*;
///
/// fn build_app(rt: &mut Runtime) {
///     rt.build(|cx| cx.text("Hello").id());
/// }
///
/// fn on_launch() {
///     let _ = background::handle("com.example.shop.refresh", background::TaskKind::Refresh, |task| {
///         task.finish(true);
///     });
/// }
///
/// scion_ui::android_entry!(build_app, launch = on_launch);
/// # fn main() {}
/// ```
///
/// Expands to nothing that runs on other targets.
#[macro_export]
macro_rules! android_entry {
    ($builder:expr $(,)?) => {
        $crate::android_entry!($builder, launch = || {});
    };
    ($builder:expr, launch = $launch:expr $(,)?) => {
        #[cfg(target_os = "android")]
        #[doc(hidden)]
        #[allow(missing_docs, unsafe_code)]
        #[unsafe(no_mangle)]
        pub extern "system" fn JNI_OnLoad(
            vm: $crate::__android::LoadingVm,
            reserved: *mut ::std::ffi::c_void,
        ) -> i32 {
            $crate::__android::on_load_register_app(vm, reserved, $launch, |rt| {
                let _ = ($builder)(rt);
            })
        }

        // So that a desktop build checks it too.
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        const _: fn() = $launch;

        #[cfg(target_os = "ios")]
        #[doc(hidden)]
        #[allow(missing_docs, unsafe_code)]
        #[unsafe(no_mangle)]
        pub extern "C" fn scion_app_main() {
            ($launch)();
            $crate::run_app(|rt| {
                let _ = ($builder)(rt);
            })
        }
    };
}

/// Launches a Project Scion application on the active target platform.
///
/// - On iOS (`target_os = "ios"`), enters `UIApplication::main` via `scion-ios` and mounts
///   authentic UIKit views directly on the main thread.
/// - On Android (`target_os = "android"`), registers the builder with `scion-android`'s JNI bridge.
/// - On desktop hosts, executes a headless layout & mutation verification pass so `cargo run`
///   works anywhere.
pub fn run_app(builder: impl Fn(&mut Runtime) + Send + Sync + 'static) {
    #[cfg(target_os = "ios")]
    {
        scion_ios::run_ios_app(builder);
    }

    #[cfg(target_os = "android")]
    {
        scion_android::register_android_app(builder);
    }

    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        let mut rt = Runtime::with_viewport(Viewport {
            width: 375.0,
            height: 812.0,
            scale_factor: 3.0,
            font_scale: 1.0,
            dark_mode: false,
            safe_insets: Insets {
                top: 47.0,
                bottom: 34.0,
                left: 0.0,
                right: 0.0,
            },
            keyboard_height: 0.0,
            ..Viewport::default()
        });
        builder(&mut rt);

        let mount_ops = rt.flush_mutations();
        let mut layout = LayoutEngine::new();
        let mut measurer = MockTextMeasurer::new();
        let phone_ops = layout.compute(&mut rt, &mut measurer);

        println!(
            "Scion headless preview: mounted {} nodes ({} mount ops, {} phone layout ops at 375x812)",
            rt.node_count(),
            mount_ops.len(),
            phone_ops.len()
        );
    }
}
