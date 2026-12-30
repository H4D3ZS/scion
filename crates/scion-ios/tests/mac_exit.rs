//! An app that shows a view of its own ends without a crash.
//!
//! `exit` destroys the thread's storage, and with it the app state, while the list of the app's views may be gone
//! already. That was a panic inside a destructor, which aborts: a crash report for an app that only ended.
//!
//! It needs UIKit on the main thread, so it has no test harness and runs only when it is asked for, on a Mac:
//! `cargo test -p scion-ios --target aarch64-apple-ios-macabi --test mac_exit`.

#[cfg(target_env = "macabi")]
fn main() {
    use std::cell::RefCell;

    use objc2::MainThreadMarker;
    use objc2_core_foundation::CGRect;
    use objc2_ui_kit::UIView;
    use scion_core::Runtime;
    use scion_ios::{IosMounter, register_platform_view};

    thread_local! {
        static APP: RefCell<Option<(IosMounter, Runtime)>> = const { RefCell::new(None) };
    }

    let mtm = MainThreadMarker::new().expect("the main thread");
    // The storage of the state first, as in an app: what is used later is destroyed earlier.
    APP.with(|app| assert!(app.borrow().is_none()));
    register_platform_view("map", mtm, |mtm| UIView::initWithFrame(mtm.alloc(), CGRect::ZERO));
    let mut runtime = Runtime::new();
    runtime.build(|cx| {
        cx.screen(|cx| {
            cx.platform_view("map").width(100.0).height(100.0);
        });
    });
    let mut mounter = IosMounter::new(UIView::initWithFrame(mtm.alloc(), CGRect::ZERO), mtm);
    let ops = runtime.flush_mutations();
    mounter.apply_ops(&ops, &runtime);
    assert!(mounter.mounted_view_count() >= 2, "the view is mounted");
    APP.with(|app| *app.borrow_mut() = Some((mounter, runtime)));
    println!("ending");
    std::process::exit(0);
}

#[cfg(not(target_env = "macabi"))]
fn main() {}
