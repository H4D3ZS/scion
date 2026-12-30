//! The app in a window on a Mac: what `scion dev --device mac` asks the host for.
//!
//! This is the same UIKit host, built for Mac Catalyst. A window there has the size its scene lets it have, and the
//! safe area of a title bar, so a phone's size and insets are set here. Nothing of this is in a build for a phone,
//! nor in a release build: the module is compiled for `macabi` with debug assertions (`cfg(scion_mac)`), and for nothing else.

use std::cell::Cell;

use objc2::rc::Retained;
use objc2::msg_send;
use objc2_core_foundation::CGSize;
use objc2_foundation::NSObject;
use objc2_ui_kit::{UIEdgeInsets, UIViewController, UIWindow, UIWindowScene};
use scion_core::Viewport;

/// `<width>x<height>` in points.
const WINDOW: &str = "SCION_MAC_WINDOW";
/// `<top>,<bottom>` in points: the safe area of the phone the window stands for.
const INSETS: &str = "SCION_MAC_INSETS";
/// `phone` for the bars an iPhone has. A window has the idiom of an iPad.
const BARS: &str = "SCION_MAC_BARS";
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

/// Whether the bars are to be those of a phone.
pub(crate) fn has_bars_of_a_phone() -> bool {
    std::env::var(BARS).is_ok_and(|bars| bars == "phone")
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

thread_local! {
    /// Whether the window has had the size it was asked to have.
    static SIZED: Cell<bool> = const { Cell::new(false) };
    /// The size the app was built for.
    static BUILT_FOR: Cell<Option<(f32, f32)>> = const { Cell::new(None) };
}

/// `viewport`, with the size the window is going to have while it does not have it yet. The scene opens at a size of its
/// own, as wide as the screen, and takes the one it is limited to only later: an app that computes a width once, as it
/// may on a phone, would keep the wrong one.
pub(crate) fn soon(viewport: Viewport) -> Viewport {
    let Some((width, height)) = pair(WINDOW, 'x') else { return viewport };
    let (width, height) = (width as f32, height as f32);
    // A Mac rounds the window to its own points, which are larger.
    if (viewport.width - width).abs() <= 2.0 && (viewport.height - height).abs() <= 3.0 {
        SIZED.with(|sized| sized.set(true));
    }
    let shown = if SIZED.with(Cell::get) { viewport } else { Viewport { width, height, ..viewport } };
    BUILT_FOR.with(|built| built.set(built.get().or(Some((shown.width, shown.height)))));
    shown
}

/// The size the app was built for, for whoever looks at it.
pub(crate) fn built_for() -> Option<(f32, f32)> {
    BUILT_FOR.with(Cell::get)
}

/// Makes the safe area under `root` that of the phone. The window has one of its own, for the title bar, which counts
/// towards it, and which it gets only once it is on the screen: so this runs again whenever the safe area changes.
pub(crate) fn inset(root: &UIViewController, window: &UIWindow) {
    if crate::app::capture::is_running() {
        return;
    }
    let Some((top, bottom)) = pair(INSETS, ',') else { return };
    let has = window.safeAreaInsets();
    let (top, bottom) = ((top - has.top).max(0.0), (bottom - has.bottom).max(0.0));
    let now = root.additionalSafeAreaInsets();
    // Setting it changes the safe area again.
    if (now.top - top).abs() > 0.1 || (now.bottom - bottom).abs() > 0.1 {
        root.setAdditionalSafeAreaInsets(UIEdgeInsets { top, bottom, left: 0.0, right: 0.0 });
    }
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
        crate::app::capture::quit(0);
    });
}

/// The window was closed. On a phone the process stays for the next scene; here nobody could open one.
pub(crate) fn window_closed() {
    if std::env::var_os(TIED).is_some() {
        crate::app::capture::quit(0);
    }
}
