use std::cell::{Cell, RefCell};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use dispatch2::{DispatchQueue, DispatchTime};
use objc2::rc::Retained;
use objc2::{MainThreadMarker, Message};
use objc2_ui_kit::{
    UIApplication, UIControl, UIControlEvents, UILabel, UISegmentedControl, UITabBarController, UITraitEnvironment,
    UIUserInterfaceStyle, UIView, UIViewController, UIWindowScene,
};
use scion_core::native::{self, part};
use scion_core::{A11yState, Align, Dimension, Runtime, Signal, UiContext};

/// Set for the copy that runs as an app.
pub const INSIDE: &str = "SCION_TEST_INSIDE";

const TABS: [&str; 4] = ["Day", "Night", "Closed", "Find"];
const SEGMENTS: [&str; 3] = ["Small", "Large", "Sold out"];

/// Puts this program into a bundle, opens it and waits for its word.
pub fn start(what: &str) {
    let dir = std::env::temp_dir().join(format!("scion-mac-answers-{what}-{}", std::process::id()));
    let contents = dir.join("Answers.app/Contents");
    let program = contents.join("MacOS/answers");
    std::fs::create_dir_all(contents.join("MacOS")).unwrap();
    std::fs::create_dir_all(dir.join("home/tmp")).unwrap();
    std::fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
    std::fs::write(contents.join("Info.plist"), PLIST).unwrap();
    let signed = Command::new("codesign").args(["--force", "--sign", "-"]).arg(dir.join("Answers.app")).output().unwrap();
    assert!(signed.status.success(), "{}", String::from_utf8_lossy(&signed.stderr));
    let mut app = Command::new(&program)
        .env(INSIDE, what)
        .env("SCION_MAC_BARS", "phone")
        .env("SCION_MAC_WINDOW", "393x852")
        .env("SCION_DEVTOOLS", "0")
        // Never the home of whoever runs this.
        .env("HOME", dir.join("home"))
        .env("CFFIXED_USER_HOME", dir.join("home"))
        .env("TMPDIR", dir.join("home/tmp"))
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    let began = Instant::now();
    let ended = loop {
        if let Some(ended) = app.try_wait().unwrap() {
            break Some(ended);
        }
        if began.elapsed() > Duration::from_secs(40) {
            let _ = app.kill();
            let _ = app.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let _ = std::fs::remove_dir_all(&dir);
    match ended {
        Some(ended) if ended.success() => println!("test mac_answers, {what} ... ok"),
        Some(ended) => panic!("the app ended with {ended}"),
        None => panic!("the app did not come to an end"),
    }
}

const PLIST: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>dev.scion.test.answers</string>
<key>CFBundleExecutable</key><string>answers</string>
<key>CFBundleName</key><string>Answers</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>1.0</string>
<key>CFBundleVersion</key><string>1</string>
<key>CFBundleSupportedPlatforms</key><array><string>MacOSX</string></array>
<key>LSMinimumSystemVersion</key><string>13.1</string>
<key>UIDeviceFamily</key><array><integer>2</integer></array>
<key>UIApplicationSceneManifest</key><dict>
<key>UIApplicationSupportsMultipleScenes</key><false/>
<key>UISceneConfigurations</key><dict><key>UIWindowSceneSessionRoleApplication</key><array><dict>
<key>UISceneConfigurationName</key><string>Default Configuration</string></dict></array></dict></dict>
</dict></plist>
"#;

thread_local! {
    /// The tab and the size the app has, and how often it was asked for another.
    static APP: Cell<Option<(Signal<usize>, Signal<usize>)>> = const { Cell::new(None) };
    /// Whether the third tab has its other name. The search tab gives it to it, so its press leads to a bar with other tabs.
    static RENAMED: Cell<Option<Signal<bool>>> = const { Cell::new(None) };
    static ALERT: Cell<Option<Signal<bool>>> = const { Cell::new(None) };
    static ASKED: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
}

/// Items of a request, of which the app refuses the one at `refused`.
fn items(cx: &mut UiContext<'_>, labels: &'static [&'static str], chosen: Signal<usize>, refused: usize) {
    let renamed = RENAMED.get().expect("the app was built");
    for (i, label) in labels.iter().enumerate() {
        let options = if *label == "Find" { ":search" } else { "" };
        cx.button(*label)
            .tag(format!("{}{options}:symbol=circle", part::ITEM))
            .hidden(true)
            .reactive(move |patch| {
                patch.set_a11y_state(A11yState::selected(chosen.get() == i));
                if *label == "Closed" && renamed.get() {
                    patch.set_text("Shut");
                }
            })
            .on_tap(move || {
                ASKED.with_borrow_mut(|asked| asked.push(label));
                if i != refused {
                    chosen.set(i);
                }
                match *label {
                    "Find" => RENAMED.get().expect("the app was built").set(true),
                    "Small" => ALERT.get().expect("the app was built").set(true),
                    _ => {}
                }
            });
    }
}

fn build(rt: &mut Runtime) {
    rt.build(|cx| {
        let (tab, size) = (cx.create_signal(0usize), cx.create_signal(0usize));
        APP.set(Some((tab, size)));
        RENAMED.set(Some(cx.create_signal(false)));
        let alert = cx.create_signal(false);
        ALERT.set(Some(alert));
        cx.screen(|cx| {
            cx.zstack(|cx| {
                // The page of the second tab is black, and the bar over it has to change with it.
                cx.view(|_| {})
                    .width(Dimension::Percent(100.0))
                    .height(Dimension::Percent(100.0))
                    .reactive(move |patch| {
                        patch.set_background_color(if tab.get() == 1 { 0x0000_00FF } else { 0xFFFF_FFFF });
                    });
                cx.view(|cx| items(cx, &SEGMENTS, size, 2))
                    .tag(native::SEGMENTED)
                    .width(300.0)
                    .height(44.0)
                    .align_self(Align::Center);
                cx.view(|cx| {
                    cx.text("Delete the file?").tag(part::TITLE).hidden(true);
                    cx.button("Keep").tag("scion:part:item:cancel").hidden(true).on_tap(move || alert.set(false));
                    cx.switch(alert).tag(part::OPEN).hidden(true);
                })
                .tag(native::ALERT)
                .hidden(true);
                cx.view(|cx| items(cx, &TABS, tab, 2))
                    .tag(native::TAB_BAR)
                    // Legible on white, and not on black.
                    .text_color(0x1D24_33FF)
                    .width(Dimension::Percent(100.0))
                    .height(83.0)
                    .align_self(Align::End);
            })
            .width(Dimension::Percent(100.0))
            .height(Dimension::Percent(100.0));
        })
        .ignore_safe_area();
    });
}

pub fn run() -> ! {
    // Light, whatever this Mac is.
    later(1000, || {
        wear(UIUserInterfaceStyle::Light);
        crate::lines::check();
    });
    later(2500, || {
        let bar = bar();
        // One after the other, each on a turn of its own, as a finger would.
        press_tab(&bar, "Night");
        later(400, move || {
            assert_eq!((shown(&bar), app().0), (1, 1), "the tab the app went to; asked {:?}", asked());
            press_tab(&bar, "Closed");
            later(400, move || {
                assert!(asked().contains(&"Closed"), "the app was asked");
                assert_eq!((shown(&bar), app().0), (1, 1), "a tab that the app refuses is not shown");
                press_tab(&bar, "Day");
                later(400, move || {
                    assert_eq!((shown(&bar), app().0), (0, 0), "back on the white page");
                    let pressed = bar.tabs();
                    press_tab(&bar, "Find");
                    later(400, move || {
                        assert_eq!((shown(&bar), app().0), (3, 3), "the search tab");
                        assert!(bar.tabs().iter().zip(&pressed).all(|(now, then)| !std::ptr::eq(&*now, &*then)), "the press gave the bar other tabs");
                        segments();
                    });
                });
            });
        });
    });
    scion_ios::run_ios_app(build)
}

fn segments() {
    let segments: Retained<UISegmentedControl> =
        find(&root().view().expect("a view")).into_iter().next().expect("a segmented control");
    let press = |at: isize| {
        // UIKit moves the control first, and then says so.
        segments.setSelectedSegmentIndex(at);
        segments.sendActionsForControlEvents(UIControlEvents::ValueChanged);
    };
    press(1);
    assert_eq!((segments.selectedSegmentIndex(), app().1), (1, 1));
    press(2);
    assert_eq!((segments.selectedSegmentIndex(), app().1), (1, 1), "a segment that the app refuses goes back");
    // Its handler opens the alert.
    press(0);
    assert_eq!(asked(), ["Night", "Closed", "Day", "Find", "Large", "Sold out", "Small"], "the app is asked once for each press");
    dialog();
}

/// Turns the window light or dark, as the system would.
fn wear(style: UIUserInterfaceStyle) {
    root().view().and_then(|view| view.window()).expect("a window").setOverrideUserInterfaceStyle(style);
}

fn style(of: &UIViewController) -> UIUserInterfaceStyle {
    // SAFETY: reading a trait on the main thread.
    unsafe { of.traitCollection().userInterfaceStyle() }
}

/// The system turns dark while an alert is open.
fn dialog() {
    later(900, || {
        let alert = root().presentedViewController().expect("the alert is open");
        assert_eq!(style(&alert), UIUserInterfaceStyle::Light);
        wear(UIUserInterfaceStyle::Dark);
        later(900, move || {
            let now = root().presentedViewController().expect("the alert is still open");
            assert_eq!(now, alert, "the same one, and not another that was opened for it");
            assert_eq!(style(&alert), UIUserInterfaceStyle::Dark, "it follows the app");
            println!("tabs, segments and an alert: as the app has them");
            std::process::exit(0);
        });
    });
}

pub fn later(ms: u64, then: impl FnOnce() + 'static) {
    let mtm = MainThreadMarker::new().expect("the main thread");
    let then = dispatch2::MainThreadBound::new(then, mtm);
    let when = DispatchTime::try_from(Duration::from_millis(ms)).unwrap();
    let run = move || then.into_inner(MainThreadMarker::new().expect("the main queue"))();
    DispatchQueue::main().after(when, run).unwrap();
}

fn app() -> (usize, usize) {
    let (tab, size) = APP.get().expect("the app was built");
    (tab.get_untracked(), size.get_untracked())
}

fn asked() -> Vec<&'static str> {
    ASKED.with_borrow(Clone::clone)
}

fn root() -> Retained<UIViewController> {
    let mtm = MainThreadMarker::new().expect("the main thread");
    let scenes = UIApplication::sharedApplication(mtm).connectedScenes();
    let windows = scenes.iter().filter_map(|scene| scene.downcast::<UIWindowScene>().ok()).flat_map(|scene| scene.windows().to_vec());
    windows.filter_map(|window| window.rootViewController()).next().expect("a window with a controller")
}

/// The controller of the tab bar.
fn bar() -> Retained<UITabBarController> {
    let mut open = vec![root()];
    while let Some(controller) = open.pop() {
        match controller.downcast::<UITabBarController>() {
            Ok(bar) => return bar,
            Err(other) => open.extend(other.childViewControllers().to_vec()),
        }
    }
    panic!("the host made no controller for the tab bar")
}

fn shown(bar: &UITabBarController) -> usize {
    let selected = bar.selectedTab().expect("a tab is selected");
    // The object itself: two tabs of one identifier are equal to UIKit.
    bar.tabs().iter().position(|tab| std::ptr::eq(&*tab, &*selected)).expect("and it is one of the bar's")
}

/// Every view of a kind in `view`, in order.
fn find<T: objc2::DowncastTarget>(view: &UIView) -> Vec<Retained<T>> {
    let mut found: Vec<Retained<T>> = view.retain().downcast::<T>().into_iter().collect();
    for child in view.subviews() {
        found.extend(find::<T>(&child));
    }
    found
}

/// Presses the button of a tab. It has nothing for VoiceOver before that runs, but it shows its title.
fn press_tab(bar: &UITabBarController, name: &str) {
    let buttons: Vec<Retained<UIControl>> = find(&bar.view().expect("its view"));
    let title = |button: &UIControl| find::<UILabel>(button).first().and_then(|label| label.text()).map(|text| text.to_string());
    let button = buttons.iter().find(|button| title(button).as_deref() == Some(name)).unwrap_or_else(|| {
        panic!("no tab `{name}` among {:?}", buttons.iter().map(|button| title(button)).collect::<Vec<_>>())
    });
    button.sendActionsForControlEvents(UIControlEvents::TouchDown);
    button.sendActionsForControlEvents(UIControlEvents::TouchUpInside);
}
