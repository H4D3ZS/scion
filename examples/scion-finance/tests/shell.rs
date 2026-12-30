//! The shell, not the screens: the tab dock, the safe areas around it, and the gate.
//!
//! `screens.rs` mounts each screen on its own, which is where its contents are audited. This file
//! mounts the real thing — `Router` + `RouterHost::mount_with_tabs` + the dock — at the geometry a
//! phone actually reports, because the bugs that live here are bugs of the shell: a screen that
//! starts under the status bar, a dock pushed off the bottom of the window.

mod common;

use std::sync::{Mutex, MutexGuard, OnceLock};

use common::{Harness, viewport};
use scion_finance::data::Day;
use scion_finance::store::Store;
use scion_finance::{lock, mount, set_today, unlock};
use scion_ui::prelude::*;

const TODAY: Day = Day::new(2026, 12, 12);

/// Whether the gate is open is a process-wide flag, because a gate predicate is a plain `fn`
/// pointer. Two of these tests want it in opposite states, and `cargo test` runs them in threads
/// of one process, so they take turns.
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

/// Mounts the whole app, either open or locked.
fn app(open: bool, vp: Viewport) -> Harness {
    set_today(TODAY);
    if open {
        unlock();
    } else {
        lock();
    }
    let theme = scion_finance::ui::theme_for(vp.dark_mode);
    Harness::mount(vp, theme.surface, move |rt| {
        rt.build(|cx| {
            let store = Store::in_memory(cx, TODAY);
            store.update_profile(|p| {
                p.onboarded = open;
                p.lock = !open;
            });
            if open {
                unlock();
            } else {
                lock();
            }
            mount(cx, store);
        });
    })
}

/// The frame of the first visible node carrying `tag`.
fn tagged(h: &Harness, tag: &str) -> Option<(f32, f32)> {
    h.rt
        .nodes()
        .filter(|(id, n)| n.tag.as_deref() == Some(tag) && !h.hidden(*id))
        .find_map(|(id, _)| h.layout.frame(id))
        .map(|f| (f.y, f.height))
}

#[test]
fn the_dock_sits_in_the_window_and_the_screen_starts_below_the_status_bar() {
    let _turn = one_at_a_time();
    let vp = phone(true);
    let h = app(true, vp);

    let (top_y, top_h) = tagged(&h, scion_layout::SAFE_TOP_TAG).expect("a top spacer");
    assert!((top_y - 0.0).abs() < 0.5 && (top_h - vp.safe_insets.top).abs() < 0.5,
        "the screen must start below the status bar, got y={top_y} h={top_h}");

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
fn the_shell_is_as_sound_on_a_small_phone_as_on_a_tablet() {
    let _turn = one_at_a_time();
    for width in [320.0f32, 430.0, 768.0] {
        for dark in [false, true] {
            let mut vp = phone(dark);
            vp.width = width;
            let h = app(true, vp);
            let problems = h.audit(&format!("shell @ {width}pt {}", if dark { "dark" } else { "light" }));
            let problems: Vec<String> =
                problems.into_iter().filter(|p| !p.contains("calendar-picker")).collect();
            assert!(problems.is_empty(), "{}", problems.join("\n"));
        }
    }
}

#[test]
fn a_locked_app_shows_the_lock_and_no_dock() {
    let _turn = one_at_a_time();
    let vp = phone(false);
    let h = app(false, vp);
    let visible_dock = tagged(&h, scion_ui::components::TAB_DOCK_ROW_TAG);
    assert!(visible_dock.is_none(), "the dock must be hidden while the gate is closed");

    // With no dock to own it, the bottom inset belongs to the screen again.
    let (_, bottom_h) = tagged(&h, scion_layout::SAFE_BOTTOM_TAG).expect("a bottom spacer");
    assert!(
        (bottom_h - vp.safe_insets.bottom).abs() < 0.5,
        "the lock screen keeps the {}pt navigation bar clear, got {bottom_h}",
        vp.safe_insets.bottom
    );
    unlock();
}
