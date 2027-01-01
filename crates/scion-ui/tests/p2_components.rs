//! Integration tests for SCION-FRAMEWORK-07 P2 UI Kit completion:
//! - A switch of the system appearance keeps the open screen and what is typed in it
//! - `Button` loading/disabled/size variants
//! - `SearchBar` leading icon, clear, and cancel
//! - `ToastQueue` + `toast_host` deterministic `VirtualClock` auto-dismiss & FIFO ordering
//! - `Carousel` snapping (`PAGED_TAG`) & dot tap `MotionKind::ScrollToX`
//! - `BottomSheet` detents & velocity-projected swipe dismiss
//! - `time_picker` & `calendar_picker` month navigation
//! - `virtual_list_with_end_reached`, `virtual_list_variable`, and `sectioned_virtual_list`

use std::cell::Cell;
use std::rc::Rc;

use scion_core::{EventKind, EventPayload, PanEvent, Runtime, Viewport};
use scion_layout::motion::{self, MotionKind};
use scion_ui::blocks::commerce::PAGED_TAG;
use scion_ui::prelude::*;

/// The stock field, as `scion devtools` sees it before and after a tap on the eye.
#[cfg(debug_assertions)]
#[test]
fn a_stock_password_field_is_hidden_from_devtools_also_while_it_is_shown() {
    let mut rt = Runtime::new();
    rt.build(|cx| {
        let password = cx.create_signal("hunter2".to_string());
        cx.screen(|cx| {
            password_field(cx, "Password", "", password, Theme::light());
        });
    });
    rt.flush_mutations();
    let eye = rt.nodes().find(|(_, node)| node.a11y_label.as_deref() == Some("Toggle password visibility")).unwrap().0;
    for _ in 0..3 {
        let dump = scion_core::devtools::inspect::tree_json(&rt, 100);
        assert!(!dump.contains("hunter2") && dump.contains("[REDACTED]"), "{dump}");
        assert!(rt.tap(eye));
        rt.flush_mutations();
    }
}

/// What a user of a tabbed app has in front of them when the sun sets: a screen two levels deep with a
/// half-written note, and another tab they were in before.
#[test]
fn the_open_screen_and_what_is_typed_in_it_survive_a_switch_to_dark() {
    #[derive(Clone, Debug, PartialEq, Eq)]
    enum Page {
        Home,
        Note,
        Settings,
    }
    impl Route for Page {
        fn route_id(&self) -> String {
            format!("{self:?}")
        }
    }
    type Notes = Rc<std::cell::RefCell<Vec<Signal<String>>>>;
    fn app(rt: &mut Runtime, notes: &Notes) -> Router<Page> {
        notes.borrow_mut().clear();
        let notes = Rc::clone(notes);
        rt.build(move |cx| {
            let theme = Preset::Fintech.resolve(cx);
            let router = Router::create_with_tabs(cx, vec![Page::Home, Page::Settings]);
            RouterHost::new(router)
                .connect_deep_links(false)
                .mount(cx, move |cx, page| {
                    if *page == Page::Note {
                        let note = cx.use_state(String::new());
                        notes.borrow_mut().push(note);
                        cx.text_input(note);
                    }
                    cx.text(page.route_id()).text_color(theme.ink);
                });
            router
        })
    }
    let mut rt = Runtime::with_viewport(Viewport { dark_mode: false, ..Viewport::default() });
    let notes = Notes::default();
    let router = app(&mut rt, &notes);
    rt.flush_mutations();
    router.push_animated(Page::Note, false);
    rt.flush_mutations();
    let note = notes.borrow()[0];
    note.set("Dear Ada".into());
    rt.flush_mutations();

    rt.set_viewport(Viewport { dark_mode: true, ..rt.viewport() });
    assert!(rt.needs_restyle());
    let mut dark = rt.successor();
    let router = app(&mut dark, &notes);
    dark.adopt_mounted_from(&rt);
    dark.flush_mutations();

    assert_eq!(router.current(), Page::Note, "still on the screen");
    assert_eq!(notes.borrow().as_slice(), [note], "built once");
    assert_eq!(note.get_untracked(), "Dear Ada");
    let title = dark.nodes().find(|(_, n)| n.text.as_deref() == Some("Note")).expect("the open screen").1;
    assert_eq!(title.text_style.color_rgba, Preset::Fintech.dark().ink, "in the dark colors");
    assert_ne!(Preset::Fintech.dark().ink, Preset::Fintech.light().ink);
}

#[test]
fn button_loading_and_disabled_block_taps_and_expose_a11y_state() {
    let mut rt = Runtime::new();
    let theme = Theme::light();
    let taps = Rc::new(Cell::new(0u32));
    let taps_cb = Rc::clone(&taps);

    let (loading, disabled, btn_id) = rt.build(|cx| {
        let loading = cx.use_state(false);
        let disabled = cx.use_state(false);
        let id = Button::new("Submit", theme)
            .variant(ButtonVariant::Primary)
            .size(ButtonSize::Large)
            .leading_icon("paperplane.fill")
            .loading(loading)
            .disabled(disabled)
            .mount(cx, move || taps_cb.set(taps_cb.get() + 1))
            .id();
        (loading, disabled, id)
    });
    rt.flush_mutations();

    assert!(rt.tap(btn_id));
    assert_eq!(taps.get(), 1);

    rt.enter(|| disabled.set(true));
    rt.flush_mutations();
    assert!(!rt.tap(btn_id), "disabled button drops taps");
    assert_eq!(taps.get(), 1);
    assert!(rt.get_node(btn_id).unwrap().a11y_disabled);

    rt.enter(|| {
        disabled.set(false);
        loading.set(true);
    });
    rt.flush_mutations();
    assert!(!rt.tap(btn_id), "loading button drops taps");
    assert_eq!(taps.get(), 1);
}

#[test]
fn toast_queue_advances_fifo_on_virtual_clock_and_invokes_action() {
    let mut rt = Runtime::new();
    let theme = Theme::light();
    let undone = Rc::new(Cell::new(false));
    let undone_cb = Rc::clone(&undone);

    let queue = rt.build(|cx| {
        let queue = ToastQueue::create(cx);
        toast_host(cx, queue, theme);
        queue
    });
    rt.flush_mutations();
    assert!(rt.enter(|| queue.is_empty()));

    rt.enter(|| {
        queue.show_for(StatusKind::Success, "Saved draft", 1_000);
        queue.show_with_action(StatusKind::Info, "Archived", 2_000, "Undo", move || {
            undone_cb.set(true);
        });
    });
    rt.flush_mutations();
    assert_eq!(rt.enter(|| queue.len()), 2);

    // Advance 1_000ms: first toast auto-dismisses, second becomes head and arms its 2_000ms timer.
    rt.advance_clock(1_000);
    rt.flush_mutations();
    assert_eq!(rt.enter(|| queue.len()), 1);

    // Tap the inline "Undo" button on the second toast.
    let undo_btn = rt
        .nodes()
        .find(|(_, n)| n.text.as_deref() == Some("Undo"))
        .map(|(id, _)| id)
        .expect("Undo action button mounted");
    assert!(rt.tap(undo_btn));
    rt.flush_mutations();
    assert!(undone.get());
    assert!(rt.enter(|| queue.is_empty()));
}

/// It filled the window: in a stack as large as the window everything that does not say otherwise is.
#[test]
fn a_message_covers_no_more_than_itself() {
    let theme = Theme::light();
    let safe_insets = Insets { top: 62.0, bottom: 34.0, ..Insets::ZERO };
    let mut rt = Runtime::with_viewport(Viewport { width: 402.0, height: 874.0, safe_insets, ..Viewport::default() });
    let queue = rt.build(|cx| {
        let queue = ToastQueue::create(cx);
        cx.zstack(move |cx| {
            cx.view(|_| {}).width(Dimension::Percent(100.0)).height(Dimension::Percent(100.0));
            toast_host_over(cx, queue, theme, 49.0);
        })
        .width(Dimension::Percent(100.0))
        .height(Dimension::Percent(100.0));
        queue
    });
    rt.enter(|| queue.show(StatusKind::Success, "Stop added"));
    rt.flush_mutations();
    let mut layout = scion_layout::LayoutEngine::new();
    let _ = layout.compute(&mut rt, &mut scion_layout::MockTextMeasurer::new());
    let pill = rt.nodes().find(|(_, n)| n.tag.as_deref() == Some("toast-host")).map(|(id, _)| id).expect("the message");
    for id in [pill, rt.get_node(pill).and_then(|n| n.parent).expect("its place")] {
        let frame = layout.frame(id).expect("laid out");
        assert!(frame.height >= 44.0 && frame.height < 80.0, "{frame:?}");
        assert!(frame.y + frame.height <= 874.0 - 34.0 - 49.0, "it lies over the tab bar: {frame:?}");
        assert!(frame.x >= 0.0 && frame.x + frame.width <= 402.0, "{frame:?}");
    }
    // "That is not a number" is said while somebody types.
    rt.set_viewport(Viewport { keyboard_height: 336.0, ..rt.viewport() });
    rt.flush_mutations();
    let _ = layout.compute(&mut rt, &mut scion_layout::MockTextMeasurer::new());
    let frame = layout.frame(pill).expect("laid out");
    assert!(frame.y > 300.0 && frame.y + frame.height <= 874.0 - 336.0, "it is behind the keyboard: {frame:?}");
}

/// A timer ends with what started it, so a message that a form sent as it closed never went away again.
#[test]
fn a_message_goes_when_the_page_that_sent_it_has_gone() {
    let theme = Theme::light();
    let mut rt = Runtime::new();
    let (queue, page) = rt.build(|cx| {
        let queue = ToastQueue::create(cx);
        let page = cx.create_signal(0u32);
        cx.vstack(move |cx| {
            cx.dynamic(ContainerKind::VStack, move || page.get(), move |cx, _| {
                cx.button("Save").on_tap(move || {
                    queue.show(StatusKind::Success, "Saved");
                    page.set(page.get_untracked() + 1);
                })
            });
            toast_host(cx, queue, theme);
        });
        (queue, page)
    });
    rt.flush_mutations();
    let save = |rt: &Runtime| rt.nodes().find(|(_, n)| n.text.as_deref() == Some("Save")).map(|(id, _)| id).expect("a button");
    let button = save(&rt);
    assert!(rt.tap(button));
    rt.flush_mutations();
    assert_eq!((rt.enter(|| page.get_untracked()), rt.enter(|| queue.len())), (1, 1));
    assert!(rt.get_node(button).is_none(), "the button that sent it is still there");
    rt.advance_clock(ToastQueue::DEFAULT_DURATION_MS);
    assert!(rt.enter(|| queue.is_empty()), "the message stays for good");
}

#[test]
fn carousel_sets_paged_tag_and_dot_taps_emit_scroll_to_x() {
    let _ = motion::drain();
    let mut rt = Runtime::new();
    let theme = Theme::light();
    let active = rt.build(|cx| {
        let active = cx.use_state(0usize);
        Carousel::new(3, 180.0, theme).mount(cx, active, |cx| {
            for i in 0..3 {
                cx.text(format!("Slide {i}"));
            }
        });
        active
    });
    rt.flush_mutations();

    let paged = rt
        .nodes()
        .any(|(_, n)| n.tag.as_deref() == Some(PAGED_TAG));
    assert!(paged, "Carousel scroll view must carry scion:paged tag");

    let dot_3 = rt
        .nodes()
        .find(|(_, n)| n.a11y_label.as_deref() == Some("Slide 3 of 3"))
        .map(|(id, _)| id)
        .expect("Slide 3 dot button");
    assert!(rt.tap(dot_3));
    rt.flush_mutations();
    assert_eq!(rt.enter(|| active.get_untracked()), 2);
    let cmds = motion::drain();
    assert!(
        cmds.iter()
            .any(|c| matches!(c.kind, MotionKind::ScrollToX { x, animated: true } if x > 0.0)),
        "expected horizontal ScrollToX command on dot tap: {cmds:?}"
    );
}

#[test]
fn bottom_sheet_detents_dismiss_on_downward_velocity_fling() {
    let mut rt = Runtime::new();
    let theme = Theme::light();
    let visible = rt.build(|cx| {
        let visible = cx.use_state(true);
        BottomSheet::new(theme)
            .title("Filters")
            .detents(vec![0.45, 0.9])
            .mount(cx, visible, |cx| {
                cx.text("Sheet body");
            });
        visible
    });
    rt.flush_mutations();

    let sheet = rt
        .nodes()
        .find(|(_, n)| n.tag.as_deref() == Some(SHEET_CONTENT_TAG))
        .map(|(id, _)| id)
        .expect("sheet surface mounted");
    let pan_handler = rt
        .get_node(sheet)
        .unwrap()
        .event_handlers
        .get(&EventKind::Pan)
        .copied()
        .expect("sheet pan handler bound");
    rt.dispatch_event(pan_handler, EventPayload::Pan(PanEvent::Began));
    rt.dispatch_event(
        pan_handler,
        EventPayload::Pan(PanEvent::Changed { dx: 0.0, dy: 450.0, vx: 0.0, vy: 500.0 }),
    );
    rt.dispatch_event(
        pan_handler,
        EventPayload::Pan(PanEvent::Ended { vx: 0.0, vy: 800.0 }),
    );
    rt.flush_mutations();
    assert!(!rt.enter(|| visible.get_untracked()), "downward fling dismisses detented sheet");
}

/// It rests at the lower of two heights. From there a short drag closes it: what counts is how far down it is.
#[test]
fn a_sheet_that_rests_low_is_closed_by_a_short_drag() {
    let mut rt = Runtime::new();
    let visible = rt.build(|cx| {
        let visible = cx.use_state(true);
        BottomSheet::new(Theme::light()).detents(vec![0.45, 0.9]).mount(cx, visible, |cx| {
            cx.text("Sheet body");
        });
        visible
    });
    rt.flush_mutations();
    let pan = rt.nodes().find(|(_, n)| n.tag.as_deref() == Some(SHEET_CONTENT_TAG)).and_then(|(_, n)| n.event_handlers.get(&EventKind::Pan).copied()).unwrap();
    let mut drag = |dy: f32| {
        for event in [PanEvent::Began, PanEvent::Changed { dx: 0.0, dy, vx: 0.0, vy: 0.0 }, PanEvent::Ended { vx: 0.0, vy: 0.0 }] {
            rt.dispatch_event(pan, EventPayload::Pan(event));
        }
        rt.flush_mutations();
        rt.enter(|| visible.get_untracked())
    };
    assert!(drag(300.0), "it goes down to its lower height");
    assert!(drag(40.0), "and a touch does not close it");
    assert!(!drag(150.0), "a short drag does");
}

/// A sheet on a phone, with what brings it to rest.
struct Sheet {
    rt: Runtime,
    motion: scion_core::MotionHost,
    visible: Signal<bool>,
}

impl Sheet {
    fn build(rt: &mut Runtime, is_open: bool) -> Signal<bool> {
        rt.build(|cx| {
            let visible = cx.use_state(is_open);
            BottomSheet::new(Theme::light()).detents(vec![0.6, 0.92]).mount(cx, visible, |cx| {
                cx.text("Sheet body");
            });
            visible
        })
    }

    /// With what the process before this one left, if there was one.
    fn new(is_open: bool, left: Option<&scion_core::StateSnapshot>) -> Self {
        let _ = scion_core::drain_requests();
        let mut rt = Runtime::with_viewport(Viewport { width: 392.0, height: 850.0, ..Viewport::default() });
        if let Some(left) = left {
            rt.restore_state(left);
        }
        let visible = Self::build(&mut rt, is_open);
        let mut sheet = Self { rt, motion: scion_core::MotionHost::new(), visible };
        sheet.play(1_000);
        sheet
    }

    /// A host keeps its views, and what the engine did to them, where the new tree is the same. Where it is not, both start again.
    fn goes_dark(&mut self, keeps_its_views: bool) {
        self.rt.set_viewport(Viewport { dark_mode: true, ..self.rt.viewport() });
        let mut dark = self.rt.successor();
        self.visible = Self::build(&mut dark, true);
        if keeps_its_views {
            assert!(dark.adopt_mounted_from(&self.rt), "in the views that are there");
        } else {
            self.motion = scion_core::MotionHost::new();
        }
        self.rt = dark;
        self.play(1_000);
    }

    fn play(&mut self, ms: u64) {
        for _ in 0..ms / 16 {
            let mut ops = self.rt.flush_mutations();
            self.motion.observe(&mut ops);
            self.motion.advance(&mut self.rt, 16);
        }
    }

    fn id(&self) -> scion_core::NodeId {
        self.rt.nodes().find(|(_, n)| n.tag.as_deref() == Some(SHEET_CONTENT_TAG)).unwrap().0
    }

    /// How far below its place it is drawn.
    fn down(&self) -> f32 {
        self.motion.engine().pose(self.id()).map_or(0.0, |pose| pose.translate_y)
    }

    fn is_open(&self) -> bool {
        self.rt.enter(|| self.visible.get_untracked())
    }

    fn set_open(&mut self, is_open: bool) {
        self.rt.enter(|| self.visible.set(is_open));
        self.play(1_000);
    }

    fn drag(&mut self, dy: f32, speed: f32) {
        use scion_core::{PanPhase, PanSample};
        let node = self.id();
        let pan = self.rt.get_node(node).unwrap().event_handlers[&EventKind::Pan];
        for (phase, ty, vy, event) in [
            (PanPhase::Began, 0.0, 0.0, PanEvent::Began),
            (PanPhase::Changed, dy, 0.0, PanEvent::Changed { dx: 0.0, dy, vx: 0.0, vy: 0.0 }),
            (PanPhase::Ended, dy, speed, PanEvent::Ended { vx: 0.0, vy: speed }),
        ] {
            self.motion.push_pan_sample(PanSample { node, phase, tx: 0.0, ty, vx: 0.0, vy });
            self.play(16);
            self.rt.dispatch_event(pan, EventPayload::Pan(event));
        }
        self.play(2_000);
    }

    /// Closes it, if it is open, opens it again, and looks where it is.
    fn opens_in_its_place(&mut self, after: &str) {
        assert!(self.down() > 200.0, "{after}: the engine has it at its lower height, or this shows nothing: {}", self.down());
        self.set_open(false);
        self.set_open(true);
        assert!(self.down().abs() < 0.5, "{after}: it is open, {} points below its place", self.down());
        self.drag(40.0, 0.0);
        assert!(self.is_open() && self.down().abs() < 0.5, "{after}: a touch leaves it there");
    }
}

/// A sheet that a flick had closed was open again and out of sight: the engine had brought it to its lower height meanwhile. So was
/// one that was closed there by its button.
#[test]
fn a_sheet_opens_where_it_opened_first() {
    for (after, dy, speed, closes_it) in [("a flick", 150.0, 1_875.0, true), ("a long drag", 400.0, 0.0, true), ("a short drag", 200.0, 0.0, false)] {
        let mut sheet = Sheet::new(true, None);
        sheet.drag(dy, speed);
        assert_eq!(!sheet.is_open(), closes_it, "{after}");
        sheet.opens_in_its_place(after);
    }
}

const VIEWS: [(&str, bool); 2] = [("the views are kept", true), ("the views are new", false)];

/// Everything in the app is built again, and the sheet is where a person left it.
#[test]
fn a_sheet_that_rests_low_stays_there_when_the_phone_goes_dark() {
    for (views, keeps_its_views) in VIEWS {
        let mut sheet = Sheet::new(true, None);
        sheet.drag(200.0, 0.0);
        let low = sheet.down();
        sheet.goes_dark(keeps_its_views);
        assert!(sheet.is_open() && (sheet.down() - low).abs() < 0.5, "{views}: it stays open, and where it was: {} and not {low}", sheet.down());
    }
}

/// What is remembered of it and what the engine has are the same: it closes 382 points below its place, wherever it is taken hold of.
#[test]
fn a_drag_in_the_dark_is_counted_from_where_the_sheet_is() {
    for (views, keeps_its_views) in VIEWS {
        for dy in [90.0, 130.0, 150.0] {
            let mut sheet = Sheet::new(true, None);
            sheet.drag(200.0, 0.0);
            sheet.goes_dark(keeps_its_views);
            let from = sheet.down();
            sheet.drag(dy, 0.0);
            let closes = from + dy > 382.0;
            assert_eq!(!sheet.is_open(), closes, "{views}: {dy} points from {from} on, and it is closed: {}", !sheet.is_open());
        }
    }
}

/// Nobody touches it in between: that would have it remembered again.
#[test]
fn a_sheet_that_rested_low_when_the_phone_went_dark_opens_where_it_opened_first() {
    for (views, keeps_its_views) in VIEWS {
        let mut sheet = Sheet::new(true, None);
        sheet.drag(200.0, 0.0);
        sheet.goes_dark(keeps_its_views);
        sheet.set_open(false);
        sheet.set_open(true);
        assert!(sheet.down().abs() < 0.5, "{views}: it is open, {} points below its place", sheet.down());
    }
}

/// One that is in its place stays there too.
#[test]
fn a_sheet_in_its_place_is_dragged_in_the_dark_as_in_the_light() {
    for keeps_its_views in [true, false] {
        let mut sheet = Sheet::new(true, None);
        sheet.goes_dark(keeps_its_views);
        sheet.drag(130.0, 0.0);
        assert!(sheet.is_open() && sheet.down().abs() < 0.5, "it springs back: {}", sheet.down());
        sheet.drag(150.0, 1_875.0);
        assert!(!sheet.is_open(), "a flick closes it");
    }
}

#[test]
fn a_sheet_that_came_back_with_the_app_is_dragged_and_opened_as_any_other() {
    let mut sheet = Sheet::new(false, None);
    sheet.set_open(true);
    sheet.drag(200.0, 0.0);
    let left = sheet.rt.snapshot_state(|_| None);
    drop(sheet);
    let mut sheet = Sheet::new(false, Some(&left));
    assert!(sheet.is_open(), "it was open when the app ended");
    assert!(sheet.down().abs() < 0.5, "it comes back where it opens first: {}", sheet.down());
    sheet.drag(150.0, 1_875.0);
    assert!(!sheet.is_open(), "a flick closes it");
    sheet.opens_in_its_place("after the flick");
}

#[test]
fn time_picker_and_calendar_picker_update_bound_signals() {
    let mut rt = Runtime::new();
    let theme = Theme::light();
    let today = CalendarDate::new(2026, 12, 28);
    let (time, date) = rt.build(|cx| {
        let time = cx.use_state(TimeOfDay::new(9, 15));
        let date = cx.use_state(today);
        cx.vstack(|cx| {
            time_picker(cx, "Departure", time, theme);
            calendar_picker(cx, date, today, theme);
        });
        (time, date)
    });
    rt.flush_mutations();

    let inc_hour = rt
        .nodes()
        .find(|(_, n)| n.a11y_label.as_deref() == Some("Increase hour"))
        .map(|(id, _)| id)
        .unwrap();
    assert!(rt.tap(inc_hour));
    assert_eq!(rt.enter(|| time.get_untracked()), TimeOfDay::new(10, 15));

    let next_month = rt
        .nodes()
        .find(|(_, n)| n.a11y_label.as_deref() == Some("Next month"))
        .map(|(id, _)| id)
        .unwrap();
    assert!(rt.tap(next_month));
    rt.flush_mutations();

    let jan_15 = rt
        .nodes()
        .find(|(_, n)| n.a11y_label.as_deref() == Some("Fri, Jan 15, 2027"))
        .map(|(id, _)| id)
        .expect("Jan 15, 2027 visible after advancing month from Dec 2026");
    assert!(rt.tap(jan_15));
    assert_eq!(rt.enter(|| date.get_untracked()), CalendarDate::new(2027, 1, 15));
}

#[test]
fn virtual_list_end_reached_and_sectioned_sticky_header_respond_to_scroll() {
    let mut rt = Runtime::new();
    let theme = Theme::light();
    let loads = Rc::new(Cell::new(0u32));
    let loads_cb = Rc::clone(&loads);

    let (inf_id, sec_id) = rt.build(|cx| {
        let count = cx.use_state(30usize);
        let inf = virtual_list_with_end_reached(
            cx,
            move || count.get(),
            50.0,
            0.0,
            200.0,
            3,
            move || loads_cb.set(loads_cb.get() + 1),
            |cx, row| {
                cx.reactive_text(move || format!("Row {}", row.get()));
            },
        )
        .id();

        let sec = sectioned_virtual_list(
            cx,
            vec![ListSection::new("Alpha", 5), ListSection::new("Beta", 5)],
            36.0,
            48.0,
            0.0,
            200.0,
            theme,
            |cx, row| {
                cx.reactive_text(move || format!("{:?}", row.get()));
            },
        )
        .id();
        (inf, sec)
    });
    rt.flush_mutations();

    // Scroll infinite list near end: fires on_end_reached once.
    let scroll_h = rt
        .get_node(inf_id)
        .unwrap()
        .event_handlers
        .get(&EventKind::Scroll)
        .copied()
        .unwrap();
    rt.dispatch_event(scroll_h, EventPayload::Scroll { x: 0.0, y: 1200.0 });
    rt.dispatch_event(scroll_h, EventPayload::Scroll { x: 0.0, y: 1250.0 });
    assert_eq!(loads.get(), 1, "on_end_reached fires once per tail reach");

    // Scroll sectioned list past Alpha (36 + 5*48 = 276pt) into Beta: sticky header updates to "Beta".
    let sec_scroll = rt
        .nodes()
        .find(|(id, n)| *id != inf_id && n.tag.as_deref() == Some(scion_ui::virtualize::LIVE_SCROLL_TAG))
        .map(|(id, _)| id)
        .unwrap();
    let sec_h = rt
        .get_node(sec_scroll)
        .unwrap()
        .event_handlers
        .get(&EventKind::Scroll)
        .copied()
        .unwrap();
    rt.dispatch_event(sec_h, EventPayload::Scroll { x: 0.0, y: 310.0 });
    rt.flush_mutations();
    let sticky_text = rt
        .nodes()
        .find(|(_, n)| n.text.as_deref() == Some("Beta"));
    assert!(sticky_text.is_some(), "sticky header updated to Beta; root={sec_id:?}");
}

/// A tap beside their content closes both, but they told the host that it does not. So Back on Android left the page beneath them,
/// and Escape in a browser did nothing.
#[test]
fn back_closes_a_photo_and_a_product_that_are_open() {
    use scion_ui::blocks::commerce::{Listing, ProductDetail, product_detail};
    use scion_ui::blocks::social::{Lightbox, MediaTile, media_lightbox};
    let mut rt = Runtime::new();
    let (photo, product) = rt.build(|cx| {
        let (photo, product) = (Lightbox::new(cx, 1), ProductDetail::new(cx, 1));
        media_lightbox(cx, photo, &[MediaTile::new(0x3355_77FF, "photo", "A harbour")], Theme::light());
        product_detail(cx, product, &[Listing::new("Boots", "Nord", "$90", "bag")], Theme::light(), |_| {});
        (photo, product)
    });
    let told: Vec<_> = rt
        .flush_mutations()
        .into_iter()
        .filter_map(|op| match op {
            scion_core::MutationOp::PresentOverlay { id, dismiss_on_backdrop } => Some((id, dismiss_on_backdrop)),
            _ => None,
        })
        .collect();
    assert_eq!(told.iter().map(|(_, closes)| *closes).collect::<Vec<_>>(), [true, true], "the host is not told that they close");
    rt.enter(|| {
        photo.show(0);
        product.show(0);
    });
    for (overlay, _) in told {
        assert!(rt.tap(overlay));
    }
    assert!(!rt.enter(|| photo.is_open() || product.is_open()), "and what the host then runs closes them");
}

/// A dialog that a tap outside does not close has to be answered: a host finds nothing in it to close it with.
#[test]
fn back_closes_a_dialog_unless_it_has_to_be_answered() {
    for has_to_be_answered in [false, true] {
        let mut rt = Runtime::new();
        let (open, dialog) = rt.build(|cx| {
            let open = cx.use_state(true);
            let dialog = AlertDialog::new("Delete it?", "It is gone then.", Theme::light()).dismiss_on_backdrop(!has_to_be_answered);
            (open, dialog.mount(cx, open, || {}).id())
        });
        rt.flush_mutations();
        let bound = |event| rt.get_node(dialog).unwrap().event_handlers.contains_key(&event);
        assert_eq!((bound(EventKind::Swipe), bound(EventKind::Tap)), (!has_to_be_answered, !has_to_be_answered));
        let confirm = rt.nodes().find(|(_, n)| n.text.as_deref() == Some("OK")).unwrap().0;
        let button = std::iter::successors(Some(confirm), |id| rt.get_node(*id)?.parent).find(|id| rt.get_node(*id).unwrap().event_handlers.contains_key(&EventKind::Tap)).unwrap();
        assert!(rt.tap(button) && !rt.enter(|| open.get_untracked()), "its button closes it");
    }
}
