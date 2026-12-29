//! Brownfield embedding: [`ScionViewController`] mounts one registered Scion screen inside an
//! existing UIKit app, without taking over the `AppDelegate`, the window or the host's router.
//!
//! The host registers screens by name ([`register_screen`]), creates a controller for one of
//! them with initial props ([`ScionViewController::new`], or from Swift / Objective-C through the
//! C entry point `scion_embed_view_controller`) and pushes or presents it like any other
//! controller. The screen reads the props with `cx.host_props()` and talks back through
//! `scion_core::host::emit_event`, which the controller forwards to the sink the host installed
//! ([`set_event_sink`] / `scion_embed_set_event_sink`) after the flush that emitted it.
//!
//! One Scion runtime runs per process, for the controller that is on screen. It ends with the
//! controller. One that comes to the screen while another is there waits until that one has left;
//! one that comes back is built again, with the props it was made with.
//!
//! The host keeps its notification delegate and its URL handling. It hands a link that belongs to a
//! Scion screen over with [`open_url`] / `scion_embed_open_url`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_void};

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_ui_kit::{UIStatusBarStyle, UITraitCollection, UIViewController};
use scion_core::{LifecycleEvent, Runtime, host::HostEvent};

use crate::app::AppBuilder;
use crate::common::EmbedSlot;

type EventSink = Box<dyn Fn(&HostEvent)>;
type CEventSink = extern "C" fn(name: *const c_char, payload_json: *const c_char);
/// `(entry_point, message, file, line, thread)`; strings valid for the call, `file` empty when
/// unknown, `line` 0 when unknown.
type CCrashSink = extern "C" fn(*const c_char, *const c_char, *const c_char, u32, *const c_char);

thread_local! {
    static SCREENS: RefCell<HashMap<String, AppBuilder>> = RefCell::new(HashMap::new());
    static EVENT_SINK: RefCell<Option<EventSink>> = const { RefCell::new(None) };
    static C_EVENT_SINK: RefCell<Option<CEventSink>> = const { RefCell::new(None) };
}

/// Registers the screen `name` builds, for [`ScionViewController::new`] and the C entry point.
/// Call it before the host creates the controller (at app start, from `scion_app_main` or the
/// Rust side of the host app).
pub fn register_screen(name: impl Into<String>, builder: impl Fn(&mut Runtime) + 'static) {
    SCREENS.with(|s| {
        s.borrow_mut().insert(name.into(), std::rc::Rc::new(builder));
    });
}

/// The builder registered for `name`.
pub(crate) fn screen(name: &str) -> Option<AppBuilder> {
    SCREENS.with(|s| s.borrow().get(name).cloned())
}

/// Installs where the screen's events go (a Rust closure in the host app).
pub fn set_event_sink(sink: impl Fn(&HostEvent) + 'static) {
    EVENT_SINK.with(|s| *s.borrow_mut() = Some(Box::new(sink)));
}

/// Opens `url` in the embedded screen, as a deep link of the app: the screen's router follows it, now
/// or when a screen is first shown. For a link the host was opened with, and for one it found in a
/// notification.
pub fn open_url(url: &str) {
    crate::launch::arrive(scion_core::LaunchReason::Link { url: url.to_owned() }, None);
}

/// Drains the events the last flush emitted into the Rust and C sinks. Called by the app loop.
pub(crate) fn forward_host_events() {
    let events = scion_core::host::take_events();
    if events.is_empty() {
        return;
    }
    EVENT_SINK.with(|s| {
        if let Some(sink) = s.borrow().as_ref() {
            for event in &events {
                sink(event);
            }
        }
    });
    C_EVENT_SINK.with(|s| {
        if let Some(sink) = *s.borrow() {
            for event in &events {
                if let (Ok(name), Ok(payload)) = (CString::new(event.name.as_str()), CString::new(event.payload.as_str())) {
                    sink(name.as_ptr(), payload.as_ptr());
                }
            }
        }
    });
}

/// Instance variables of [`ScionViewController`].
pub struct ScionViewControllerIvars {
    /// Tells one controller from another, also after it is gone.
    number: u64,
    entry: String,
    props: String,
}

impl Drop for ScionViewControllerIvars {
    fn drop(&mut self) {
        let number = self.number;
        // UIKit may let go of a controller from inside a flush, or off the main thread.
        dispatch2::DispatchQueue::main().exec_async(move || crate::app::release_embedded(number));
    }
}

define_class!(
    /// A `UIViewController` whose view is one Scion screen. Create it with
    /// [`ScionViewController::new`]; push, present or embed it as a child controller.
    #[unsafe(super(UIViewController))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionViewController"]
    #[ivars = ScionViewControllerIvars]
    pub struct ScionViewController;

    impl ScionViewController {
        #[unsafe(method(viewDidLayoutSubviews))]
        fn view_did_layout_subviews(&self) {
            // SAFETY: forwarding to the superclass on the main thread.
            unsafe {
                let _: () = msg_send![super(self), viewDidLayoutSubviews];
            }
            scion_core::crash::guard_mut("ScionViewController.viewDidLayoutSubviews", || (), || {
                self.boot_if_needed();
                crate::app::handle_view_controller_viewport_change(MainThreadMarker::from(self), None);
            });
        }

        #[unsafe(method(viewSafeAreaInsetsDidChange))]
        fn view_safe_area_insets_did_change(&self) {
            // SAFETY: forwarding to the superclass on the main thread.
            unsafe {
                let _: () = msg_send![super(self), viewSafeAreaInsetsDidChange];
            }
            scion_core::crash::guard_mut("ScionViewController.viewSafeAreaInsetsDidChange", || (), || {
                crate::app::handle_view_controller_viewport_change(MainThreadMarker::from(self), None);
            });
        }

        #[unsafe(method(traitCollectionDidChange:))]
        fn trait_collection_did_change(&self, previous: Option<&UITraitCollection>) {
            // SAFETY: forwarding to the superclass on the main thread.
            unsafe {
                let _: () = msg_send![super(self), traitCollectionDidChange: previous];
            }
            scion_core::crash::guard_mut("ScionViewController.traitCollectionDidChange", || (), || {
                crate::app::handle_trait_change(MainThreadMarker::from(self));
            });
        }

        #[unsafe(method(viewWillAppear:))]
        fn view_will_appear(&self, animated: bool) {
            // SAFETY: forwarding to the superclass on the main thread.
            unsafe {
                let _: () = msg_send![super(self), viewWillAppear: animated];
            }
            if self.shows_the_runtime() {
                crate::app::handle_lifecycle(LifecycleEvent::Foreground);
            }
        }

        #[unsafe(method(viewDidAppear:))]
        fn view_did_appear(&self, animated: bool) {
            // SAFETY: forwarding to the superclass on the main thread.
            unsafe {
                let _: () = msg_send![super(self), viewDidAppear: animated];
            }
            // During the transition the screen it covers may still have been there, with the runtime.
            if !self.shows_the_runtime()
                && let Some(view) = self.view()
            {
                view.setNeedsLayout();
            }
        }

        #[unsafe(method(viewDidDisappear:))]
        fn view_did_disappear(&self, animated: bool) {
            // SAFETY: forwarding to the superclass on the main thread.
            unsafe {
                let _: () = msg_send![super(self), viewDidDisappear: animated];
            }
            if self.shows_the_runtime() {
                crate::app::handle_lifecycle(LifecycleEvent::Background);
            }
        }

        /// The style last set with `scion::system_ui`, else the one that is legible on the screen.
        #[unsafe(method(preferredStatusBarStyle))]
        fn preferred_status_bar_style(&self) -> UIStatusBarStyle {
            match crate::app::status_bar_style() {
                Some(style) => style,
                // SAFETY: forwarding to the superclass on the main thread.
                None => unsafe { msg_send![super(self), preferredStatusBarStyle] },
            }
        }

        #[unsafe(method(prefersStatusBarHidden))]
        fn prefers_status_bar_hidden(&self) -> bool {
            match crate::app::status_bar() {
                Some((_, hidden)) => hidden,
                // SAFETY: forwarding to the superclass on the main thread.
                None => unsafe { msg_send![super(self), prefersStatusBarHidden] },
            }
        }
    }
);

impl ScionViewController {
    /// A controller for the screen registered as `entry`, built with `props` (JSON by
    /// convention; `cx.host_props()` returns it).
    pub fn new(mtm: MainThreadMarker, entry: impl Into<String>, props: impl Into<String>) -> Retained<Self> {
        thread_local! {
            static NEXT: std::cell::Cell<u64> = const { std::cell::Cell::new(1) };
        }
        let this = mtm.alloc::<Self>().set_ivars(ScionViewControllerIvars {
            number: NEXT.with(|next| next.replace(next.get() + 1)),
            entry: entry.into(),
            props: props.into(),
        });
        // SAFETY: `init` is the designated initializer of `UIViewController` (no nib).
        unsafe { msg_send![super(this), init] }
    }

    fn shows_the_runtime(&self) -> bool {
        crate::app::embed_slot(self.ivars().number) == EmbedSlot::Mine
    }

    /// Boots the process runtime into this controller's view once the view is in a window (the
    /// viewport needs the window's safe area) and no other screen shows one.
    fn boot_if_needed(&self) {
        match crate::app::embed_slot(self.ivars().number) {
            EmbedSlot::Mine => return,
            EmbedSlot::Free => {}
            EmbedSlot::Taken => {
                crate::app::log_unsupported_once("a second Scion screen beside one that is on screen; it waits until that one has left");
                return;
            }
        }
        let mtm = MainThreadMarker::from(self);
        let Some(view) = self.view() else { return };
        let Some(window) = view.window() else { return };
        let Some(builder) = screen(&self.ivars().entry) else {
            eprintln!("[scion] no screen registered as `{}`; call scion::brownfield::register_screen first", self.ivars().entry);
            return;
        };
        scion_core::host::set_props(self.ivars().props.clone());
        let nav = self.navigationController();
        crate::app::boot_embedded(self.ivars().number, window, view, nav, builder, mtm);
        crate::app::handle_lifecycle(LifecycleEvent::Foreground);
    }
}

/// Reads a C string argument; `None` for a null or non-UTF-8 pointer.
///
/// # Safety
/// `ptr` is null or points to a NUL-terminated string that outlives the call.
unsafe fn c_arg(ptr: *const c_char) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    // SAFETY: the caller guarantees a valid NUL-terminated string.
    unsafe { CStr::from_ptr(ptr) }.to_str().ok().map(str::to_string)
}

/// C entry point for Swift / Objective-C hosts: a retained (+1) `UIViewController *` for the
/// screen registered as `entry`, built with `props_json`. Returns null when no screen has that
/// name. The caller owns the reference (`Unmanaged<UIViewController>.fromOpaque(ptr)
/// .takeRetainedValue()` in Swift).
///
/// # Safety
/// `entry` and `props_json` are null or NUL-terminated strings valid for the call; must run on
/// the main thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn scion_embed_view_controller(entry: *const c_char, props_json: *const c_char) -> *mut c_void {
    scion_core::crash::guard_mut("scion_embed_view_controller", std::ptr::null_mut, || {
        let Some(mtm) = MainThreadMarker::new() else {
            eprintln!("[scion] scion_embed_view_controller must run on the main thread");
            return std::ptr::null_mut();
        };
        // SAFETY: the caller upholds the string contract.
        let (entry, props) = unsafe { (c_arg(entry), c_arg(props_json)) };
        let Some(entry) = entry else { return std::ptr::null_mut() };
        if screen(&entry).is_none() {
            eprintln!("[scion] no screen registered as `{entry}`");
            return std::ptr::null_mut();
        }
        let controller = ScionViewController::new(mtm, entry, props.unwrap_or_default());
        Retained::into_raw(controller).cast::<AnyObject>().cast::<c_void>()
    })
}

/// C entry point for [`open_url`].
///
/// # Safety
/// `url` is null or a NUL-terminated string valid for the call; must run on the main thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn scion_embed_open_url(url: *const c_char) {
    scion_core::crash::guard_mut("scion_embed_open_url", || (), || {
        // SAFETY: the caller upholds the string contract.
        if let Some(url) = unsafe { c_arg(url) } {
            open_url(&url);
        }
    });
}

/// C entry point: installs the callback that receives every event a screen emits
/// (`name`, `payload_json`; both valid for the duration of the call).
#[unsafe(no_mangle)]
pub extern "C" fn scion_embed_set_event_sink(sink: Option<CEventSink>) {
    C_EVENT_SINK.with(|s| *s.borrow_mut() = sink);
}

/// C entry point: installs the callback that receives every Rust panic caught at a native entry
/// point (the FFI firewall), as a structured report for the host's crash reporter.
#[unsafe(no_mangle)]
pub extern "C" fn scion_embed_set_crash_sink(sink: Option<CCrashSink>) {
    let Some(sink) = sink else { return };
    scion_core::crash::install_panic_hook();
    scion_core::crash::set_crash_sink(move |report| {
        let entry = CString::new(report.entry_point.as_str()).unwrap_or_default();
        let message = CString::new(report.message.as_str()).unwrap_or_default();
        let file = CString::new(report.file.as_deref().unwrap_or("")).unwrap_or_default();
        let thread = CString::new(report.thread.as_str()).unwrap_or_default();
        sink(entry.as_ptr(), message.as_ptr(), file.as_ptr(), report.line.unwrap_or(0), thread.as_ptr());
    });
}
