//! What the host decides about text fields, glass, scroll edges, pictures and VoiceOver before it calls
//! UIKit. Whether UIKit then does what it is told takes a device: nothing here is visual evidence.

use scion_core::component::Binding;
use scion_core::{
    A11yRole, A11yState, A11yTree, ContentMode, Dimension, Frame, ImageSource, NodeId, Runtime, ScrollAxis,
    Viewport, WidgetKind, native,
};
use scion_ios::common::{IosA11yContainer, IosA11yNode, flush_frame_cycle};
use scion_ios::edges::{Edge, edge_under, scroller_under};
use scion_ios::glass::is_chrome;
use scion_ios::image_requests::ImageRequests;
use scion_ios::spoken::{Announced, announces_itself, opened};
use scion_ios::EventQueue;
use scion_layout::{LayoutEngine, MockTextMeasurer};

/// The body of `fn name(` in `source`, at four spaces of indentation.
fn body<'a>(source: &'a str, name: &str) -> &'a str {
    let (_, rest) = source.split_once(&format!("fn {name}(")).unwrap_or_else(|| panic!("no `{name}`"));
    rest.split_once("\n    }\n").expect("its end").0
}

// Text fields

/// UIKit refuses key-value coding for these and `objc2` panics on a checked send, so they go through one
/// function. A field that is a `UITextView` has the same traits.
#[test]
fn every_kind_of_field_is_told_what_it_is_for() {
    let mounter = include_str!("../src/mounter.rs");
    let entry = include_str!("../src/mounter/entry.rs");
    let style = body(mounter, "set_text_style");
    assert!(style.contains("Some(WidgetKind::TextInput | WidgetKind::RichTextInput)"));
    assert!(style.find("self.set_entry(id, font_family)").unwrap() < style.find("TextTraits::parse").unwrap());
    assert!(body(mounter, "destroy_view").contains("self.entries.remove(&id)"), "the next node with this id is another field");
    for setter in ["setKeyboardType:", "setAutocapitalizationType:", "setAutocorrectionType:", "setSmartQuotesType:"] {
        assert!(entry.contains(&format!("set_trait(field, sel!({setter})")), "{setter}");
    }
    assert!(entry.contains("reloadInputViews"), "a keyboard that is up stays the old one");
    // As on Android: a password that is shown must not be learned by the keyboard.
    let secret = entry.split_once("|| self.last_secure.contains_key(&id) {").unwrap().1;
    assert!(secret.trim_start().starts_with("entry = entry.secret();"));
}

// Glass

#[test]
fn glass_that_scrolls_with_the_page_is_not_chrome() {
    let mut rt = Runtime::new();
    let mut ids: Vec<(NodeId, bool, &str)> = Vec::new();
    rt.build(|cx| {
        let open = cx.create_signal(true);
        cx.screen(|cx| {
            ids.push((cx.view(|_| {}).tag(native::GLASS).id(), true, "a dock beside the page"));
            cx.scroll_view(ScrollAxis::Vertical, |cx| {
                cx.vstack(|cx| ids.push((cx.view(|_| {}).tag(native::GLASS).id(), false, "a card")));
                cx.scroll_view(ScrollAxis::Horizontal, |cx| {
                    ids.push((cx.view(|_| {}).tag(native::GLASS).id(), false, "a card in a carousel"));
                });
                cx.overlay(open, true, |cx| ids.push((cx.view(|_| {}).tag(native::GLASS).id(), true, "a menu over the page")));
            });
            cx.scroll_view(ScrollAxis::Horizontal, |cx| {
                ids.push((cx.view(|_| {}).tag(native::GLASS).id(), true, "a strip of filters"));
            });
        });
    });
    assert_eq!(ids.len(), 5);
    for (id, chrome, what) in ids {
        assert_eq!(is_chrome(&rt, id), chrome, "{what}");
    }
}

/// The one place that makes glass asks, and Liquid Glass needs both answers.
#[test]
fn the_mounter_asks_whether_glass_is_chrome() {
    let mounter = include_str!("../src/mounter.rs");
    assert_eq!(mounter.matches("glass::Glass::new(material, is_chrome(runtime, id), self.mtm)").count(), 1);
    let glass = include_str!("../src/mounter/glass.rs");
    assert!(glass.contains("let liquid = has_liquid && chrome;"));
    assert!(body(glass, "new").contains("native::refuse(native::GLASS, why)"), "never in silence");
}

/// `Runtime::set_appearance` lets an app be dark on a light phone. The root view is where the host reads
/// the system's own appearance, so it must never be told the app's.
#[test]
fn native_views_take_the_appearance_of_the_app() {
    let mounter = include_str!("../src/mounter.rs");
    let native = include_str!("../src/mounter/native.rs");
    assert!(body(mounter, "create_view").contains("view.setOverrideUserInterfaceStyle(user_interface_style(runtime.viewport().dark_mode))"));
    assert!(body(native, "settle_native").contains("self.settle_appearance(runtime)"));
    let settle = body(native, "settle_appearance");
    assert!(settle.contains("WidgetKind::Screen") && settle.contains("set_appearance(&hosted.controller, style)"));
    for source in [mounter, native] {
        assert!(!source.contains("root_container.setOverrideUserInterfaceStyle"));
    }
}

/// The sheet was always painted, so iOS 26 had no chance to give it its material.
#[test]
fn a_sheet_whose_content_paints_nothing_is_left_to_the_system() {
    let host = body(include_str!("../src/mounter/native.rs"), "host_content");
    let painted = host.find("if background_alpha(content) > 0.0 {").expect("the content's own colour comes first");
    let older = host.find("} else if !liquid_glass_available() {").expect("before iOS 26 it would be see-through");
    assert!(painted < older);
}

// Scroll edges

#[test]
fn chrome_is_over_an_edge_only_with_content_under_it() {
    let page = Frame { x: 0.0, y: 0.0, width: 390.0, height: 844.0 };
    let at = |y, height| edge_under(Frame { x: 0.0, y, width: 390.0, height }, page);
    assert_eq!(at(0.0, 98.0), Some(Edge::Top));
    assert_eq!(at(761.0, 83.0), Some(Edge::Bottom));
    assert_eq!(at(400.0, 44.0), None, "a button in the middle");
    assert_eq!(at(0.0, 844.0), None, "a cover");
    let below_a_bar = Frame { y: 98.0, height: 746.0, ..page };
    assert_eq!(edge_under(Frame { height: 98.0, ..page }, below_a_bar), None, "they only touch");
}

#[test]
fn the_page_under_a_bar_is_found_wherever_the_bar_was_made() {
    let mut rt = Runtime::with_viewport(Viewport { width: 390.0, height: 844.0, ..Viewport::default() });
    let (mut page, mut bar, mut inner) = (NodeId::default(), NodeId::default(), NodeId::default());
    let hidden = rt.build(|cx| {
        let hidden = cx.create_signal(false);
        cx.screen(|cx| {
            cx.zstack(|cx| {
                page = cx
                    .scroll_view(ScrollAxis::Vertical, |cx| {
                        inner = cx.view(|_| {}).height(Dimension::Px(60.0)).width(Dimension::Percent(100.0)).id();
                    })
                    .width(Dimension::Percent(100.0))
                    .height(Dimension::Percent(100.0))
                    .reactive(move |patch| patch.set_hidden(hidden.get()))
                    .id();
                bar = cx.view(|_| {}).width(Dimension::Percent(100.0)).height(Dimension::Px(60.0)).id();
            })
            .width(Dimension::Percent(100.0))
            .height(Dimension::Percent(100.0));
        })
        .ignore_safe_area();
        hidden
    });
    let (mut layout, mut measurer, mut events) = (LayoutEngine::new(), MockTextMeasurer::new(), EventQueue::new());
    flush_frame_cycle(&mut rt, &mut layout, &mut measurer, &mut events);
    assert_eq!(scroller_under(&rt, bar), Some((page, Edge::Top)));
    assert_eq!(scroller_under(&rt, inner), None, "content is not over the page it is in");

    // The screen went behind another.
    rt.enter(|| hidden.set(true));
    flush_frame_cycle(&mut rt, &mut layout, &mut measurer, &mut events);
    assert_eq!(scroller_under(&rt, bar), None);
}

// A second mount

/// An embedded screen that was closed and opened again showed none of its remote pictures: the record of
/// the first opening said that they had been asked for.
#[test]
fn the_same_node_of_another_mount_asks_for_its_picture_again() {
    let picture = ImageSource::Url("https://example.com/a.jpg".into());
    let mut requests = ImageRequests::default();
    assert!(requests.want(1, &picture, ContentMode::Cover));
    assert!(requests.start(1, (300, 200)).is_some());
    assert!(!requests.want(1, &picture, ContentMode::Cover), "it is on its way");
    assert_eq!(requests.start(1, (310, 200)), None, "a tenth larger is not worth a load");
    assert!(requests.start(1, (400, 200)).is_some());

    // What closed the screen last time left the record; a mount starts from none.
    let mut requests = ImageRequests::default();
    assert!(requests.want(1, &picture, ContentMode::Cover));
    assert_eq!(requests.start(1, (300, 200)), Some((picture.clone(), ContentMode::Cover)));

    requests.forget(1);
    assert!(requests.want(1, &picture, ContentMode::Cover), "nor when only its view went");
}

/// Up to 48 MB of decoded pictures stayed when the system asked for memory, and while nobody saw the app.
#[test]
fn pictures_are_given_back_when_memory_is_short() {
    let app = include_str!("../src/app.rs");
    let lifecycle = app.split_once("fn apply_lifecycle(").unwrap().1.split_once("\n    }\n").unwrap().0;
    let (_, asked) = lifecycle.split_once("LifecycleEvent::LowMemory | LifecycleEvent::Background").expect("both");
    assert!(asked.split_once('}').unwrap().0.contains("images::let_go()"));
}

/// Every table on this thread that is kept by node has to be in here, or a second mount inherits it.
#[test]
fn a_mounter_starts_without_what_the_last_one_left() {
    let mounter = include_str!("../src/mounter.rs");
    let (_, new) = mounter.split_once("pub fn new(root_container: Retained<UIView>, mtm: MainThreadMarker) -> Self {").unwrap();
    assert!(new.split_once("\n        Self {").unwrap().0.contains("forget_previous_mount();"));
    let forget = mounter.split_once("fn forget_previous_mount() {").unwrap().1.split_once("\n}\n").unwrap().0;
    for table in [
        "images::forget_all()",
        "async_text::forget_all()",
        "drain_pan_samples()",
        "drain_zoom_inputs()",
        "drain_scroll_samples()",
        "scion_layout::motion::drain()",
        "scion_core::drain_requests()",
    ] {
        assert!(forget.contains(table), "{table}");
    }
    let images = include_str!("../src/images.rs");
    let all = images.split_once("fn forget_all() {").unwrap().1.split_once("\n}\n").unwrap().0;
    for table in ["pending", "wanted", "views", "placeholders"] {
        assert!(all.contains(&format!("pipeline.{table}")), "{table}");
    }
    let text = include_str!("../src/mounter/async_text.rs");
    assert!(!text.contains("generation += 1"), "a count per view starts again with the next tree");
}

// VoiceOver

/// The list was written out in the mounter, where a new control would have been forgotten: VoiceOver
/// would have called a control that UIKit announces a plain button, and read a value that never moves.
#[test]
fn a_control_that_uikit_announces_keeps_its_own_words() {
    let own: Vec<WidgetKind> = WidgetKind::ALL.iter().copied().filter(|kind| announces_itself(*kind)).collect();
    assert_eq!(own, [WidgetKind::Slider, WidgetKind::Switch]);
    for &kind in WidgetKind::ALL {
        // Each of them has a class of UIKit's that does the announcing, and reports a value.
        let row = kind.component();
        let moves = matches!(row.binds, Some(Binding::Number | Binding::Toggle));
        assert_eq!(announces_itself(kind), moves, "{kind:?}");
        if moves {
            assert!(row.ios.class.starts_with("UI") && row.ios.class != "UIView", "{kind:?} is a {}", row.ios.class);
        }
    }

    let on = A11yState::checked(true);
    let words = A11yState { value: Some("Half".into()), ..A11yState::checked(true) };
    for kind in own {
        let said = Announced::of(kind, A11yRole::Switch, &on);
        assert_eq!(said, Announced { role: A11yRole::None, toggle: false, selected: false, value: None }, "{kind:?}");
        assert_eq!(Announced::of(kind, A11yRole::Slider, &words).value, Some("Half"), "the app's words win");
        assert!(Announced::of(kind, A11yRole::None, &A11yState::selected(true)).selected);
    }
    // One that the app draws has nobody else to speak for it.
    let drawn = Announced::of(WidgetKind::View, A11yRole::Switch, &on);
    assert_eq!(drawn, Announced { role: A11yRole::Switch, toggle: true, selected: false, value: Some("1") });

    let control = include_str!("../src/mounter/control.rs");
    let speak = body(control, "speak");
    assert!(speak.contains("Announced::of(kind,") && !speak.contains("WidgetKind::Slider"), "one list");
}

/// UIKit hides what is inside an accessibility element, and a web view with a name was one.
#[test]
fn a_named_page_or_map_can_be_walked_through() {
    for kind in [WidgetKind::WebView, WidgetKind::PlatformView] {
        let element = IosA11yNode::resolve(kind, A11yRole::None, A11yTree::Auto, false, true);
        let named = opened(kind, element, true);
        assert_eq!((named.is_element, named.container), (false, IosA11yContainer::SemanticGroup), "{kind:?}");
        assert_eq!(opened(kind, element, false).container, IosA11yContainer::None);
        let hidden = IosA11yNode::resolve(kind, A11yRole::None, A11yTree::Hidden, false, true);
        assert_eq!(opened(kind, hidden, true), hidden);
    }
    let button = IosA11yNode::resolve(WidgetKind::Button, A11yRole::Button, A11yTree::Auto, false, true);
    assert_eq!(opened(WidgetKind::Button, button, true), button);
    assert!(body(include_str!("../src/mounter/control.rs"), "apply_a11y_structure").contains("opened(kind, node, has_label)"));
}

/// iOS kept a pool of views for rows that nothing ever put on screen.
#[test]
fn a_lazy_list_does_not_pretend_to_have_rows() {
    let mounter = include_str!("../src/mounter.rs");
    let row = WidgetKind::LazyList.component();
    assert_eq!(row.works_on, scion_core::component::Hosts::NONE);
    assert!(!mounter.contains("list_slots") && !mounter.contains("template_pools"));
    assert!(mounter.contains("the rows of `cx.lazy_list`; use `scion_ui::virtual_list`"));
}

// Background work

/// A task takes the waker and the spawner along when it starts, and the builder of the first screen can
/// start one. Whichever is set later is missing: the task then runs on the main thread, or nobody hears that
/// it is done.
#[test]
fn a_task_has_a_thread_from_the_first_build_on() {
    let app = include_str!("../src/app.rs");
    for (runtime, built) in [("fresh", "builder(&mut fresh);"), ("runtime", "builder(&mut runtime);")] {
        assert_eq!(app.matches(built).count(), 1, "{built}");
        let (before, _) = app.split_once(built).unwrap();
        let made = before.rfind(&format!("let mut {runtime} = ")).expect("it is made there");
        assert!(before[made..].contains(&format!("run_tasks_in_background(&{runtime});")), "{runtime}");
    }
    let (_, set) = app.split_once("fn run_tasks_in_background(").unwrap();
    let set = set.split_once("\n}\n").unwrap().0;
    assert!(set.contains("set_waker(") && set.contains("set_task_spawner(") && set.contains("std::thread::spawn(task)"));
}
