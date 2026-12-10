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
//! One Scion runtime runs per process on Day 1: the first controller boots it; a second one shows
//! an empty view and logs why.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_void};

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_ui_kit::{UITraitCollection, UIViewController};
use scion_core::{LifecycleEvent, Runtime, host::HostEvent};

use crate::app::AppBuilder;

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
    entry: String,
    props: String,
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
                crate::app::handle_view_controller_viewport_change(MainThreadMarker::from(self), None);
                crate::app::handle_display_change();
            });
        }

        #[unsafe(method(viewWillAppear:))]
        fn view_will_appear(&self, animated: bool) {
            // SAFETY: forwarding to the superclass on the main thread.
            unsafe {
                let _: () = msg_send![super(self), viewWillAppear: animated];
            }
            crate::app::handle_lifecycle(LifecycleEvent::Foreground);
        }

        #[unsafe(method(viewDidDisappear:))]
        fn view_did_disappear(&self, animated: bool) {
            // SAFETY: forwarding to the superclass on the main thread.
            unsafe {
                let _: () = msg_send![super(self), viewDidDisappear: animated];
            }
            crate::app::handle_lifecycle(LifecycleEvent::Background);
        }
    }
);

impl ScionViewController {
    /// A controller for the screen registered as `entry`, built with `props` (JSON by
    /// convention; `cx.host_props()` returns it).
    pub fn new(mtm: MainThreadMarker, entry: impl Into<String>, props: impl Into<String>) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(ScionViewControllerIvars {
            entry: entry.into(),
            props: props.into(),
        });
        // SAFETY: `init` is the designated initializer of `UIViewController` (no nib).
        unsafe { msg_send![super(this), init] }
    }

    /// Boots the process runtime into this controller's view the first time the view is in a
    /// window (the viewport needs the window's safe area).
    fn boot_if_needed(&self) {
        if crate::app::runtime_booted() {
            return;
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
        crate::app::boot_embedded(window, view, nav, builder, mtm);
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
