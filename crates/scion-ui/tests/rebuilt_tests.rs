//! The app is built again in the same process, for the dark, another text size, a new day or another region, and by then a component makes another number
//! of signals than before: a list has other rows in its window after the phone was turned, or there is one component more. What
//! a component keeps for itself is no reason to take away what somebody typed beside it.

use std::collections::BTreeSet;

use scion_core::region::{CalendarDate, Region, region, set_region, set_today};
use scion_core::{EventKind, EventPayload, MotionHost, NodeId, PanEvent, PanPhase, PanSample, WidgetKind};
use scion_ui::gestures::ReorderableList;
use scion_ui::prelude::*;
use scion_ui::virtualize::{virtual_grid, virtual_list, virtual_list_variable};

const ROW: f32 = 40.0;
const ITEMS: usize = 900;

fn dark(rt: &mut Runtime) -> Runtime {
    rt.set_viewport(Viewport { dark_mode: !rt.viewport().dark_mode, ..rt.viewport() });
    assert!(rt.needs_restyle());
    rt.successor()
}

/// What has the app built again with nobody asking for it in the app.
#[derive(Clone, Copy, Debug)]
enum Door { Dark, TextSize, Midnight, Region }

const EVENING: CalendarDate = CalendarDate { year: 2026, month: 12, day: 31 };

/// Before the app is built: it is the evening, in a neutral region, and the app shows a date or an amount somewhere.
fn in_the_evening() {
    set_today(Some(EVENING));
    set_region(Region::default());
    _ = region();
}

fn through(door: Door, rt: &mut Runtime) -> Runtime {
    match door {
        Door::Dark => return dark(rt),
        Door::TextSize => rt.set_viewport(Viewport { font_scale: 2.0, ..rt.viewport() }),
        Door::Midnight => set_today(Some(EVENING.add_days(1))),
        Door::Region => set_region(Region { decimal: ',', grouping: Some('.'), ..Region::default() }),
    }
    assert!(rt.needs_restyle(), "{door:?}");
    rt.successor()
}

/// Tells everything that scrolls that it is `y` down, as a host does.
fn scroll(rt: &mut Runtime, y: f32) {
    let handlers: Vec<u64> = rt.nodes().filter_map(|(_, node)| node.event_handlers.get(&EventKind::Scroll).copied()).collect();
    assert!(!handlers.is_empty());
    for handler in handlers {
        rt.dispatch_event(handler, EventPayload::Scroll { x: 0.0, y });
    }
    rt.flush_mutations();
}

/// The items on the screen, by what their cells say.
fn shown(rt: &Runtime) -> BTreeSet<usize> {
    rt.nodes().filter_map(|(_, node)| node.text.as_deref()?.strip_prefix("item ")?.parse().ok()).collect()
}

#[derive(Clone, Copy, Debug)]
enum List { Plain, Grid, Variable, Sorted }

/// A search field above a list, in a window of this height.
fn page(rt: &mut Runtime, list: List, window: f32, columns: usize) -> Signal<String> {
    let search = rt.build(|cx| {
        let search = cx.use_state(String::new());
        let cell = |cx: &mut UiContext<'_>, item: Signal<usize>| {
            cx.reactive_text(move || format!("item {}", item.get()));
        };
        cx.screen(|cx| {
            cx.text_input(search);
            match list {
                List::Plain => _ = virtual_list(cx, || ITEMS, ROW, 0.0, window, cell),
                List::Grid => _ = virtual_grid(cx, || ITEMS, columns, ROW, 0.0, window, cell),
                List::Variable => _ = virtual_list_variable(cx, || ITEMS, |_| ROW, ROW, 0.0, window, None, cell),
                List::Sorted => _ = ReorderableList::new(ROW, window).gap(0.0).mount(cx, || (0..ITEMS).collect(), |_, _| {}, cell),
            }
        });
        search
    });
    rt.flush_mutations();
    search
}

/// Somebody searches, scrolls and turns the phone. Later it goes dark.
#[test]
fn a_list_with_another_window_leaves_what_was_typed_and_shows_the_rows_it_is_scrolled_to() {
    for list in [List::Plain, List::Grid, List::Variable, List::Sorted] {
        for (window, columns) in [(700.0, 2), (240.0, 2), (400.0, 3)] {
            let mut rt = Runtime::new();
            page(&mut rt, list, 400.0, 2).set("milk".into());
            scroll(&mut rt, 50.0 * ROW);
            let in_a_row = if matches!(list, List::Grid) { 2 } else { 1 };
            assert!(shown(&rt).contains(&(50 * in_a_row)), "{list:?}: {:?}", shown(&rt));

            let mut rt = dark(&mut rt);
            let search = page(&mut rt, list, window, columns);
            // Once more, for what an effect has written.
            rt.flush_mutations();
            assert_eq!(search.get_untracked(), "milk", "{list:?}, {window} and {columns}: what was typed is gone");
            assert!(!rt.started_afresh(), "{list:?}, {window} and {columns}");
            let in_a_row = if matches!(list, List::Grid) { columns } else { 1 };
            let last = 50 + (window / ROW) as usize;
            let missing: Vec<usize> = (50 * in_a_row..last * in_a_row).filter(|item| !shown(&rt).contains(item)).collect();
            assert!(missing.is_empty(), "{list:?}, {window} and {columns}: not on the screen: {missing:?}\nbut {:?}", shown(&rt));

            // And it scrolls on.
            scroll(&mut rt, 70.0 * ROW);
            assert!(shown(&rt).contains(&(70 * in_a_row)), "{list:?}: {:?}", shown(&rt));
        }
    }
}

type Build = fn(&mut UiContext<'_>, Signal<usize>, Signal<String>, Theme);

/// Components that keep something for themselves. What they are bound to is made once, by the page.
const COMPONENTS: [(&str, Build); 11] = [
    ("a carousel", |cx, active, _, theme| {
        carousel(cx, 3, 200.0, active, theme, |cx| {
            for slide in 0..3 {
                cx.text(format!("slide {slide}"));
            }
        });
    }),
    ("a password field", |cx, _, text, theme| _ = password_field(cx, "Password", "", text, theme)),
    ("a picker", |cx, choice, _, theme| _ = select_picker(cx, "From", &["Everyday", "Savings"], choice, theme)),
    ("comments", |cx, _, _, theme| {
        let reply = Comment::new("Ben", "B", "Me too", "1m");
        comment_thread(cx, &[Comment::new("Ada", "A", "I like it", "2m").with_replies(vec![reply])], theme);
    }),
    ("a table", |cx, _, _, theme| {
        let rows = [vec!["Milk".to_owned()], vec!["Bread".to_owned()]];
        data_table(cx, &[TableColumn::text("Name")], &rows, theme);
    }),
    ("a sheet", |cx, _, _, theme| {
        let open = cx.component_state(true);
        BottomSheet::new(theme).mount(cx, open, |cx| {
            cx.text("Sheet");
        });
    }),
    ("a list", |cx, _, _, _| {
        virtual_list(cx, || 90, ROW, 0.0, 300.0, |cx, item| {
            cx.reactive_text(move || format!("item {}", item.get()));
        });
    }),
    ("an answer with code in it", |cx, _, _, theme| markdown_view(cx, "```rust\nlet a = 1;\n```", theme, |_| {})),
    ("a change of a file", |cx, _, _, theme| diff_view(cx, "a.rs", &parse_diff_hunks("@@ -1,1 +1,1 @@\n-a\n+b\n"), theme)),
    ("a figure that rolls", |cx, number, _, theme| {
        cx.button("One more").on_tap(move || number.update(|number| *number += 1));
        animated_counter(cx, move || number.get() as f64, |number| format!("{number}"), TextStyle::body(theme));
    }),
    ("a page with a large title", |cx, _, _, theme| {
        PageScaffold::new(theme).mount_with_large_title(cx, "Accounts", |cx| {
            cx.text("Everyday");
        });
    }),
];

/// A component is there once. It is used, and then the app is built again and there are two of it: the page has loaded more.
#[test]
fn one_component_more_leaves_what_was_typed() {
    let app = |rt: &mut Runtime, build: Build, times: usize| {
        let note = rt.build(|cx| {
            let note = cx.use_state(String::new());
            let (number, text) = (cx.use_state(0_usize), cx.use_state(String::new()));
            cx.screen(|cx| {
                cx.text_input(note);
                for _ in 0..times {
                    build(cx, number, text, Theme::light());
                }
            });
            note
        });
        rt.flush_mutations();
        note
    };
    let mut lost = Vec::new();
    for (name, build) in COMPONENTS {
        for (door, before, after) in [Door::Dark, Door::TextSize, Door::Midnight, Door::Region].into_iter().flat_map(|door| [(door, 1, 2), (door, 2, 1)]) {
            in_the_evening();
            let mut rt = Runtime::new();
            app(&mut rt, build, before).set("dear Ada".into());
            // Everything in it that can be used, is: tapped, and scrolled.
            let taps: Vec<u64> = rt.nodes().filter_map(|(_, node)| node.event_handlers.get(&EventKind::Tap).copied()).collect();
            for handler in taps {
                rt.dispatch_event(handler, EventPayload::Click);
                rt.flush_mutations();
            }
            let scrollers: Vec<u64> = rt.nodes().filter_map(|(_, node)| node.event_handlers.get(&EventKind::Scroll).copied()).collect();
            for handler in scrollers {
                rt.dispatch_event(handler, EventPayload::Scroll { x: 400.0, y: 800.0 });
                rt.flush_mutations();
            }
            let mut rt = through(door, &mut rt);
            let note = app(&mut rt, build, after);
            if note.get_untracked() != "dear Ada" {
                lost.push(format!("{name}, {door:?}, {before} before and {after} after"));
            }
            assert!(rt.nodes().any(|(_, node)| node.kind == WidgetKind::TextInput));
        }
    }
    assert!(lost.is_empty(), "what was typed beside it is gone:\n{}", lost.join("\n"));
}

/// A form in an app with a sheet, and the engine that brings the sheet to rest.
struct Phone {
    rt: Runtime,
    motion: MotionHost,
    note: Signal<String>,
    is_open: Signal<bool>,
}

impl Phone {
    fn build(rt: &mut Runtime, sheets: usize) -> (Signal<String>, Signal<bool>) {
        rt.build(|cx| {
            let (note, is_open) = (cx.use_state(String::new()), cx.use_state(true));
            cx.screen(|cx| {
                cx.text_input(note);
                for number in 0..sheets {
                    let is_open = if number == 0 { is_open } else { cx.component_state(false) };
                    BottomSheet::new(Theme::light()).detents(vec![0.6, 0.92]).mount(cx, is_open, move |cx| {
                        cx.text(format!("sheet {number}"));
                    });
                }
            });
            (note, is_open)
        })
    }

    fn new(sheets: usize) -> Self {
        let mut rt = Runtime::with_viewport(Viewport { width: 392.0, height: 850.0, ..Viewport::default() });
        let (note, is_open) = Self::build(&mut rt, sheets);
        let mut phone = Self { rt, motion: MotionHost::new(), note, is_open };
        phone.play(1_000);
        phone
    }

    fn goes_dark(&mut self, sheets: usize) {
        let mut next = dark(&mut self.rt);
        (self.note, self.is_open) = Self::build(&mut next, sheets);
        // Where the tree is another one a host makes its views anew, and the engine knows nothing of them.
        if !next.adopt_mounted_from(&self.rt) {
            self.motion = MotionHost::new();
        }
        self.rt = next;
        self.play(1_000);
    }

    fn play(&mut self, ms: u64) {
        for _ in 0..ms / 16 {
            let mut ops = self.rt.flush_mutations();
            self.motion.observe(&mut ops);
            self.motion.advance(&mut self.rt, 16);
        }
    }

    /// The sheet that is open.
    fn sheet(&self) -> NodeId {
        let (mut at, _) = self.rt.nodes().find(|(_, node)| node.text.as_deref() == Some("sheet 0")).unwrap();
        while self.rt.get_node(at).unwrap().tag.as_deref() != Some(SHEET_CONTENT_TAG) {
            at = self.rt.get_node(at).unwrap().parent.unwrap();
        }
        at
    }

    /// How far below its highest place it is drawn.
    fn down(&self) -> f32 {
        self.motion.engine().pose(self.sheet()).map_or(0.0, |pose| pose.translate_y)
    }

    /// Drags it slowly, and answers whether it is still open.
    fn drag(&mut self, dy: f32) -> bool {
        let node = self.sheet();
        let pan = self.rt.get_node(node).unwrap().event_handlers[&EventKind::Pan];
        for (phase, ty, event) in [
            (PanPhase::Began, 0.0, PanEvent::Began),
            (PanPhase::Changed, dy, PanEvent::Changed { dx: 0.0, dy, vx: 0.0, vy: 0.0 }),
            (PanPhase::Ended, dy, PanEvent::Ended { vx: 0.0, vy: 0.0 }),
        ] {
            self.motion.push_pan_sample(PanSample { node, phase, tx: 0.0, ty, vx: 0.0, vy: 0.0 });
            self.play(16);
            self.rt.dispatch_event(pan, EventPayload::Pan(event));
        }
        self.play(2_000);
        self.rt.enter(|| self.is_open.get_untracked())
    }
}

/// Somebody has dragged the sheet to its lower height when the phone goes dark. With as many sheets as before it stays there. With
/// another number it starts again at its first place. In both, what it counts from is where it is drawn: a short drag closes it from
/// its lower height only.
#[test]
fn a_sheet_that_was_dragged_low_counts_from_where_it_is_drawn() {
    for (before, after) in [(1, 1), (2, 2), (1, 2), (2, 1)] {
        let _ = scion_core::drain_requests();
        let what = format!("{before} before and {after} after");
        let mut phone = Phone::new(before);
        phone.note.set("dear Ada".into());
        assert!(phone.drag(200.0));
        let low = phone.down();
        assert!(low > 200.0, "{what}: it is not low, and this shows nothing: {low}");

        phone.goes_dark(after);
        assert_eq!(phone.note.get_untracked(), "dear Ada", "{what}: what was typed is gone");
        let is_low = before == after;
        let place = if is_low { low } else { 0.0 };
        assert!((phone.down() - place).abs() < 0.5, "{what}: {} points down, and not {place}", phone.down());
        assert_eq!(phone.drag(150.0), !is_low, "{what}: it counts from another place than it is drawn at");
    }
}
