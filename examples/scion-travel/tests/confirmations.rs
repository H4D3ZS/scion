//! What the application says after a change, when the disk took it and when it did not.
//!
//! The change is in memory either way, so the screen looks the same; the confirmation is the only
//! thing in front of the traveller that can say which of the two happened.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{Harness, viewport};
use scion_travel::data::{Day, PlaceKind, PlaceRef};
use scion_travel::routes::Route;
use scion_travel::store::Store;
use scion_travel::ui::App;
use scion_travel::{mount, set_today, theme_for};
use scion_ui::prelude::*;

const TODAY: Day = Day::new(2026, 12, 12);

/// The whole application over a save of its own, on `route`.
fn launched(name: &str, route: Route) -> (Harness, Store, App, PathBuf) {
    let dir = std::env::temp_dir().join(format!("scion-travel-confirm-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let (h, store, app) = relaunched(&dir, route);
    (h, store, app, dir)
}

fn relaunched(dir: &Path, route: Route) -> (Harness, Store, App) {
    set_today(TODAY);
    let vp = viewport(375.0, false);
    let mut held = None;
    let mut h = Harness::mount(vp, theme_for(false).surface, |rt| {
        rt.build(|cx| {
            let store = Store::at(cx, TODAY, dir);
            store.update_traveller(|me| me.onboarded = true);
            held = Some((store, mount(cx, store)));
        });
    });
    let (store, app) = held.unwrap();
    app.router.push(route);
    h.relayout();
    (h, store, app)
}

/// A directory where the store's temporary file goes, so every write fails until it is removed.
fn jam(dir: &Path) -> PathBuf {
    let part = dir.join("scion-kv.json.part");
    fs::create_dir(&part).unwrap();
    part
}

/// What the toast on the screen says, if there is one.
fn toast(h: &Harness) -> Option<String> {
    h.rt.nodes()
        .find(|(id, n)| n.tag.as_deref() == Some("toast-host") && !h.hidden(*id))
        .and_then(|(_, n)| n.a11y_label.clone())
}

#[test]
fn a_change_the_disk_took_is_confirmed() {
    let (mut h, store, _app, _dir) = launched("taken", Route::City(1));
    assert_eq!(toast(&h), None);
    assert!(h.tap("Save Lisbon", A11yRole::Button));
    assert!(store.is_saved(PlaceRef::new(PlaceKind::City, 1)));
    assert_eq!(toast(&h).as_deref(), Some("Lisbon saved"));
}

#[test]
fn a_change_the_disk_refused_is_not_called_saved() {
    let (mut h, _store, _app, dir) = launched("refused", Route::City(1));
    let part = jam(&dir);
    assert!(h.tap("Save Lisbon", A11yRole::Button));
    assert_eq!(toast(&h).as_deref(), Some("Your last change is not saved"));

    // Once the disk takes it, so does the confirmation.
    fs::remove_dir(part).unwrap();
    assert!(h.tap("Dismiss notification", A11yRole::Button));
    assert!(h.tap("Save Lisbon", A11yRole::Button));
    assert_eq!(toast(&h).as_deref(), Some("Lisbon removed"));
}

#[test]
fn no_screen_claims_a_save_the_disk_refused() {
    // Each of these said "Saved", "Renamed", "Journey created" or the like whatever happened.
    type Drive = fn(&mut Harness) -> bool;
    let cases: [(&str, Route, Drive); 7] = [
        ("settings", Route::Settings, |h| h.tap_text("Save")),
        ("rename", Route::ListDetail(1), |h| h.enter("Name", "Sooner") && h.tap_text("Rename")),
        ("journey", Route::JourneyForm(None), |h| h.enter("Name", "New") && h.tap_text("Create")),
        ("edit", Route::JourneyForm(Some(1)), |h| h.tap_text("Save")),
        ("stop", Route::AddStop(1, 0), |h| h.tap("Lagos, Portugal", A11yRole::Button) && h.tap_text("Add it")),
        ("unsave", Route::Saved, |h| h.tap_text("Delete")),
        ("list", Route::Lists, |h| {
            h.tap_text("Start a list") && h.enter("Name", "Winter") && h.tap_text("Create")
        }),
    ];
    for (name, route, drive) in cases {
        let (mut h, _store, _app, dir) = launched(name, route);
        jam(&dir);
        assert!(drive(&mut h), "{name}: the screen could not be driven: {:?}", h.texts());
        assert_eq!(toast(&h).as_deref(), Some("Your last change is not saved"), "{name}");
    }
}

#[test]
fn a_save_that_was_set_aside_does_not_cast_doubt_on_the_ones_after_it() {
    // `storage_fault()` keeps reporting the damaged save for the whole session, and saving works.
    let (_h, _store, _app, dir) = launched("aside", Route::City(1));
    fs::write(dir.join("scion-kv.json"), "{ not json").unwrap();
    let (mut h, store, _app) = relaunched(&dir, Route::City(1));
    assert!(store.storage_fault().is_some(), "the damage was not noticed");
    assert!(h.tap("Save Lisbon", A11yRole::Button));
    assert_eq!(toast(&h).as_deref(), Some("Lisbon saved"));
}
