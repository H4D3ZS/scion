//! Live UIKit observers for IME keyboard frames, Dynamic Type content size categories,
//! safe-area insets, and light/dark appearance traits.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_foundation::{
    NSLocale, NSLocaleLanguageDirection, NSNotification, NSNotificationCenter, NSObject,
    NSObjectProtocol, NSProcessInfoPowerStateDidChangeNotification, NSValue,
};
use objc2_ui_kit::{
    NSValueUIGeometryExtensions, UIApplication, UIApplicationDidReceiveMemoryWarningNotification,
    UIContentSizeCategoryDidChangeNotification,
    UIKeyboardFrameEndUserInfoKey, UIKeyboardWillChangeFrameNotification, UIScreen,
    UITraitEnvironment, UIUserInterfaceStyle, UIView, UIWindow,
};
use scion_core::{Insets, LayoutDirection, LifecycleEvent, Viewport};

use crate::app::{handle_content_size_change, handle_keyboard_height_change, handle_lifecycle};
use crate::common::{content_size_category_to_font_scale, normalize_viewport};

define_class!(
    /// Main-thread `NSNotificationCenter` observer forwarding live iOS keyboard and
    /// Dynamic Type notifications into `scion-ios`'s reactive layout pipeline.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionNotificationObserver"]
    pub struct ScionNotificationObserver;

    unsafe impl NSObjectProtocol for ScionNotificationObserver {}

    impl ScionNotificationObserver {
        #[unsafe(method(keyboardWillChangeFrame:))]
        fn keyboard_will_change_frame(&self, notification: &NSNotification) {
            let Some(user_info) = notification.userInfo() else {
                return;
            };
            // SAFETY: `UIKeyboardFrameEndUserInfoKey` is a static UIKit key whose value is an `NSValue` wrapping `CGRect`.
            let kb_height = unsafe {
                let raw: Option<Retained<AnyObject>> =
                    user_info.objectForKey(UIKeyboardFrameEndUserInfoKey);
                let Some(obj) = raw else {
                    return;
                };
                let Some(val) = obj.downcast_ref::<NSValue>() else {
                    return;
                };
                let end_frame = val.CGRectValue();
                let mtm = MainThreadMarker::new_unchecked();
                #[allow(deprecated)]
                let screen_height = UIScreen::mainScreen(mtm).bounds().size.height;
                (screen_height - end_frame.origin.y).max(0.0) as f32
            };
            handle_keyboard_height_change(kb_height);
        }

        #[unsafe(method(contentSizeCategoryDidChange:))]
        fn content_size_category_did_change(&self, _notification: &NSNotification) {
            let mtm = MainThreadMarker::from(self);
            let font_scale = read_current_font_scale(mtm);
            handle_content_size_change(font_scale);
        }

        #[unsafe(method(powerStateDidChange:))]
        fn power_state_did_change(&self, _notification: &NSNotification) {
            // Posted on an arbitrary queue; re-pace on the main queue.
            dispatch2::DispatchQueue::main().exec_async(crate::app::handle_display_change);
        }

        #[unsafe(method(didReceiveMemoryWarning:))]
        fn did_receive_memory_warning(&self, _notification: &NSNotification) {
            handle_lifecycle(LifecycleEvent::LowMemory);
        }
    }
);

impl ScionNotificationObserver {
    /// Allocates and registers observers for keyboard frame and Dynamic Type changes on
    /// `NSNotificationCenter::defaultCenter()`.
    pub fn register(mtm: MainThreadMarker) -> Retained<Self> {
        let observer: Retained<Self> =
            // SAFETY: `NSObject`'s `init` is valid for a subclass with `()` ivars.
            unsafe { msg_send![mtm.alloc::<Self>(), init] };

        let center = NSNotificationCenter::defaultCenter();
        // SAFETY: `observer` is kept retained for the app lifetime and implements all three selectors.
        unsafe {
            center.addObserver_selector_name_object(
                observer.as_ref(),
                sel!(keyboardWillChangeFrame:),
                Some(UIKeyboardWillChangeFrameNotification),
                None,
            );
            center.addObserver_selector_name_object(
                observer.as_ref(),
                sel!(contentSizeCategoryDidChange:),
                Some(UIContentSizeCategoryDidChangeNotification),
                None,
            );
            center.addObserver_selector_name_object(
                observer.as_ref(),
                sel!(powerStateDidChange:),
                Some(NSProcessInfoPowerStateDidChangeNotification),
                None,
            );
            center.addObserver_selector_name_object(
                observer.as_ref(),
                sel!(didReceiveMemoryWarning:),
                Some(UIApplicationDidReceiveMemoryWarningNotification),
                None,
            );
        }

        observer
    }
}

/// Reads the current Dynamic Type `font_scale` multiplier from `UIApplication`.
pub(crate) fn read_current_font_scale(mtm: MainThreadMarker) -> f32 {
    let category = UIApplication::sharedApplication(mtm).preferredContentSizeCategory();
    content_size_category_to_font_scale(&category.to_string())
}

/// Reads live [`Viewport`] geometry, scale factor, safe-area insets, dark mode, and Dynamic Type
/// font scale from UIKit's key window and root view.
pub(crate) fn read_viewport_from_window(
    window: &UIWindow,
    root_view: &UIView,
    keyboard_height: f32,
    mtm: MainThreadMarker,
) -> Viewport {
    let bounds = root_view.bounds();
    let width = if bounds.size.width > 0.0 {
        bounds.size.width as f32
    } else {
        window.bounds().size.width as f32
    };
    let height = if bounds.size.height > 0.0 {
        bounds.size.height as f32
    } else {
        window.bounds().size.height as f32
    };

    let scale_factor = window
        .windowScene()
        .map(|scene| scene.screen().scale() as f32)
        .unwrap_or_else(|| {
            #[allow(deprecated)]
            {
                UIScreen::mainScreen(mtm).scale() as f32
            }
        });
    let font_scale = read_current_font_scale(mtm);
    // The root view reports zero insets until it is attached and laid out (first mount, mid
    // rotation); the window always knows the live device insets, so take the larger per edge.
    let view = root_view.safeAreaInsets();
    let win = window.safeAreaInsets();
    let safe_insets = Insets {
        top: view.top.max(win.top) as f32,
        bottom: view.bottom.max(win.bottom) as f32,
        left: view.left.max(win.left) as f32,
        right: view.right.max(win.right) as f32,
    };

    // SAFETY: Reading `userInterfaceStyle` on the main thread from `traitCollection` is safe.
    let dark_mode = unsafe {
        root_view.traitCollection().userInterfaceStyle() == UIUserInterfaceStyle::Dark
    };

    let viewport = normalize_viewport(
        width,
        height,
        scale_factor,
        font_scale,
        dark_mode,
        safe_insets,
        keyboard_height,
    );
    Viewport {
        direction: read_layout_direction(),
        ..viewport
    }
}

/// Reads the reading direction of the OS language. UIKit's own layout direction stays left-to-right
/// unless the bundle holds `.lproj` translations, and Scion apps keep theirs in Rust.
fn read_layout_direction() -> LayoutDirection {
    let language = NSLocale::preferredLanguages().firstObject();
    match language.map(|language| NSLocale::characterDirectionForLanguage(&language)) {
        Some(NSLocaleLanguageDirection::RightToLeft) => LayoutDirection::Rtl,
        _ => LayoutDirection::Ltr,
    }
}
