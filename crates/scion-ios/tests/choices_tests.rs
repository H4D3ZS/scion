//! Dialogs, menus and pickers: what the host decides before it calls UIKit, against the requests that
//! `scion_core::native::read` gives it. What UIKit does with it is in `docs/evidence/framework-10/native-ios.md`.

use scion_core::native::{self, part};
use scion_core::{A11yState, EventPayload, NodeId, Runtime, Signal, UiContext, Viewport, node_id_to_u64};
use scion_core::{Dimension, Frame, ScrollAxis};
use scion_ios::EventQueue;
use scion_ios::choices::{
    Choice, Content, anchor, at_the_end, day_of_moment, day_range, main_choice, moment_of_day, moment_of_time,
    page_shows, time_of_moment, wants_dialog,
};
use scion_ios::common::flush_frame_cycle;
use scion_ios::edges::{begins_with_a_picture, contrast, is_dark, painted_behind};
use scion_ios::navigation::{Bar, BarContent, Sheet, SheetDesk, SheetStep};
use scion_layout::{LayoutEngine, MockTextMeasurer};

/// The request `scion_ui` builds for something that is presented: hidden, in a hidden wrapper of its own.
fn presented(cx: &mut UiContext<'_>, tag: String, open: Signal<bool>, items: &[(&str, &str)]) -> NodeId {
    let mut id = NodeId::default();
    cx.view(|cx| {
        id = cx
            .view(|cx| {
                cx.text("Delete the trip?").tag(part::TITLE).hidden(true);
                for (label, options) in items {
                    cx.button(*label)
                        .tag(format!("{}{options}", part::ITEM))
                        .hidden(true)
                        .on_tap(move || open.set(false));
                }
                cx.switch(open).tag(part::OPEN).hidden(true);
            })
            .tag(tag)
            .hidden(true)
            .id();
    })
    .hidden(true);
    id
}

#[test]
fn a_dialog_shows_with_its_page_and_not_over_a_gate() {
    let mut rt = Runtime::new();
    let (open, covered, id) = rt.build(|cx| {
        let (open, covered) = (cx.create_signal(false), cx.create_signal(false));
        let mut id = NodeId::default();
        cx.screen(|cx| {
            cx.view(|cx| {
                cx.text("The page");
                id = presented(cx, native::ALERT.into(), open, &[("Keep", ":cancel"), ("Delete", ":destructive")]);
            })
            .tag("scion:route:trip")
            .reactive(move |patch| patch.set_hidden(covered.get()));
        });
        (open, covered, id)
    });
    rt.flush_mutations();
    let sheet = Sheet::Request(id);
    let mut desk = SheetDesk::default();
    let mut step = |rt: &mut Runtime| {
        rt.flush_mutations();
        let wanted: Vec<_> = wants_dialog(rt, id).then_some(sheet).into_iter().collect();
        desk.next(&wanted)
    };
    assert_eq!(step(&mut rt), None);
    open.set(true);
    assert!(page_shows(&rt, id), "that the request is hidden is not about the page");
    assert_eq!(step(&mut rt), Some(SheetStep::Present(sheet)));
    assert_eq!(step(&mut rt), None, "once");
    // The session ended: nothing of the page may be over the sign-in screen.
    covered.set(true);
    assert_eq!(step(&mut rt), Some(SheetStep::Close(sheet)));
    assert!(open.get_untracked(), "the app closed nothing");
}

#[test]
fn a_page_that_holds_nothing_but_a_request_can_still_be_hidden() {
    let mut rt = Runtime::new();
    let id = rt.build(|cx| {
        let open = cx.create_signal(true);
        let mut id = NodeId::default();
        cx.view(|cx| {
            cx.view(|cx| {
                id = cx.view(|cx| {
                    cx.switch(open).tag(part::OPEN).hidden(true);
                })
                .tag(native::ALERT)
                .hidden(true)
                .id();
            })
            .tag("scion:route:locked")
            .hidden(true);
        });
        id
    });
    assert!(!wants_dialog(&rt, id));
}

fn choices(items: &[(&str, &str)]) -> Vec<Choice> {
    let mut rt = Runtime::new();
    let id = rt.build(|cx| {
        let open = cx.create_signal(true);
        presented(cx, format!("{}:anchor=4294967297", native::MENU), open, items)
    });
    let model = native::read(&rt, id).unwrap();
    assert_eq!(anchor(&model).map(node_id_to_u64), Some(4_294_967_297));
    Content::of(&model).choices
}

#[test]
fn return_makes_the_choice_that_neither_closes_nor_destroys() {
    assert_eq!(main_choice(&choices(&[("Not now", ":cancel"), ("Send", "")])), Some(1));
    assert_eq!(main_choice(&choices(&[("Keep", ":cancel"), ("Delete", ":destructive")])), None);
}

#[test]
fn a_divider_starts_a_group_and_no_group_is_empty() {
    let groups = |items| {
        let groups = Content { choices: choices(items), ..Content::default() }.groups();
        groups.into_iter().map(|group| (group.start, group.end)).collect::<Vec<_>>()
    };
    assert_eq!(groups(&[("Edit", ""), ("Copy", ""), ("Delete", ":destructive:separated")]), [(0, 2), (2, 3)]);
    assert_eq!(groups(&[("Edit", ":separated"), ("Copy", "")]), [(0, 2)], "nothing is above the first");
    assert!(groups(&[]).is_empty());
}

/// A day is no moment. The picker's clock is UTC, and a day must come back as the day it was.
#[test]
fn a_day_and_a_time_come_back_as_they_were() {
    for days in [0.0, 1.0, 20815.0, -25567.0] {
        assert_eq!(day_of_moment(moment_of_day(days)), days);
        let (first, last) = day_range(days, days + 2.0);
        assert!(first <= moment_of_day(days) && moment_of_day(days + 2.0) <= last);
        assert_eq!((day_of_moment(first), day_of_moment(last)), (days, days + 2.0));
    }
    for minutes in [0.0, 1.0, 570.0, 1439.0] {
        assert_eq!(time_of_moment(moment_of_time(minutes)), minutes);
        // The wheel keeps the day the picker had, also one before 1970.
        assert_eq!(time_of_moment(moment_of_time(minutes) - 86_400.0 * 3.0), minutes);
    }
}

#[test]
fn a_control_with_a_size_of_its_own_ends_where_the_row_ends() {
    let at = |own, rtl| at_the_end((195.0, 44.0), own, rtl);
    assert_eq!(at((120.0, 34.0), false), Frame { x: 75.0, y: 5.0, width: 120.0, height: 34.0 });
    assert_eq!(at((120.0, 34.0), true).x, 0.0);
    assert_eq!(at((300.0, 34.0), false), Frame { x: 0.0, y: 5.0, width: 195.0, height: 34.0 }, "never wider");
}

/// What the user picked is put back when the app says no: the control is compared with the arena, and in
/// the arena nothing changed.
#[test]
fn a_choice_the_app_refuses_leaves_the_arena_as_it_was() {
    let mut rt = Runtime::new();
    let (chosen, id) = rt.build(|cx| {
        let chosen = cx.create_signal(1usize);
        let id = cx
            .view(|cx| {
                for i in 0..3 {
                    cx.button(["S", "M", "L"][i])
                        .tag(part::ITEM)
                        .hidden(true)
                        .reactive(move |patch| patch.set_a11y_state(A11yState::selected(chosen.get() == i)))
                        .on_tap(move || {
                            if i != 2 {
                                chosen.set(i);
                            }
                        });
                }
            })
            .tag(native::SEGMENTED)
            .id();
        (chosen, id)
    });
    rt.flush_mutations();
    let pick = |rt: &mut Runtime, i: usize| {
        let model = native::read(rt, id).unwrap();
        rt.dispatch_event(model.items[i].tap.unwrap(), EventPayload::Click);
        rt.flush_mutations();
        scion_ios::navigation::selected(&native::read(rt, id).unwrap())
    };
    assert_eq!(pick(&mut rt, 2), Some(1), "too large for the app");
    assert_eq!(pick(&mut rt, 0), Some(0));
    assert_eq!(chosen.get_untracked(), 0);
}

// ---- What a bar lies over ----

const NAVY: u32 = 0x1D24_33FF;

/// A page of `paint` with a bar over its top, laid out.
fn under_a_bar(paint: impl FnOnce(&mut UiContext<'_>)) -> (Runtime, NodeId) {
    let mut rt = Runtime::with_viewport(Viewport { width: 390.0, height: 844.0, ..Viewport::default() });
    let mut bar = NodeId::default();
    rt.build(|cx| {
        cx.screen(|cx| {
            cx.zstack(|cx| {
                paint(cx);
                bar = cx.view(|_| {}).width(Dimension::Percent(100.0)).height(44.0).id();
            })
            .width(Dimension::Percent(100.0))
            .height(Dimension::Percent(100.0));
        })
        .background(0xFFFF_FFFF)
        .ignore_safe_area();
    });
    let (mut layout, mut measurer, mut events) = (LayoutEngine::new(), MockTextMeasurer::new(), EventQueue::new());
    flush_frame_cycle(&mut rt, &mut layout, &mut measurer, &mut events);
    (rt, bar)
}

fn cover(cx: &mut UiContext<'_>, colour: u32) {
    cx.view(|_| {}).background(colour).width(Dimension::Percent(100.0)).height(Dimension::Percent(100.0));
}

/// A pale haze lay over the top of every picture that ran under the status bar.
#[test]
fn a_page_that_begins_with_a_picture_is_seen_to_the_edge() {
    let page = |content: fn(&mut UiContext<'_>)| {
        let mut rt = Runtime::new();
        let scroller = rt.build(|cx| {
            let mut scroller = None;
            cx.screen(|cx| {
                let page = cx.scroll_view(ScrollAxis::Vertical, content).width(Dimension::Percent(100.0)).height(Dimension::Percent(100.0));
                scroller = Some(page.id());
            })
            .ignore_safe_area();
            scroller.unwrap()
        });
        let (mut layout, mut measurer, mut events) = (LayoutEngine::new(), MockTextMeasurer::new(), EventQueue::new());
        flush_frame_cycle(&mut rt, &mut layout, &mut measurer, &mut events);
        begins_with_a_picture(&rt, scroller)
    };
    fn picture(cx: &mut UiContext<'_>, width: Dimension) {
        cx.image(scion_core::ImageSource::Asset("a".into())).width(width).height(300.0);
    }
    assert!(page(|cx| {
        cx.zstack(|cx| picture(cx, Dimension::Percent(100.0))).width(Dimension::Percent(100.0)).height(300.0);
        cx.text("Lisbon");
    }));
    assert!(!page(|cx| {
        cx.text("Lisbon");
        picture(cx, Dimension::Percent(100.0));
    }), "text comes first, and wants the fade");
    assert!(!page(|cx| picture(cx, Dimension::Px(64.0))), "a thumbnail");
}

/// The title of a bar was black on black: a light app has black titles, and the page under the bar was black.
#[test]
fn a_bar_reads_what_the_app_painted_under_it() {
    let behind = |paint: fn(&mut UiContext<'_>)| {
        let (rt, bar) = under_a_bar(paint);
        painted_behind(&rt, bar)
    };
    assert_eq!(behind(|_| {}), Some(0xFFFF_FFFF), "the screen");
    assert_eq!(behind(|cx| cover(cx, 0x0000_00FF)), Some(0x0000_00FF));
    assert_eq!(behind(|cx| cover(cx, 0x0000_0080)), Some(0x7F7F_7FFF), "half of it over white");
    assert_eq!(behind(|cx| {
        cover(cx, 0x0000_00FF);
        cx.shimmer().width(Dimension::Percent(100.0)).height(Dimension::Percent(100.0));
    }), None, "nobody knows the colours of what draws itself");
    assert_eq!(behind(|cx| {
        cx.view(|_| {}).background(0x0000_00FF).width(100.0).height(Dimension::Percent(100.0));
    }), None, "one end dark and the other light");
    assert_eq!(behind(|cx| {
        cx.scroll_view(ScrollAxis::Vertical, |cx| {
            cx.view(|_| {}).background(0x0000_00FF).width(Dimension::Percent(100.0)).height(200.0);
        })
        .background(0xF0F0_F0FF)
        .width(Dimension::Percent(100.0))
        .height(Dimension::Percent(100.0));
    }), Some(0xF0F0_F0FF), "what scrolls may have scrolled away");
    assert_eq!(behind(|cx| {
        cx.view(|_| {}).background(0x0000_00FF).width(Dimension::Percent(100.0)).height(200.0).hidden(true);
    }), Some(0xFFFF_FFFF), "what is hidden is not there");
}

#[test]
fn a_bar_over_the_other_appearance_takes_it_and_drops_an_accent_nobody_could_read() {
    let mut rt = Runtime::new();
    let id = rt.build(|cx| {
        cx.view(|cx| {
            cx.text("Trip").tag(part::TITLE).hidden(true);
        })
        .tag(native::NAV_BAR)
        .text_color(NAVY)
        .id()
    });
    let bar = |behind| BarContent::of(Bar::Navigation, &native::read(&rt, id).unwrap(), false).over(behind);
    let look = |content: BarContent| (content.dark, content.tint);
    assert_eq!(look(bar(None)), (false, Some(NAVY)), "over a picture it is the app's");
    assert_eq!(look(bar(Some(0xF7F7_F7FF))), (false, Some(NAVY)));
    assert_eq!(look(bar(Some(0x0000_00FF))), (true, Some(0xFFFF_FFFF)));
    assert!(contrast(0xFFFF_FFFF, 0x0000_00FF) > 20.9 && is_dark(NAVY) && !is_dark(0x7F7F_7FFF));
}
