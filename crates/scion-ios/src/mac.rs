//! The app in a window on a Mac: what `scion dev --device mac` asks the host for.
//!
//! This is the same UIKit host, built for Mac Catalyst. A window there has the size its scene lets it have, and the
//! safe area of a title bar, so a phone's size and insets are set here. Nothing of this is in a build for a phone,
//! nor in a release build: the module is compiled for `macabi` with debug assertions (`cfg(scion_mac)`), and for nothing else.

use objc2::rc::Retained;
use objc2::msg_send;
use objc2_core_foundation::CGSize;
use objc2_foundation::NSObject;
use objc2_ui_kit::{UIEdgeInsets, UIViewController, UIWindow, UIWindowScene};

/// `<width>x<height>` in points.
const WINDOW: &str = "SCION_MAC_WINDOW";
/// `<top>,<bottom>` in points: the safe area of the phone the window stands for.
const INSETS: &str = "SCION_MAC_INSETS";
/// Set by the terminal that started the app: the app ends when that process does.
const TIED: &str = "SCION_MAC_TIED";

/// The file in the app's temporary directory that holds its process number, while it runs.
const RUNNING: &str = "scion-mac.pid";
/// The file there that asks for a picture. It holds the path to write it to.
const PICTURE_WANTED: &str = "scion-picture-wanted";

/// Two numbers with `between` them.
fn pair(name: &str, between: char) -> Option<(f64, f64)> {
    let text = std::env::var(name).ok()?;
    let (first, second) = text.split_once(between)?;
    Some((first.trim().parse().ok()?, second.trim().parse().ok()?))
}

/// Gives the window of `scene` the size it is to have, and no title over the app.
pub(crate) fn size_scene(scene: &UIWindowScene) {
    if let Some((width, height)) = pair(WINDOW, 'x')
        && let Some(limits) = scene.sizeRestrictions()
    {
        let size = CGSize { width, height };
        limits.setMinimumSize(size);
        limits.setMaximumSize(size);
    }
    // SAFETY: `titlebar` is a property every `UIWindowScene` has on a Mac, and `titleVisibility` an `NSInteger` of it,
    // where 1 is `UITitlebarTitleVisibilityHidden`. The bindings leave out what exists only there.
    unsafe {
        let bar: Option<Retained<NSObject>> = msg_send![scene, titlebar];
        if let Some(bar) = bar {
            let _: () = msg_send![&bar, setTitleVisibility: 1_isize];
        }
    }
}

/// Makes the safe area under `root` that of the phone. The window has one of its own, for the title bar, which counts
/// towards it.
pub(crate) fn inset(root: &UIViewController, window: &UIWindow) {
    let Some((top, bottom)) = pair(INSETS, ',') else { return };
    let has = window.safeAreaInsets();
    root.setAdditionalSafeAreaInsets(UIEdgeInsets {
        top: (top - has.top).max(0.0),
        bottom: (bottom - has.bottom).max(0.0),
        left: 0.0,
        right: 0.0,
    });
}

/// Ends the app with the terminal that started it, also when that was killed and could not say so.
pub(crate) fn follow_parent() {
    if std::env::var_os(TIED).is_none() {
        return;
    }
    let parent = std::os::unix::process::parent_id();
    // How `scion device screenshot --platform ios --id mac` finds this app, and leaves what it wants.
    let _ = std::fs::write(std::env::temp_dir().join(RUNNING), std::process::id().to_string());
    std::thread::spawn(move || {
        let wanted = std::env::temp_dir().join(PICTURE_WANTED);
        while std::os::unix::process::parent_id() == parent {
            if let Ok(to) = std::fs::read_to_string(&wanted)
                && std::fs::remove_file(&wanted).is_ok()
            {
                dispatch2::DispatchQueue::main().exec_async(move || {
                    if let Err(why) = crate::app::capture::as_it_is(std::path::Path::new(&to)) {
                        eprintln!("[scion] no picture: {why}");
                    }
                });
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
        quit(0);
    });
}

/// The window was closed. On a phone the process stays for the next scene; here nobody could open one.
pub(crate) fn window_closed() {
    if std::env::var_os(TIED).is_some() {
        quit(0);
    }
}

/// Ends the process now. `exit` would destroy the thread's app state while UIKit still calls into it.
pub(crate) fn quit(code: i32) -> ! {
    unsafe extern "C" {
        fn _exit(code: i32) -> !;
    }
    // SAFETY: ends the process; there is nothing to keep.
    unsafe { _exit(code) }
}
