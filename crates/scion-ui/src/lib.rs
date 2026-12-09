//! Public user-facing facade crate for Project Scion (`use scion_ui::prelude::*;`).
//!
//! User applications depend only on `scion-ui`, staying 100% Safe Rust with zero
//! procedural macros and zero nested generic widget types.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use scion_core::Runtime;
#[cfg(not(any(target_os = "ios", target_os = "android")))]
use scion_core::{Insets, Viewport};
#[cfg(not(any(target_os = "ios", target_os = "android")))]
use scion_layout::{LayoutEngine, MockTextMeasurer};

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

/// Convenient glob import for Project Scion applications (`use scion_ui::prelude::*;`).
pub mod prelude {
    pub use crate::chrome::{GLASS_DOCK_TAG, NativeChrome, SHEET_CONTENT_TAG};
    pub use crate::components::{
        AlertDialog, BottomSheet, ButtonVariant, Carousel, Checkbox, FormField, MediaCard,
        PasswordField, ProductCard, ProgressBar, SegmentedControl, StatTile, StatusBanner,
        StatusKind, TabDock, TextArea, Toast, ToggleSwitch, alert_dialog, app_bar, avatar,
        avatar_reactive, badge, bottom_sheet, button, card, carousel, checkbox, chip, chip_colors,
        divider, divider_labeled, empty_state, form_field, list_row, media_card, password_field,
        product_card, progress_bar, search_field, segmented_control, skeleton, stat_tile,
        status_banner, stepper, sticky_bar, swatch, swatch_style, tab_dock, text_area, text_field,
        toast, toggle_switch,
    };
    pub use crate::icon::Icon;
    pub use crate::adaptive::{
        Density, NAV_RAIL_WIDTH, SCROLL_RESET_TAG, adaptive_nav, nav_rail, reset_scroll_on,
    };
    pub use crate::presets::Preset;
    pub use crate::typography::{
        DISPLAY_SCALE_CAP, TextRole, TextStyle, Typography, reactive_styled_text, styled_text,
    };
    pub use crate::responsive::{
        Breakpoint, MasterDetail, PageScaffold, ResponsiveExt, ResponsiveGrid,
    };
    pub use crate::theme::{Theme, contrast_ratio, relative_luminance};
    pub use crate::run_app;
    pub use scion_core::*;
    pub use scion_layout::{LayoutEngine, MockTextMeasurer, TextMeasurer};
    pub use scion_platform::{
        BiometricKind, Biometrics, CameraCapture, CapturedPhoto, Clipboard, Coordinates, DeepLinks,
        HapticStyle, Haptics, LifecycleEvent, Location, MockBiometrics, MockCameraCapture,
        MockDeepLinks, MockLocation, MockPushToken, MockWebAuth, PermissionStatus, PlatformError,
        PushToken, SecureStorage, WebAuth,
    };
    pub use scion_router::{Route, Router, RouterBloc, RouterEvent, RouterState, SheetPresentation};
    #[cfg(feature = "ota")]
    pub use scion_ota::{OtaBootOutcome, OtaError, OtaManager, OtaSession, PatchManifest, configure_patch};
}

/// Registers the Android `cdylib` entry point (`JNI_OnLoad`) for a Project Scion app
/// without introducing any proc-macros, Gradle files, or Java/Kotlin boilerplate into user code.
///
/// Expands to a no-op on non-Android targets.
#[macro_export]
macro_rules! android_entry {
    ($builder:expr) => {
        #[cfg(target_os = "android")]
        #[allow(unsafe_code)]
        #[unsafe(no_mangle)]
        pub extern "system" fn JNI_OnLoad(
            vm: *mut ::std::ffi::c_void,
            reserved: *mut ::std::ffi::c_void,
        ) -> i32 {
            $crate::__android::on_load_register_app(vm.cast(), reserved, |rt| {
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
