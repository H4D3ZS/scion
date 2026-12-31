//! Shows one screen after the other in the real host and writes down what UIKit made of each: a picture, and the tree
//! of native views. `scion verify --native` generates the program that calls [`run`].
//!
//! What is written is the same in every run. The display link is stopped, and the frames it would have driven are
//! stepped by hand, a fixed number of them, so that motion and timers end where they end every time. Core Animation is
//! made to finish at once, the cursor of a text field is not drawn, and a picture counts when two in a row are equal.
//!
//! Debug builds for Mac Catalyst and for a Simulator only (`cfg(scion_capture)`): no build for a phone has this, and no
//! release build. On a Simulator nothing starts it but a program that was generated for it.

mod tree;

use std::cell::RefCell;
use std::io::Write;
#[cfg(scion_mac)]
use std::path::Path;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchTime};
use objc2::rc::Retained;
use objc2::{AnyThread, MainThreadMarker, Message, msg_send};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::NSString;
use objc2_quartz_core::CAMediaTiming;
use objc2_ui_kit::{
    UIColor, UIEdgeInsets, UIGraphicsImageRenderer, UIGraphicsImageRendererContext, UINavigationController, UITextField,
    UITextView, UIUserInterfaceStyle, UIView, UIWindow,
};
use scion_core::devtools::json;
use scion_core::{Insets, LayoutDirection, Runtime, Viewport};

use super::{APP_STATE, IosAppState, Shown, boot_state, release_runtime, with_state};
use scion_core::ingress::HostCell;

/// One way to look at a screen.
#[derive(Clone, Debug)]
pub struct Look {
    /// Its name, and that of the files.
    pub name: String,
    /// Width of the window in points. Zero leaves the size and the safe area to the device.
    pub width: f32,
    /// Height of it.
    pub height: f32,
    /// Safe area at the top.
    pub top: f32,
    /// Safe area at the bottom.
    pub bottom: f32,
    /// Dark appearance.
    pub dark: bool,
    /// How much larger than usual text is.
    pub font_scale: f32,
    /// From right to left.
    pub rtl: bool,
}

/// Something done to an app.
pub type Act = Rc<dyn Fn(&mut Runtime)>;

/// One screen of an app.
pub struct Screen {
    /// Its name.
    pub name: String,
    /// Builds the app.
    pub build: Act,
    /// Goes to the screen, once the app is on the one it launches on.
    pub open: Option<Act>,
}

/// Frames stepped before a screen is looked at: three seconds of them.
const FRAMES: u32 = 180;
/// Frames stepped in one turn of the main queue. What works in the background gets its turn in between.
const FRAMES_A_TURN: u32 = 60;
const FRAME_S: f64 = 1.0 / 60.0;
/// How long a screen may wait for its pictures, requests and tasks.
const PATIENCE: Duration = Duration::from_secs(3);
/// Pictures taken of a screen that does not hold still.
const PICTURES: u32 = 12;

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Show,
    Step(u32),
    Look(u32),
}

/// The window with its root view, and the controller that presents sheets.
#[derive(Clone)]
struct Place {
    window: Retained<UIWindow>,
    root: Retained<UIView>,
    nav: Retained<UINavigationController>,
}

struct Run {
    looks: Vec<Look>,
    screens: Vec<Screen>,
    out: PathBuf,
    place: Option<Place>,
    /// Which picture is next.
    at: usize,
    phase: Phase,
    /// The time the app is told.
    clock_s: f64,
    waiting_since: Option<Instant>,
    /// Whether the screen still waited when [`PATIENCE`] was over.
    gave_up: bool,
    before: Option<Vec<u8>>,
}

thread_local! {
    static RUN: RefCell<Option<Run>> = const { RefCell::new(None) };
    static LOOK: RefCell<Option<Look>> = const { RefCell::new(None) };
}

/// Shows every screen in every look, except the first `skip` of them, and writes `<screen>/<look>.png` and `.json` to
/// `out`. Ends the process.
pub fn run(looks: Vec<Look>, screens: Vec<Screen>, out: PathBuf, skip: usize) -> ! {
    // A screen that panics is lost, and says so at once. Otherwise the panic would cross UIKit and abort, and macOS
    // would hold the process for its crash report.
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        before(panic);
        quit(101);
    }));
    let run = Run {
        looks,
        screens,
        out,
        place: None,
        at: skip,
        phase: Phase::Show,
        clock_s: 1000.0,
        waiting_since: None,
        gave_up: false,
        before: None,
    };
    RUN.with(|cell| *cell.borrow_mut() = Some(run));
    super::run_ios_app(|_| {})
}

/// The name of a screen as that of a directory.
#[must_use]
pub fn directory(screen: &str) -> String {
    let name: String = screen.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '-' }).collect();
    let name = name.trim_matches('-').to_string();
    if name.is_empty() { "screen".to_string() } else { name }
}

/// `viewport` as the look that is shown has it. The system has one text size and one language for every app.
pub(crate) fn seen(viewport: Viewport) -> Viewport {
    LOOK.with(|look| match &*look.borrow() {
        Some(look) => Viewport {
            font_scale: look.font_scale,
            dark_mode: look.dark,
            safe_insets: if look.width > 0.0 {
                Insets { top: look.top, bottom: look.bottom, left: 0.0, right: 0.0 }
            } else {
                viewport.safe_insets
            },
            direction: if look.rtl { LayoutDirection::Rtl } else { LayoutDirection::Ltr },
            ..viewport
        },
        None => viewport,
    })
}

/// Where the host ends the lines of `text` in a view `width` points wide, in units of UTF-16. For the test that compares them with
/// those of a `UILabel`.
#[must_use]
pub fn line_ends(text: &str, size: f64, weight: u16, width: f64) -> Vec<usize> {
    let traits = scion_layout::TextTraits::default();
    let (font, setting) = (crate::fonts::font(&traits, size, weight), crate::text_layout::Setting::new(&traits, size, false));
    let string = crate::text_layout::attributed(text, &font, None, &setting);
    crate::text_layout::lay_out(&string, &font, &setting, width).ends
}

/// Whether [`run`] was called.
#[cfg(scion_mac)]
pub(crate) fn is_running() -> bool {
    LOOK.with(|look| look.borrow().is_some()) || RUN.with(|run| run.borrow().is_some())
}

/// The window is there. Takes it over, if [`run`] was called.
pub(super) fn begin(window: &Retained<UIWindow>, root: &Retained<UIView>, nav: &Retained<UINavigationController>) {
    let begins = RUN.with(|cell| {
        let place = Place { window: window.clone(), root: root.clone(), nav: nav.clone() };
        cell.borrow_mut().as_mut().map(|run| run.place = Some(place)).is_some()
    });
    if begins {
        next_turn(Duration::from_millis(100));
    }
}

fn next_turn(after: Duration) {
    let when = DispatchTime::try_from(after).unwrap_or(DispatchTime::NOW);
    let _ = DispatchQueue::main().after(when, turn);
}

fn turn() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let Some(mut run) = RUN.with(|cell| cell.borrow_mut().take()) else { return };
    let wait = run.step(mtm);
    RUN.with(|cell| *cell.borrow_mut() = Some(run));
    next_turn(wait);
}

fn say(line: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

impl Run {
    /// Does the next piece of work and says when to do the one after it.
    fn step(&mut self, mtm: MainThreadMarker) -> Duration {
        let (screen, look) = (self.at / self.looks.len().max(1), self.at % self.looks.len().max(1));
        let soon = Duration::from_millis(4);
        match self.phase {
            Phase::Show => {
                if self.looks.is_empty() || screen >= self.screens.len() {
                    say("{\"done\":true}");
                    quit(0);
                }
                let look = self.looks[look].clone();
                // Said first: when the app ends here, this is the screen it was.
                say(&format!(
                    "{{\"begin\":{},\"screen\":{},\"look\":{}}}",
                    self.at,
                    json::string(&self.screens[screen].name),
                    json::string(&look.name)
                ));
                self.show(screen, look, mtm);
                (self.phase, self.waiting_since, self.gave_up, self.before) = (Phase::Step(0), None, false, None);
                soon
            }
            Phase::Step(done) => {
                for _ in 0..FRAMES_A_TURN {
                    let at = self.clock_s;
                    self.clock_s += FRAME_S;
                    with_state(|state| state.on_vsync(at, at + FRAME_S));
                }
                let done = done + FRAMES_A_TURN;
                if done < FRAMES {
                    self.phase = Phase::Step(done);
                } else if is_waiting() && self.waiting_since.get_or_insert_with(Instant::now).elapsed() < PATIENCE {
                    // The time of the app stands still meanwhile. What arrives gets its frames afterwards.
                    self.phase = Phase::Step(FRAMES - FRAMES_A_TURN);
                    return Duration::from_millis(20);
                } else {
                    self.gave_up = is_waiting();
                    self.phase = Phase::Look(0);
                }
                soon
            }
            Phase::Look(taken) => {
                let Some(Place { window, .. }) = self.place.clone() else { return soon };
                hide_cursor(&window);
                let picture = picture(&window);
                let still = self.before.as_ref() == Some(&picture);
                if !still && taken + 1 < PICTURES {
                    self.before = Some(picture);
                    self.phase = Phase::Look(taken + 1);
                    // More and more time for what is still on its way.
                    return Duration::from_millis(u64::from(taken) * 12);
                }
                self.write(screen, look, &window, &picture, still, mtm);
                self.at += 1;
                self.phase = Phase::Show;
                soon
            }
        }
    }

    fn show(&mut self, screen: usize, look: Look, mtm: MainThreadMarker) {
        let Some(Place { window, root, nav }) = self.place.clone() else { return };
        if nav.presentedViewController().is_some() {
            nav.dismissViewControllerAnimated_completion(false, None);
        }
        release_runtime(Shown::Window);
        LOOK.with(|cell| *cell.borrow_mut() = Some(look.clone()));

        let style = if look.dark { UIUserInterfaceStyle::Dark } else { UIUserInterfaceStyle::Light };
        window.setOverrideUserInterfaceStyle(style);
        if look.width > 0.0 {
            let size = CGSize { width: f64::from(look.width), height: f64::from(look.height) };
            window.setFrame(CGRect { origin: CGPoint { x: 0.0, y: 0.0 }, size });
        }
        // The bars and system controls of UIKit have text of their own.
        let category = NSString::from_str(category(look.font_scale));
        // SAFETY: `traitOverrides` of a window takes any content size category, from iOS 17.
        unsafe {
            let overrides: Retained<objc2_foundation::NSObject> = msg_send![&window, traitOverrides];
            let _: () = msg_send![&overrides, setPreferredContentSizeCategory: &*category];
        }
        if look.width > 0.0
            && let Some(controller) = nav.topViewController()
        {
            controller.setAdditionalSafeAreaInsets(UIEdgeInsets { top: 0.0, left: 0.0, bottom: 0.0, right: 0.0 });
            window.layoutIfNeeded();
            let has = window.safeAreaInsets();
            controller.setAdditionalSafeAreaInsets(UIEdgeInsets {
                top: (f64::from(look.top) - has.top).max(0.0),
                left: 0.0,
                bottom: (f64::from(look.bottom) - has.bottom).max(0.0),
                right: 0.0,
            });
        }
        window.layoutIfNeeded();
        // Core Animation then ends at once.
        window.layer().setSpeed(1000.0);

        let builder = self.screens[screen].build.clone();
        let mut state = boot_state(window, root, Some(nav), Some(builder), mtm);
        if let Some(link) = state._display_link.take() {
            link.invalidate();
        }
        APP_STATE.with(|cell| drop(cell.install(state)));
        if let Some(open) = self.screens[screen].open.clone() {
            with_state(|state| {
                open(&mut state.runtime);
                state.flush_all(false);
            });
        }
    }

    fn write(&self, screen: usize, look: usize, window: &UIWindow, picture: &[u8], still: bool, mtm: MainThreadMarker) {
        let (screen, look) = (&self.screens[screen].name, &self.looks[look]);
        let dir = self.out.join(directory(screen));
        let tree = APP_STATE.with(|cell| cell.read(|state: &IosAppState| tree::describe(state, window, look, mtm)));
        let tree = tree.ok().flatten().unwrap_or_else(|| "null".to_string());
        let sheet = APP_STATE.with(|cell| cell.read(sheet_window)).ok().flatten().flatten();
        let written = std::fs::create_dir_all(&dir)
            .and_then(|()| std::fs::write(dir.join(format!("{}.png", look.name)), picture))
            .and_then(|()| match &sheet {
                Some(sheet) => std::fs::write(dir.join(format!("{}.sheet.png", look.name)), self::picture(sheet)),
                None => Ok(()),
            })
            .and_then(|()| std::fs::write(dir.join(format!("{}.json", look.name)), tree));
        let error = written.err().map_or("null".to_string(), |e| json::string(&e.to_string()));
        say(&format!(
            "{{\"end\":{},\"screen\":{},\"look\":{},\"still\":{still},\"waited\":{},\"tasks\":{},\"error\":{error}}}",
            self.at,
            json::string(screen),
            json::string(&look.name),
            self.gave_up || is_waiting(),
            APP_STATE.with(|cell| cell.read(|state| state.runtime.live_tasks())).ok().flatten().unwrap_or(0)
        ));
    }
}

/// Tasks of the app that run now.
static TASKS: AtomicUsize = AtomicUsize::new(0);

/// `task`, so that a picture waits for it.
pub(super) fn counted(task: Box<dyn FnOnce() + Send>) -> Box<dyn FnOnce() + Send> {
    /// Counts down also when the task panics.
    struct Running;
    impl Drop for Running {
        fn drop(&mut self) {
            TASKS.fetch_sub(1, Ordering::AcqRel);
        }
    }
    TASKS.fetch_add(1, Ordering::AcqRel);
    Box::new(move || {
        let _running = Running;
        task();
    })
}

/// The window of a sheet. On a Mac UIKit puts a sheet in one of its own, of a size of its own.
fn sheet_window(state: &IosAppState) -> Option<Retained<UIWindow>> {
    let sheet = state.window.rootViewController()?.presentedViewController()?;
    let window = sheet.viewIfLoaded()?.window()?;
    (!std::ptr::eq(&*window, &*state.window)).then_some(window)
}

/// Whether the app still waits for something that is not a matter of its clock.
fn is_waiting() -> bool {
    let tasks = APP_STATE.with(|cell| cell.read(|state| state.runtime.pending_tasks() > 0)).ok().flatten();
    // UIKit puts what is in a sheet there some turns after it was asked to, also without an animation.
    let presents = |state: &IosAppState| {
        let sheet = state.window.rootViewController().and_then(|root| root.presentedViewController());
        sheet.is_some_and(|sheet| sheet.isBeingPresented() || sheet.viewIfLoaded().is_none_or(|view| view.window().is_none()))
    };
    let presenting = APP_STATE.with(|cell| cell.read(presents)).ok().flatten();
    tasks == Some(true)
        || presenting == Some(true)
        || TASKS.load(Ordering::Acquire) > 0
        || APP_STATE.with(HostCell::pending)
        || scion_core::pending_requests() > 0
        || crate::images::is_loading()
        || crate::net::is_waiting()
}

/// A picture of `window` as it is on the screen, bars and materials included.
fn picture(window: &UIWindow) -> Vec<u8> {
    let bounds = window.bounds();
    let renderer = UIGraphicsImageRenderer::initWithBounds(UIGraphicsImageRenderer::alloc(), bounds);
    let drawn = window.retain();
    let draw = RcBlock::new(move |_: std::ptr::NonNull<UIGraphicsImageRendererContext>| {
        drawn.drawViewHierarchyInRect_afterScreenUpdates(bounds, true);
    });
    // SAFETY: the block runs before this returns and only draws.
    objc2::rc::autoreleasepool(|_| unsafe { renderer.PNGDataWithActions(RcBlock::as_ptr(&draw)) }.to_vec())
}

/// Takes the colour from the cursor of the field that is being edited, if one is: it blinks.
fn hide_cursor(view: &UIView) {
    if view.isFirstResponder() && (view.downcast_ref::<UITextField>().is_some() || view.downcast_ref::<UITextView>().is_some()) {
        // SAFETY: a valid colour, on the main thread.
        unsafe { view.setTintColor(Some(&UIColor::clearColor())) };
    }
    for child in view.subviews() {
        hide_cursor(&child);
    }
}

/// The category of the system whose text is nearest to `scale`.
fn category(scale: f32) -> &'static str {
    const ALL: [&str; 12] = [
        "UICTContentSizeCategoryXS",
        "UICTContentSizeCategoryS",
        "UICTContentSizeCategoryM",
        "UICTContentSizeCategoryL",
        "UICTContentSizeCategoryXL",
        "UICTContentSizeCategoryXXL",
        "UICTContentSizeCategoryXXXL",
        "UICTContentSizeCategoryAccessibilityM",
        "UICTContentSizeCategoryAccessibilityL",
        "UICTContentSizeCategoryAccessibilityXL",
        "UICTContentSizeCategoryAccessibilityXXL",
        "UICTContentSizeCategoryAccessibilityXXXL",
    ];
    let off = |name: &str| (crate::content_size_category_to_font_scale(name) - scale).abs();
    ALL.into_iter().min_by(|a, b| off(a).total_cmp(&off(b))).unwrap_or(ALL[3])
}

/// Writes a picture and the tree of the app as it runs, for `scion device screenshot --platform ios --id mac`.
#[cfg(scion_mac)]
pub(crate) fn as_it_is(to: &Path) -> Result<(), String> {
    let mtm = MainThreadMarker::new().ok_or("not on the main thread")?;
    // macOS stops the display link of a window that others cover, and an entrance then stands at its first frame.
    with_state(|state| {
        let mut left = FRAMES;
        while left > 0 && !state.motion_engine.is_idle() {
            state.step_motion(FRAME_S as f32);
            left -= 1;
        }
    });
    let window = APP_STATE.with(|cell| cell.read(|state| state.window.clone())).ok().flatten().ok_or("no window")?;
    let size = window.bounds().size;
    let viewport = APP_STATE.with(|cell| cell.read(|state| state.runtime.viewport())).ok().flatten().unwrap_or_default();
    let look = Look {
        name: "as it is".to_string(),
        width: size.width as f32,
        height: size.height as f32,
        top: viewport.safe_insets.top,
        bottom: viewport.safe_insets.bottom,
        dark: viewport.dark_mode,
        font_scale: viewport.font_scale,
        rtl: viewport.direction.is_rtl(),
    };
    let tree = APP_STATE.with(|cell| cell.read(|state| tree::describe(state, &window, &look, mtm))).ok().flatten();
    let fail = |e: std::io::Error| e.to_string();
    std::fs::write(to.with_extension("json"), tree.unwrap_or_default()).map_err(fail)?;
    // Last, and under its name only when it is whole: whoever asked waits for it.
    let partial = to.with_extension("partial");
    std::fs::write(&partial, picture(&window)).and_then(|()| std::fs::rename(&partial, to)).map_err(fail)
}

/// Ends the process now. `exit` would destroy the thread's app state while UIKit still calls into it.
pub(crate) fn quit(code: i32) -> ! {
    unsafe extern "C" {
        fn _exit(code: i32) -> !;
    }
    // SAFETY: ends the process; there is nothing to keep.
    unsafe { _exit(code) }
}
