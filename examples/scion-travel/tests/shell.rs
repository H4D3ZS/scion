//! The shell, not the screens: the tab dock, the safe areas around it, and the gate.
//!
//! `screens.rs` mounts each screen on its own, which is where its contents are audited. This file
//! mounts the real thing — `Router` + `RouterHost::mount_with_tabs` + the dock — at the geometry a
//! phone actually reports, because the bugs that live here are bugs of the shell: a dock pushed
//! off the bottom of the window, an introduction that the tabs appear behind, and — the one this
//! application has that Finance does not — an **edge-to-edge** screen, where the media is meant to
//! run under the status bar and the words on top of it are not.

mod common;

use std::sync::{Mutex, MutexGuard, OnceLock};

use common::{Harness, viewport};
use scion_travel::data::Day;
use scion_travel::store::Store;
use scion_travel::{begin, mount, restart, set_today, theme_for};
use scion_ui::prelude::*;

const TODAY: Day = Day::new(2026, 12, 12);

/// Whether the introduction is done is a process-wide flag, because a gate predicate is a plain
/// `fn` pointer. These tests want it in both states, and `cargo test` runs them in threads of one
/// process, so they take turns.
fn one_at_a_time() -> MutexGuard<'static, ()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(())).lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A Pixel-class Android window: edge to edge, 49pt of status bar, 48pt of navigation bar.
fn phone(dark: bool) -> Viewport {
    Viewport {
        width: 392.73,
        height: 850.91,
        scale_factor: 2.75,
        safe_insets: Insets { top: 49.45, bottom: 48.0, left: 0.0, right: 0.0 },
        ..viewport(375.0, dark)
    }
}

/// Mounts the whole application, with the introduction either behind it or still to come.
fn app(open: bool, vp: Viewport) -> Harness {
    set_today(TODAY);
    if open {
        begin();
    } else {
        restart();
    }
    let theme = theme_for(vp.dark_mode);
    Harness::mount(vp, theme.surface, move |rt| {
        rt.build(|cx| {
            let store = Store::in_memory(cx, TODAY);
            store.update_traveller(|me| me.onboarded = open);
            mount(cx, store);
        });
    })
}

/// The `(y, height)` of the first visible node carrying `tag`.
fn tagged(h: &Harness, tag: &str) -> Option<(f32, f32)> {
    h.rt.nodes()
        .filter(|(id, n)| n.tag.as_deref() == Some(tag) && !h.hidden(*id))
        .find_map(|(id, _)| h.layout.frame(id))
        .map(|f| (f.y, f.height))
}

#[test]
fn the_dock_sits_in_the_window_and_the_screen_starts_below_the_status_bar() {
    let _turn = one_at_a_time();
    let vp = phone(true);
    let h = app(true, vp);

    let (top_y, top_h) = tagged(&h, scion_ui::prelude::SAFE_TOP_TAG).expect("a top spacer");
    assert!(
        (top_y - 0.0).abs() < 0.5 && (top_h - vp.safe_insets.top).abs() < 0.5,
        "the first tab starts below the status bar, got y={top_y} h={top_h}"
    );

    let (dock_y, dock_h) = tagged(&h, scion_ui::components::TAB_DOCK_ROW_TAG).expect("the dock");
    assert!(dock_h > 40.0, "the dock row is {dock_h}pt tall");
    assert!(
        dock_y + dock_h + vp.safe_insets.bottom <= vp.height + 0.5,
        "the dock ends at {} with {}pt of navigation bar under it, past the {}pt window",
        dock_y + dock_h,
        vp.safe_insets.bottom,
        vp.height
    );
}

#[test]
fn the_dock_names_every_tab_of_the_specification() {
    let _turn = one_at_a_time();
    let h = app(true, phone(false));
    // Asked of the dock and not of the whole window: "Discover" is also the title over the screen.
    let tabs: Vec<String> =
        h.rt.nodes()
            .filter(|(id, n)| n.a11y_role == A11yRole::Tab && !h.hidden(*id))
            .filter_map(|(_, n)| n.a11y_label.clone())
            .collect();
    assert_eq!(tabs, ["Discover", "Saved", "Journeys", "You", "Search"], "the search is a tab of its own, at the end");
}

#[test]
fn the_shell_is_as_sound_on_a_small_phone_as_on_a_tablet() {
    let _turn = one_at_a_time();
    for width in [320.0f32, 430.0, 768.0] {
        for dark in [false, true] {
            let mut vp = phone(dark);
            vp.width = width;
            let h = app(true, vp);
            let problems = h.audit(&format!("shell @ {width}pt {}", if dark { "dark" } else { "light" }));
            assert!(problems.is_empty(), "{}", problems.join("\n"));
        }
    }
}

#[test]
fn a_first_launch_opens_on_the_introduction_with_no_tabs_behind_it() {
    let _turn = one_at_a_time();
    let vp = phone(false);
    let h = app(false, vp);

    assert!(h.shows("Pick a feeling, not a pin"), "the introduction is not on screen: {:?}", h.texts());
    assert!(
        tagged(&h, scion_ui::components::TAB_DOCK_ROW_TAG).is_none(),
        "the dock must be hidden until the introduction is done"
    );

    // With no dock to own it, the navigation bar belongs to the screen again.
    let (_, bottom_h) = tagged(&h, scion_ui::prelude::SAFE_BOTTOM_TAG).expect("a bottom spacer");
    assert!(
        (bottom_h - vp.safe_insets.bottom).abs() < 0.5,
        "the introduction keeps the {}pt navigation bar clear, got {bottom_h}",
        vp.safe_insets.bottom
    );
    begin();
}

#[test]
fn the_introduction_runs_its_media_under_the_status_bar_and_its_words_below_it() {
    let _turn = one_at_a_time();
    let vp = phone(false);
    let h = app(false, vp);

    // Edge to edge means the plate starts at the very top of the window, not below the inset.
    let top_picture =
        h.rt.nodes()
            .filter(|(id, n)| n.kind == WidgetKind::Image && !h.hidden(*id))
            .filter_map(|(id, _)| h.layout.frame(id))
            .min_by(|a, b| a.y.total_cmp(&b.y))
            .expect("a plate on the introduction");
    assert!(top_picture.y <= 0.5, "the introduction's media starts at {:.1}pt, under nothing", top_picture.y);
    assert!(
        top_picture.width >= vp.width - 0.5,
        "the introduction's media is {:.1}pt wide on a {:.1}pt phone",
        top_picture.width,
        vp.width
    );

    // The words over it are another matter: nothing readable may sit under the status bar.
    for (id, node) in h.rt.nodes() {
        if node.kind != WidgetKind::Text || h.hidden(id) {
            continue;
        }
        let Some(frame) = h.layout.frame(id) else {
            continue;
        };
        if frame.height <= 0.0 {
            continue;
        }
        assert!(
            frame.y >= vp.safe_insets.top - 0.5,
            "{:?} sits at {:.1}pt, under the {:.1}pt status bar",
            node.text.as_deref().unwrap_or(""),
            frame.y,
            vp.safe_insets.top
        );
    }
    begin();
}

#[test]
fn the_shell_restores_the_tab_the_traveller_left_on() {
    let _turn = one_at_a_time();
    // The dock is a router with four stacks. Leaving a tab three screens deep and coming back has to
    // find it three screens deep, with the other tab untouched by any of it.
    let mut h = app(true, phone(false));
    assert!(h.shows("Somewhere new"), "the first tab is Discover: {:?}", h.texts());
    assert!(h.tap("Journeys", A11yRole::Tab), "no Journeys tab in the dock");
    assert!(h.shows("Kyoto in blossom") && !h.shows("Somewhere new"), "{:?}", h.texts());
    let row = h.rt.nodes().find_map(|(id, n)| {
        let label = n.a11y_label.as_deref().filter(|l| l.starts_with("Coastal Portugal,") && !h.hidden(id));
        label.map(str::to_string)
    });
    assert!(h.tap(&row.expect("the journey"), A11yRole::Button));
    assert!(h.shows("Day by day"), "the journey did not open: {:?}", h.texts());

    assert!(h.tap("You", A11yRole::Tab), "no Traveller tab in the dock");
    assert!(h.shows("Alex Rivera") && !h.shows("Day by day"), "{:?}", h.texts());

    assert!(h.tap("Journeys", A11yRole::Tab));
    assert!(h.shows("Day by day"), "the tab forgot the journey it was on: {:?}", h.texts());
    assert!(h.tap("Back", A11yRole::Button));
    assert!(h.shows("Kyoto in blossom"), "and there is no way back up it: {:?}", h.texts());
}
