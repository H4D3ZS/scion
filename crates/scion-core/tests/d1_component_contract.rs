//! The rows of `scion_core::component`, compared with what the runtime does with a node of each kind.
//!
//! [`make`] has an arm for every kind, so a new one does not compile here until it can be built. What
//! the hosts do is compared in the `d1_*` tests of their own crates.

use std::collections::BTreeSet;

use scion_core::component::{Binding, Hosts, Property, Reach};
use scion_core::*;

struct Signals {
    text: Signal<String>,
    number: Signal<f32>,
    on: Signal<bool>,
}

/// The component as an app makes it.
#[allow(deprecated)]
fn make<'a>(cx: &'a mut UiContext<'_>, kind: WidgetKind, signals: &Signals) -> NodeBuilder<'a> {
    match kind {
        WidgetKind::Screen => cx.screen(|_| {}),
        WidgetKind::View => cx.view(|_| {}),
        WidgetKind::Text => cx.text("text"),
        WidgetKind::Button => cx.button("text"),
        WidgetKind::TextInput => cx.text_input(signals.text),
        WidgetKind::ScrollView => cx.scroll_view(ScrollAxis::Horizontal, |_| {}),
        WidgetKind::LazyList => cx.lazy_list(3, |cx, _| cx.text("row").id()),
        WidgetKind::MetalSurface => cx.metal_surface(),
        WidgetKind::Image => cx.image(ImageSource::Asset("a".into())),
        WidgetKind::ProgressBar => cx.progress_bar(ProgressValue::Determinate(0.5)),
        WidgetKind::Shimmer => cx.shimmer(),
        WidgetKind::WebView => {
            let policy = WebViewPolicy::new(["example.com"]).expect("policy");
            cx.web_view(WebViewConfig::new("https://example.com", policy).expect("config"))
        }
        WidgetKind::RichTextInput => cx.rich_text_input(signals.text),
        WidgetKind::PlatformView => cx.platform_view("map"),
        WidgetKind::Slider => cx.slider(signals.number, 0.0..=10.0),
        WidgetKind::Switch => cx.switch(signals.on),
        WidgetKind::Spinner => cx.spinner(),
    }
}

/// Mounts one node of `kind` on a screen, with what `more` adds to it.
fn mount(kind: WidgetKind, more: impl FnOnce(NodeBuilder<'_>) -> NodeBuilder<'_>) -> (Runtime, Signals, NodeId, Vec<MutationOp>) {
    let mut rt = Runtime::new();
    let signals = Signals {
        text: rt.create_signal("old".to_owned()),
        number: rt.create_signal(2.0),
        on: rt.create_signal(false),
    };
    let mut id = NodeId::default();
    rt.build(|cx| {
        cx.screen(|cx| id = more(make(cx, kind, &signals)).id());
    });
    let ops = rt.flush_mutations();
    (rt, signals, id, ops)
}

/// The properties `ops` set, whichever node they are for.
fn properties(ops: &[MutationOp]) -> Vec<Property> {
    let only = |op: &MutationOp| match op.reach() {
        Reach::Only(property) => Some(property),
        Reach::Any => None,
    };
    ops.iter().filter_map(only).collect()
}

#[test]
fn a_node_is_what_the_row_of_its_kind_says() {
    for &kind in WidgetKind::ALL {
        let row = kind.component();
        let (rt, _, id, ops) = mount(kind, |node| node);
        let node = rt.get_node(id).expect("built");
        assert_eq!((node.kind, row.kind), (kind, kind));
        assert_eq!(format!("{kind:?}"), row.name);
        assert!(ops.contains(&MutationOp::CreateView { id, kind }), "{kind:?}");
        assert_eq!(node.semantics().role, row.role, "{kind:?}: the role a screen reader is told");
        assert_eq!(node.is_interactive(), row.interactive, "{kind:?}: whether it has to have a name");
        assert_eq!(WidgetKind::from_code(kind.code()), Some(kind));
        // What makes it has shown at least what it is for. The rows of a list are for no host.
        for property in properties(&ops).into_iter().filter(|p| *p != Property::Rows) {
            assert_ne!(row.takes(property), Hosts::NONE, "{kind:?} is sent {property:?}, which no host honours on it");
        }
    }
    assert_eq!(WidgetKind::from_code(WidgetKind::ALL.len() as u8), None);
}

/// Both ways, through the op and the event that the hosts exchange.
#[test]
fn a_bound_value_goes_out_and_comes_back() {
    for &kind in WidgetKind::ALL {
        let Some(binding) = kind.component().binds else { continue };
        let (mut rt, signals, id, ops) = mount(kind, |node| node);
        assert!(properties(&ops).contains(&binding.property()), "{kind:?} does not show its first value");

        rt.enter(|| {
            signals.text.set("new".into());
            signals.number.set(7.0);
            signals.on.set(true);
        });
        assert_eq!(properties(&rt.flush_mutations()), [binding.property()], "{kind:?} does not follow its signal");

        let handler = rt.get_node(id).expect("built").event_handlers[&binding.event()];
        let payload = match binding {
            Binding::Text => EventPayload::Text("typed".into()),
            Binding::Number => EventPayload::Value(4.0),
            Binding::Toggle => EventPayload::Value(0.0),
        };
        rt.dispatch_event(handler, payload);
        let came_back = rt.enter(|| match binding {
            Binding::Text => signals.text.get_untracked() == "typed",
            Binding::Number => signals.number.get_untracked() == 4.0,
            Binding::Toggle => !signals.on.get_untracked(),
        });
        assert!(came_back, "{kind:?} does not write its signal");
    }
}

/// `Runtime::tap` and `Runtime::enter_text` are how tests, `scion mcp` and the web bridge use an app.
/// A control they cannot move is one that no agent can test.
#[test]
fn a_test_can_move_every_control() {
    for &kind in WidgetKind::ALL {
        let Some(binding) = kind.component().binds else { continue };
        let (mut rt, signals, id, _) = mount(kind, |node| node);
        let moved = match binding {
            Binding::Text => rt.enter_text(id, "typed") && rt.enter(|| signals.text.get_untracked()) == "typed",
            Binding::Number => rt.enter_text(id, "4") && rt.enter(|| signals.number.get_untracked()) == 4.0,
            Binding::Toggle => rt.tap(id) && rt.enter(|| signals.on.get_untracked()),
        };
        assert!(moved, "{kind:?}");
    }
}

/// A call that compiles and does nothing is the defect this whole table is against. What no host honours
/// on a kind panics where it is written, and what one does honour goes through.
#[cfg(debug_assertions)]
#[test]
fn a_call_that_no_host_honours_panics() {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    type Call = fn(NodeBuilder<'_>) -> NodeBuilder<'_>;
    let calls: [(&str, Property, Call); 11] = [
        ("placeholder", Property::Placeholder, |node| node.placeholder("hint")),
        ("placeholder_color", Property::PlaceholderColor, |node| node.placeholder_color(0xFF00_00FFu32)),
        ("return_key_type", Property::ReturnKey, |node| node.return_key_type(ReturnKeyType::Send)),
        ("keyboard", Property::Entry, |node| node.keyboard(Keyboard::Email)),
        ("content_type", Property::Entry, |node| node.content_type(TextContent::Password)),
        ("capitals", Property::Entry, |node| node.capitals(Capitals::Never)),
        ("autocorrect", Property::Entry, |node| node.autocorrect(false)),
        ("content_mode", Property::Image, |node| node.content_mode(ContentMode::Fill)),
        ("step", Property::Control, |node| node.step(1.0)),
        ("control_enabled", Property::Control, |node| node.control_enabled(false)),
        ("control_colors", Property::Control, |node| node.control_colors(1, 2, 3)),
    ];
    let events = [
        EventKind::Tap,
        EventKind::TextChanged,
        EventKind::FocusChanged,
        EventKind::Scroll,
        EventKind::Submit,
        EventKind::LongPress,
        EventKind::Refresh,
        EventKind::Pan,
        EventKind::Navigation,
        EventKind::ValueChanged,
    ];
    let tags = [native::PAGED, native::SCROLL_RESET, native::LIVE_SCROLL, native::CLIP, "home-dock"];
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let mut wrong = Vec::new();
    for &kind in WidgetKind::ALL {
        let row = kind.component();
        let mut expect = |what: String, honoured: bool, call: &dyn Fn()| {
            if catch_unwind(AssertUnwindSafe(call)).is_ok() != honoured {
                wrong.push(format!("{what} on {}: expected {}", row.name, if honoured { "to pass" } else { "a panic" }));
            }
        };
        for (name, property, call) in &calls {
            expect((*name).into(), row.takes(*property) != Hosts::NONE, &|| drop(mount(kind, call)));
        }
        for event in events {
            expect(format!("{event:?}"), row.raises(event) != Hosts::NONE, &|| drop(mount(kind, |node| node.on_event(event, |_| {}))));
        }
        for tag in tags {
            expect(tag.into(), row.may_ask(tag), &|| drop(mount(kind, |node| node.tag(tag))));
        }
    }
    std::panic::set_hook(hook);
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// What a field is for reaches a host in the op that styles it, and outlives a restyle: a theme that
/// changes would otherwise put the letters back over a number field.
#[test]
fn what_a_field_is_for_is_in_the_op_that_styles_it() {
    let styled = |ops: &[MutationOp], id: NodeId| {
        ops.iter().rev().find_map(|op| match op {
            MutationOp::SetTextStyle { id: at, font_family, .. } if *at == id => Some(TextEntry::parse(font_family.as_deref())),
            _ => None,
        })
    };
    let kinds = WidgetKind::ALL.iter().filter(|kind| kind.component().takes(Property::Entry) != Hosts::NONE);
    assert_eq!(kinds.clone().count(), 2, "text_input and rich_text_input");
    for &kind in kinds {
        let (_, _, id, ops) = mount(kind, |node| {
            let node = node.content_type(TextContent::Username).keyboard(Keyboard::Email);
            node.capitals(Capitals::Words).autocorrect(true).font_family("scion:tnum")
        });
        let asked = TextEntry {
            keyboard: Keyboard::Email,
            content: Some(TextContent::Username),
            capitals: Capitals::Words,
            corrects: true,
        };
        assert_eq!(styled(&ops, id), Some(asked), "{kind:?}");

        let mut rt = Runtime::new();
        let on = rt.create_signal(false);
        let text = rt.create_signal(String::new());
        let mut id = NodeId::default();
        rt.build(|cx| {
            cx.screen(|cx| {
                let node = if kind == WidgetKind::TextInput { cx.text_input(text) } else { cx.rich_text_input(text) };
                id = node
                    .content_type(TextContent::OneTimeCode)
                    .reactive(move |patch| {
                        let color_rgba = if on.get() { 0xFFFF_FFFF } else { 0x0000_00FF };
                        patch.set_text_style(ResolvedTextStyle { color_rgba, ..ResolvedTextStyle::default() });
                    })
                    .id();
            });
        });
        rt.flush_mutations();
        rt.enter(|| on.set(true));
        let asked = TextEntry {
            keyboard: Keyboard::Number,
            content: Some(TextContent::OneTimeCode),
            capitals: Capitals::Never,
            corrects: false,
        };
        assert_eq!(styled(&rt.flush_mutations(), id), Some(asked), "{kind:?} after a restyle");
    }
}

/// The constants of `native.rs`, read out of its source so that a new one is not missed.
#[test]
fn every_request_belongs_to_a_kind() {
    let source = include_str!("../src/native.rs");
    let tags: BTreeSet<&str> = source
        .lines()
        .filter_map(|line| line.strip_prefix("pub const ")?.split_once(": &str = \"")?.1.strip_suffix("\";"))
        .collect();
    assert!(tags.len() > 15, "{tags:?}");
    let named: BTreeSet<&str> = WidgetKind::ALL.iter().flat_map(|kind| kind.component().asks).copied().collect();
    assert_eq!(tags, named, "add the request to the `asks` of the kinds that may carry it");

    let row = WidgetKind::View.component();
    assert!(row.may_ask(native::GLASS) && row.may_ask("scion:glass:thin") && row.may_ask("home-dock"));
    // The layout and the core read these themselves.
    assert!(row.may_ask("scion:grid-cols=2/3/4") && WidgetKind::Text.component().may_ask("scion:route:home"));
    assert!(!row.may_ask(native::PAGED) && !WidgetKind::Button.component().may_ask("scion:native:menu:anchor=4"));
}

/// The calls a row prints exist.
#[test]
fn what_a_row_says_to_call_is_there() {
    let runtime = include_str!("../src/runtime.rs");
    for &kind in WidgetKind::ALL {
        for call in kind.component().calls {
            let name = call.split('(').next().expect("name");
            assert!(runtime.contains(&format!("pub fn {name}")), "{kind:?}: cx.{call}");
        }
    }
}
