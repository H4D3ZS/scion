//! The passcode, from the screens it is typed on to the two places it could be written: the device's
//! secure store, where it belongs, and the ledger, where it does not.
//!
//! The rules themselves are tested in `domain::passcode` and `security`, over a mock. This is the whole
//! of it together, over a ledger on a real disk.

mod common;

use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use common::{Harness, Scratch, viewport};
use scion::scion_platform::secure;
use scion::sdk::biometrics::{
    self, AuthCallback, BiometricAvailability, BiometricKind, BiometricOutcome, BiometricPromptOptions, BiometricProvider, SdkError,
};
use scion_finance::data::Day;
use scion_finance::routes::Route;
use scion_finance::store::Store;
use scion_finance::{build_screen, mount, mount_over, set_today};
use scion_ui::prelude::*;

const TODAY: Day = Day::new(2026, 12, 12);
const KEY: &str = "finance.passcode";

/// The secure store and the gate belong to the process, so these tests take turns. Each starts with
/// no passcode kept.
fn alone() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    secure::open().unwrap().delete(KEY).unwrap();
    turn
}

fn kept() -> Option<String> {
    secure::open().unwrap().get(KEY).unwrap().map(|bytes| String::from_utf8(bytes).unwrap())
}

fn dir(name: &str) -> Scratch {
    Scratch::new(&format!("passcode-{name}"))
}

fn on_disk(dir: &Path) -> String {
    fs::read_to_string(dir.join("scion-kv.json")).unwrap()
}

/// A cold start over `dir`: one screen, or the whole application.
fn launch(dir: &Path, route: Option<&Route>) -> (Harness, Store) {
    set_today(TODAY);
    let kept: Rc<Cell<Option<Store>>> = Rc::new(Cell::new(None));
    let handle = Rc::clone(&kept);
    let h = Harness::mount(viewport(375.0, false), scion_finance::ui::theme_for(false).surface, |rt| {
        rt.build(|cx| {
            let store = Store::at(cx, TODAY, dir);
            handle.set(Some(store));
            match route {
                Some(route) => build_screen(cx, store, route),
                None => mount(cx, store),
            };
        });
    });
    (h, kept.get().expect("the store"))
}

/// Types into the nth passcode entry of the screen.
fn type_code(h: &mut Harness, nth: usize, digits: &str) {
    let field = h
        .rt
        .nodes()
        .filter(|(id, n)| n.tag.as_deref() == Some("otp-field") && !h.hidden(*id))
        .map(|(id, _)| id)
        .nth(nth)
        .expect("a passcode entry");
    assert!(h.rt.enter_text(field, digits));
    h.relayout();
}

/// Rewrites the save as the version that kept the passcode in the ledger would have left it.
fn as_an_old_version_left_it(dir: &Path, digits: &str) {
    let (_h, store) = launch(dir, Some(&Route::Welcome));
    store.update_profile(|p| {
        p.onboarded = true;
        p.lock = true;
        p.legacy_pin = digits.into();
    });
    assert!(on_disk(dir).contains(&format!("\"pin\":\"{digits}\"")), "the old shape");
}

#[test]
fn a_passcode_set_on_the_phone_is_not_in_the_ledger() {
    let _turn = alone();
    let dir = dir("set");
    let (mut h, store) = launch(&dir, Some(&Route::SecuritySetup));
    type_code(&mut h, 0, "7391");
    assert!(h.tap_text("Finish setup"));
    assert!(store.profile().lock && store.profile().onboarded);
    assert_eq!(kept().as_deref(), Some("7391"));
    let saved = on_disk(&dir);
    assert!(!saved.contains("7391") && !saved.contains("\"pin\""), "the digits are in an ordinary file");
    assert!(saved.contains("\"lock\":true"), "and that there is a lock is not");
}

#[test]
fn a_locked_app_opens_to_its_passcode_and_to_nothing_else() {
    let _turn = alone();
    let dir = dir("open");
    let (mut h, _) = launch(&dir, Some(&Route::SecuritySetup));
    type_code(&mut h, 0, "7391");
    assert!(h.tap_text("Finish setup"));

    let (mut h, _) = launch(&dir, None);
    assert!(h.shows("Enter your passcode"), "{:?}", h.texts());
    for wrong in ["", "1111"] {
        type_code(&mut h, 0, wrong);
        assert!(h.tap_text("Unlock"));
        assert!(h.shows("That is not the passcode"), "`{wrong}`: {:?}", h.texts());
        assert!(!h.shows("Start over"), "a wrong answer is not offered the way out");
    }
    type_code(&mut h, 0, "7391");
    assert!(h.tap_text("Unlock"));
    assert!(h.shows("Net worth"), "{:?}", h.texts());
}

#[test]
fn the_last_digit_opens_the_lock_or_refuses() {
    let _turn = alone();
    let dir = dir("last-digit");
    let (mut h, _) = launch(&dir, Some(&Route::SecuritySetup));
    type_code(&mut h, 0, "7391");
    assert!(h.tap_text("Finish setup"));

    let (mut h, _) = launch(&dir, None);
    for (typed, says) in [("739", "Enter your passcode"), ("1111", "That is not the passcode"), ("7391", "Net worth")] {
        type_code(&mut h, 0, typed);
        h.rt.advance_clock(200);
        h.relayout();
        assert!(h.shows(says), "`{typed}`: {:?}", h.texts());
    }
}

/// The system turned dark, the app was built again, and stood on its lock.
#[test]
fn an_open_app_stays_open_when_the_phone_turns_dark() {
    let _turn = alone();
    let dir = dir("dark");
    let (mut h, _) = launch(&dir, Some(&Route::SecuritySetup));
    type_code(&mut h, 0, "7391");
    assert!(h.tap_text("Finish setup"));

    let (mut h, _) = launch(&dir, None);
    let again = |h: &mut Harness, is_open: bool| {
        let is_dark = h.rt.viewport().dark_mode;
        h.rt.set_viewport(viewport(375.0, !is_dark));
        let mut dark = h.rt.successor();
        assert!(dark.is_restyling());
        dark.build(|cx| {
            let store = Store::at(cx, TODAY, &*dir);
            mount_over(cx, store, is_open);
        });
        h.rt = dark;
        h.layout = scion_layout::LayoutEngine::new();
        h.relayout();
    };
    again(&mut h, false);
    assert!(h.shows("Enter your passcode"), "a locked one stays locked: {:?}", h.texts());
    type_code(&mut h, 0, "7391");
    assert!(h.tap_text("Unlock"));
    again(&mut h, true);
    assert!(h.shows("Net worth") && !h.shows("Enter your passcode"), "{:?}", h.texts());
}

/// A phone that recognises its owner, or somebody else, and counts how often it was asked to look.
#[derive(Clone)]
struct Sensor {
    is_owner: Arc<AtomicBool>,
    looks: Arc<AtomicUsize>,
    is_there: bool,
}

impl BiometricProvider for Sensor {
    fn availability(&self) -> BiometricAvailability {
        BiometricAvailability { kind: if self.is_there { BiometricKind::FaceId } else { BiometricKind::None }, can_authenticate: self.is_there }
    }

    fn authenticate(&self, options: &BiometricPromptOptions, callback: AuthCallback) {
        assert!(!options.fallback_to_passcode, "the passcode of the phone is not the one of the ledger");
        self.looks.fetch_add(1, Ordering::Relaxed);
        let is_owner = self.is_owner.load(Ordering::Relaxed);
        std::thread::spawn(move || callback(if is_owner { Ok(BiometricOutcome::Authenticated) } else { Err(SdkError::Cancelled) })).join().unwrap();
    }
}

#[test]
fn the_phone_may_recognise_its_owner_in_place_of_the_passcode() {
    let _turn = alone();
    let dir = dir("face");
    let sensor = Sensor { is_owner: Arc::new(AtomicBool::new(false)), looks: Arc::default(), is_there: true };
    biometrics::install(sensor.clone());
    let wait = |h: &mut Harness| {
        for _ in 0..3 {
            h.rt.advance_clock(500);
            // What came from another thread, which the host fetches when it is woken.
            h.rt.drain_inbox();
            h.relayout();
        }
    };
    let (mut h, store) = launch(&dir, Some(&Route::SecuritySetup));
    assert!(h.shows("Open with Face ID"), "it is not offered: {:?}", h.texts());
    type_code(&mut h, 0, "7391");
    assert!(h.tap_text("Finish setup"));
    assert!(store.profile().recognise && store.profile().lock);

    // Somebody else: the lock stays, and the passcode still opens it.
    let (mut h, _) = launch(&dir, None);
    wait(&mut h);
    assert_eq!(sensor.looks.load(Ordering::Relaxed), 1, "it looks once by itself");
    assert!(h.shows("Enter your passcode"), "{:?}", h.texts());

    sensor.is_owner.store(true, Ordering::Relaxed);
    assert!(h.tap_text("Use Face ID"));
    wait(&mut h);
    assert!(h.shows("Net worth"), "{:?}", h.texts());

    // On another phone the passcode is not there, and nobody that phone knows opens the ledger.
    secure::open().unwrap().delete(KEY).unwrap();
    let before = sensor.looks.load(Ordering::Relaxed);
    let (mut h, _) = launch(&dir, None);
    wait(&mut h);
    assert!(h.shows("Enter your passcode") && !h.shows("Use Face ID"), "{:?}", h.texts());
    assert_eq!(sensor.looks.load(Ordering::Relaxed), before);
    biometrics::install(Sensor { is_there: false, ..sensor });
}

#[test]
fn a_passcode_can_be_changed_and_then_turned_off() {
    let _turn = alone();
    let dir = dir("change");
    let (mut h, _) = launch(&dir, Some(&Route::SecuritySetup));
    type_code(&mut h, 0, "7391");
    assert!(h.tap_text("Finish setup"));

    let (mut h, _) = launch(&dir, Some(&Route::PinManagement));
    type_code(&mut h, 1, "2468");
    assert!(h.tap_text("Save"));
    assert_eq!(kept().as_deref(), Some("7391"), "changed without the one in force");
    type_code(&mut h, 0, "7391");
    assert!(h.tap_text("Save"));
    assert_eq!(kept().as_deref(), Some("2468"));

    let (mut h, store) = launch(&dir, Some(&Route::PinManagement));
    type_code(&mut h, 0, "2468");
    assert!(h.tap("Require a passcode", A11yRole::Switch));
    assert!(h.tap_text("Save"));
    assert!(!store.profile().lock);
    assert_eq!(kept(), None, "the digits outlived the lock");
}

#[test]
fn an_old_ledgers_passcode_is_moved_on_the_first_launch_and_still_opens_the_app() {
    let _turn = alone();
    let dir = dir("old");
    as_an_old_version_left_it(&dir, "7391");

    let (mut h, _) = launch(&dir, None);
    assert_eq!(kept().as_deref(), Some("7391"));
    assert!(!on_disk(&dir).contains("7391"), "it was copied out and left behind");
    type_code(&mut h, 0, "7391");
    assert!(h.tap_text("Unlock"));
    assert!(h.shows("Net worth"), "{:?}", h.texts());

    // So a copy set aside from now on does not carry it either.
    let half = on_disk(&dir).len() / 2;
    fs::write(dir.join("scion-kv.json"), &on_disk(&dir)[..half]).unwrap();
    let (_h, _) = launch(&dir, None);
    let copies: Vec<PathBuf> = fs::read_dir(&dir).unwrap().flatten().map(|f| f.path()).collect();
    let copy = copies.iter().find(|f| f.extension().is_some_and(|e| e == "corrupt")).expect("a copy");
    assert!(!fs::read_to_string(copy).unwrap().contains("7391"));
}

#[test]
fn a_ledger_whose_passcode_stayed_on_another_phone_can_only_be_started_over() {
    let _turn = alone();
    let dir = dir("restored");
    let (mut h, store) = launch(&dir, Some(&Route::SecuritySetup));
    store.update(|l| l.accounts[0].name = "Secret Account".into());
    type_code(&mut h, 0, "7391");
    assert!(h.tap_text("Finish setup"));
    secure::open().unwrap().delete(KEY).unwrap();

    let (mut h, store) = launch(&dir, None);
    type_code(&mut h, 0, "7391");
    assert!(h.tap_text("Unlock"));
    assert!(h.shows("This phone could not read your passcode"), "{:?}", h.texts());
    assert!(!h.shows("Secret Account"));
    let problems = h.audit("a lock with no key");
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    assert!(h.tap_text("Start over"));
    assert!(on_disk(&dir).contains("Secret Account"), "erased before it was confirmed");
    // The dialog's own button: the last one on the screen to say so.
    let confirm = h
        .rt
        .nodes()
        .filter(|(id, n)| n.text.as_deref() == Some("Start over") && !h.hidden(*id))
        .filter_map(|(_, n)| n.event_handlers.get(&EventKind::Tap).copied())
        .last()
        .expect("the dialog's button");
    h.rt.dispatch_event(confirm, EventPayload::Click);
    h.relayout();
    assert!(!store.profile().lock && !store.profile().onboarded);
    assert!(!on_disk(&dir).contains("Secret Account"));
    let (h, _) = launch(&dir, None);
    assert!(h.shows("Get started"), "{:?}", h.texts());
}
