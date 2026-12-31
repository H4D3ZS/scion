//! The system ends an app in the background without a word. Here it does so after each step of planning a journey, and
//! the next process has to show what this one showed. `scion-finance` has the longer walk; this one is for what is
//! different here: chips over a mask, a sheet about one stop, a choice that is no number.

mod common;

use std::path::Path;

use common::{Harness, Scratch, viewport};
use scion_travel::data::Day;
use scion_travel::routes::Route;
use scion_travel::store::Store;
use scion_travel::ui::App;
use scion_travel::{mount, set_today, theme_for};
use scion_ui::prelude::*;

const TODAY: Day = Day::new(2026, 12, 12);

fn launch(root: &Path, left: Option<&[u8]>) -> (Harness, App) {
    set_today(TODAY);
    let mut app = None;
    let h = Harness::mount(viewport(375.0, false), theme_for(false).surface, |rt| {
        if let Some(left) = left {
            rt.restore_state(&StateSnapshot::from_bytes(left).expect("what was saved"));
        }
        app = Some(rt.build(|cx| {
            let store = Store::at(cx, TODAY, root);
            mount(cx, store)
        }));
    });
    (h, app.expect("the app"))
}

/// Whether `id` is a passing message. One that is gone when the app comes back is not missed.
fn passes(h: &Harness, id: NodeId) -> bool {
    std::iter::successors(h.rt.get_node(id), |n| h.rt.get_node(n.parent?)).any(|n| n.tag.as_deref() == Some("toast-host"))
}

/// Everything there is to see and hear, in no order.
fn shown(h: &Harness) -> Vec<String> {
    let mut all: Vec<String> = h
        .rt
        .nodes()
        .filter(|(id, _)| !h.hidden(*id) && !passes(h, *id))
        .filter(|(_, n)| n.text.is_some() || n.control.is_some() || n.a11y_state != A11yState::default())
        .map(|(_, n)| format!("{:?} {:?} {:?} {:?}", n.text, n.a11y_label, n.a11y_state, n.control.map(|c| c.value)))
        .collect();
    all.sort();
    all
}

/// Presses the first visible control that `is` true of.
fn press(h: &mut Harness, what: &str, is: impl Fn(&Harness, NodeId) -> bool) {
    let found = h.rt.nodes().map(|(id, _)| id).find(|id| {
        h.rt.get_node(*id).is_some_and(|n| n.event_handlers.contains_key(&EventKind::Tap)) && !h.hidden(*id) && is(h, *id)
    });
    let id = found.unwrap_or_else(|| panic!("no {what}: {:?}", h.texts()));
    assert!(h.rt.tap(id), "{what} takes no tap");
    h.relayout();
}

fn press_named(h: &mut Harness, name: &str) {
    press(h, name, |h, id| {
        let says = |id: NodeId| h.rt.get_node(id).is_some_and(|n| n.text.as_deref() == Some(name));
        let n = h.rt.get_node(id).expect("node");
        says(id) || n.a11y_label.as_deref() == Some(name) || n.children.iter().any(|child| says(*child))
    });
}

fn go(h: &mut Harness, app: App, route: Route) {
    h.rt.enter(|| app.router.push(route));
    h.relayout();
}

fn settle(h: &mut Harness) {
    let mut motion = scion::scion_core::MotionHost::new();
    for _ in 0..40 {
        motion.advance(&mut h.rt, 250);
        h.relayout();
    }
}

type Step = (&'static str, fn(&mut Harness, App));

const PLANNING: &[Step] = &[
    ("discovery", |_, _| {}),
    ("the filters", |h, app| go(h, app, Route::Filters)),
    ("a season", |h, _| press_named(h, "Spring")),
    ("three days at least", |h, _| (0..3).for_each(|_| press_named(h, "Increase, At least this many days"))),
    ("what the filter leaves", |h, _| press_named(h, "Show places")),
    ("a place to file, and the sheet that asks where", |h, app| {
        h.rt.enter(|| app.filing.set(Some(scion_travel::data::PlaceRef { kind: scion_travel::data::PlaceKind::City, id: 2 })));
        h.relayout();
    }),
    ("the sheet closed again", |h, app| {
        h.rt.enter(|| app.filing.set(None));
        h.relayout();
    }),
    ("a new journey", |h, app| go(h, app, Route::JourneyForm(None))),
    ("one more traveller", |h, _| press_named(h, "Increase, Travelling")),
    ("a stop to add, at the first free time", |h, app| go(h, app, Route::AddStop(1, 0))),
    ("a place for it", |h, _| press_named(h, "Lagos, Portugal")),
    ("another time", |h, _| press_named(h, "30 minutes")),
    ("a pin on the plan", |h, app| {
        go(h, app, Route::Map(1));
        press_named(h, "Ribeira Market, pin 2 of 3");
    }),
];

#[test]
fn ended_after_every_step_the_app_comes_back_as_it_was() {
    let root = Scratch::new("restoration");
    {
        let mut rt = Runtime::new();
        let store = rt.build(|cx| Store::at(cx, TODAY, &*root));
        store.update_traveller(|me| me.onboarded = true);
    }
    let (mut h, mut app) = launch(&root, None);
    for (name, step) in PLANNING {
        step(&mut h, app);
        settle(&mut h);
        let (before, route) = (shown(&h), h.rt.enter(|| app.router.current()));
        let left = h.rt.snapshot_state(|_| None).to_bytes();
        drop(h);

        (h, app) = launch(&root, Some(&left));
        settle(&mut h);
        assert_eq!(h.rt.enter(|| app.router.current()), route, "{name}: another screen");
        let after = shown(&h);
        let missing: Vec<_> = before.iter().filter(|line| !after.contains(line)).collect();
        let new: Vec<_> = after.iter().filter(|line| !before.contains(line)).collect();
        assert!(missing.is_empty() && new.is_empty(), "{name}:\n  gone: {missing:#?}\n  new: {new:#?}");
    }
}
