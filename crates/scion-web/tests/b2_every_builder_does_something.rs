//! Every builder, patch setter and responsive override reaches a host.
//!
//! A builder that writes a field nobody reads compiles, has a doc comment and does nothing. Asserting
//! that the field was set does not notice. So each method here is called in a scene of its own, the
//! same scene is mounted without the call, and what a host is given has to differ: an op, a frame, a
//! motion, or an answer to something the user does.
//!
//! The methods are read out of the source, so one that is added without a case fails, and
//! [`node_fields`] stops compiling when `UiNode` or `LayoutStyle` gets a field.
//!
//! What it does not see: an op that differs but that one host ignores (see [`IGNORED_OPS`] for those
//! that all of them do), a value a host applies wrongly, and builders outside `scion-core`.

#![allow(deprecated)]

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use scion_core::*;
use scion_layout::{LayoutEngine, MockTextMeasurer};

const RUNTIME: &str = include_str!("../../scion-core/src/runtime.rs");
const NODE: &str = include_str!("../../scion-core/src/node.rs");

/// Ops every host takes and does nothing visible with. A builder has to do better than one of these.
const IGNORED_OPS: &[&str] = &["BindListTemplate", "UpdateListItem"];

/// Events no host sends for what a user does to the view, so binding one is not an effect.
const UNSENT_EVENTS: &[EventKind] = &[EventKind::Swipe];

/// Known to do nothing, each with what to use instead. They stay listed until they are removed or a
/// host reads them; a deprecated one also has to say so, and one that starts to work has to leave.
const DEAD: &[(&str, &str)] = &[
    ("NodeBuilder::spring", "deprecated"),
    ("NodeBuilder::fallback_asset", "deprecated"),
    ("NodeBuilder::template_id", "deprecated"),
    ("NodePatch::set_lazy_item_count", "deprecated"),
    ("NodeBuilder::on_swipe", "deprecated"),
];

/// Methods that read the node instead of changing it, or that the framework calls for itself.
const NOT_A_CHANGE: &[&str] = &[
    "NodeBuilder::id",
    "NodeBuilder::mark_motion_site",
    // Notes for `private` what a component is bound to.
    "NodeBuilder::bound_to",
    "NodePatch::id",
    "NodePatch::content_size",
    "NodePatch::frame",
    "NodePatch::viewport",
    "ResponsiveStyle::new",
];

/// Fields a host reads off the node, with a line of the host that does. No op carries them.
const READ_OFF_THE_NODE: &[(&str, &[(&str, &str)])] = &[
    (
        "NodeBuilder::haptic",
        &[
            ("../../scion-ios/src/mounter.rs", "|n| n.haptic"),
            ("../../scion-android/src/pack.rs", "node.haptic"),
        ],
    ),
    (
        "NodeBuilder::entrance_stagger",
        &[
            ("../../scion-ios/src/mounter/motion.rs", "|n| n.entrance_stagger"),
            ("../../scion-android/src/pack.rs", "|n| n.entrance_stagger"),
            ("../../scion-wasm-abi/src/guest/tactile.rs", "|n| n.entrance_stagger"),
        ],
    ),
    // What a host saves leaves the field out: `scion-core/tests/restore_tests.rs` looks for the secrets in it.
    (
        "NodeBuilder::private",
        &[
            ("../../scion-core/src/runtime/restoring.rs", "|node| node.is_secret"),
            ("../../scion-ios/src/app.rs", "state.runtime.snapshot_state("),
            ("../../scion-android/src/jni_bridge.rs", "self.runtime.snapshot_state("),
        ],
    ),
    (
        "NodeBuilder::tag",
        &[
            ("../../scion-ios/src/mounter.rs", "n.tag.as_deref()"),
            ("../../scion-android/src/pack.rs", "node.tag.as_deref()"),
        ],
    ),
];

thread_local! {
    /// What the app's own callbacks did.
    static HEARD: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn hear(what: impl Into<String>) {
    HEARD.with(|heard| heard.borrow_mut().push(what.into()));
}

/// The phones' hosts only compile for a phone, so what they do with a drag is read here. What the
/// handler then hears is `on_pan_hears_a_whole_drag_..` in `scion-wasm-abi`.
#[test]
fn the_phones_tell_on_pan_of_every_sample() {
    for (host, source, drain) in [
        ("iOS", include_str!("../../scion-ios/src/app.rs"), "fn drain_gesture_motion(&mut self)"),
        ("Android", include_str!("../../scion-android/src/jni_bridge.rs"), "fn drain_gesture_motion(state:"),
    ] {
        let (_, body) = source.split_once(drain).unwrap_or_else(|| panic!("{host} has no {drain}"));
        let body = body.split_once("\n}").map_or(body, |(body, _)| body);
        let engine = body.find("motion_engine.apply_pan_sample(sample,").unwrap_or_else(|| panic!("{host} moves nothing"));
        let handler = body.find("runtime.dispatch_pan(&sample)").unwrap_or_else(|| panic!("{host} does not tell `.on_pan`"));
        // The same loop hands one sample to both, whatever its phase.
        assert!(engine < handler && !body[engine..handler].contains(['{', '}']), "{host}: {}", &body[engine..handler]);
    }
}

/// Builds a scene. `on` says whether to make the call in question, and `flag` turns true after the
/// scene is mounted, for a patch that comes later.
type Scene = Box<dyn Fn(&mut UiContext<'_>, bool, Signal<bool>)>;

struct Seen {
    /// Everything a host is given, stage by stage.
    given: Vec<String>,
    nodes: Vec<UiNode>,
}

fn viewport(width: f32, height: f32) -> Viewport {
    let safe_insets = Insets { top: 40.0, bottom: 30.0, left: 0.0, right: 0.0 };
    Viewport { width, height, scale_factor: 2.0, safe_insets, ..Viewport::default() }
}

/// Mounts `scene` and takes it through what happens to an app: its own state changes, the keyboard
/// comes up, the text size and the direction change, the window is resized, a user touches everything.
fn watch(scene: &Scene, on: bool) -> Seen {
    let _ = drain_requests();
    let _ = scion_layout::motion::drain();
    HEARD.with(|heard| heard.borrow_mut().clear());

    let mut rt = Runtime::with_viewport(viewport(390.0, 800.0));
    let flag = rt.create_signal(false);
    rt.build(|cx| scene(cx, on, flag));
    let (mut layout, mut measurer) = (LayoutEngine::new(), MockTextMeasurer::new());
    let mut given = Vec::new();
    let mut settle = |rt: &mut Runtime, stage: &str, given: &mut Vec<String>| {
        let mut ops = rt.flush_mutations();
        ops.extend(layout.compute(rt, &mut measurer));
        for op in ops {
            let counts = match &op {
                MutationOp::BindEvent { event, .. } => !UNSENT_EVENTS.contains(event),
                op => !IGNORED_OPS.contains(&op.name()),
            };
            if counts {
                // Handlers are numbered as they are made, which says nothing by itself.
                let op = if let MutationOp::BindEvent { id, event, .. } = op {
                    MutationOp::BindEvent { id, event, handler_id: 0 }
                } else {
                    op
                };
                given.push(format!("{stage}: {op:?}"));
            }
        }
        given.extend(drain_requests().iter().map(|request| format!("{stage}: {request:?}")));
        given.extend(scion_layout::motion::drain().iter().map(|command| format!("{stage}: {command:?}")));
        given.extend(HEARD.with(|heard| std::mem::take(&mut *heard.borrow_mut())).into_iter().map(|h| format!("{stage}: {h}")));
    };
    settle(&mut rt, "mounted", &mut given);
    if on {
        rt.enter(|| flag.set(true));
    }
    settle(&mut rt, "changed", &mut given);
    let phone = viewport(390.0, 800.0);
    for (stage, viewport) in [
        ("keyboard", Viewport { keyboard_height: 300.0, ..phone }),
        ("larger text", Viewport { font_scale: 1.5, ..phone }),
        ("right to left", Viewport { direction: LayoutDirection::Rtl, ..phone }),
        ("narrow", viewport(320.0, 600.0)),
        ("landscape", viewport(800.0, 390.0)),
        ("tablet", viewport(1000.0, 1200.0)),
    ] {
        rt.set_viewport(viewport);
        settle(&mut rt, stage, &mut given);
    }
    let nodes: Vec<UiNode> = rt.nodes().map(|(_, node)| node.clone()).collect();
    for node in &nodes {
        // What a host does once a view is mounted, and what a user may do to it.
        rt.invoke_native_view_hooks(node.id, &mut ());
        rt.tap(node.id);
        for (&event, &handler) in &node.event_handlers {
            let payload = match event {
                EventKind::FocusChanged => EventPayload::Focus(true),
                EventKind::TextChanged => EventPayload::Text("typed".into()),
                EventKind::ValueChanged => EventPayload::Value(1.0),
                EventKind::Navigation => {
                    EventPayload::Navigation(NavigationEvent { phase: NavigationPhase::Finished, url: "u".into() })
                }
                _ => EventPayload::Empty,
            };
            if !matches!(event, EventKind::Tap | EventKind::Swipe) {
                rt.dispatch_event(handler, payload);
            }
        }
    }
    settle(&mut rt, "touched", &mut given);
    if let Some(root) = rt.root() {
        rt.remove_node(root);
    }
    settle(&mut rt, "removed", &mut given);
    Seen { given, nodes }
}

/// Builds the node a call is made on.
type Base = for<'a> fn(&'a mut UiContext<'_>) -> NodeBuilder<'a>;

type Cases = BTreeMap<String, Scene>;

/// `call` on the builder `base` makes, inside a screen.
fn builder(
    cases: &mut Cases,
    name: &str,
    base: Base,
    call: impl Fn(NodeBuilder<'_>) -> NodeBuilder<'_> + 'static,
) {
    let scene: Scene = Box::new(move |cx, on, _| {
        cx.screen(|cx| {
            let node = base(cx);
            let _ = if on { call(node) } else { node };
        });
    });
    assert!(cases.insert(format!("NodeBuilder::{name}"), scene).is_none(), "{name} twice");
}

/// `change` made to the node `base` builds, once it is on screen.
fn patch(
    cases: &mut Cases,
    name: &str,
    base: Base,
    change: impl Fn(&mut NodePatch<'_>) + Clone + 'static,
) {
    let scene: Scene = Box::new(move |cx, _, flag| {
        let change = change.clone();
        cx.screen(|cx| {
            let _ = base(cx).reactive(move |patch| {
                if flag.get() {
                    change(patch);
                }
            });
        });
    });
    assert!(cases.insert(format!("NodePatch::{name}"), scene).is_none(), "{name} twice");
}

/// `style` applied to the box `base` builds, on every phone.
fn responsive(
    cases: &mut Cases,
    name: &str,
    base: Base,
    style: fn(ResponsiveStyle) -> ResponsiveStyle,
) {
    let scene: Scene = Box::new(move |cx, on, _| {
        cx.screen(|cx| {
            let node = base(cx);
            let _ = if on { node.on_compact(style) } else { node };
        });
    });
    assert!(cases.insert(format!("ResponsiveStyle::{name}"), scene).is_none(), "{name} twice");
}

const TEXT: &str = "Some words that are long enough to go over more than one line on a phone";

fn text<'a>(cx: &'a mut UiContext<'_>) -> NodeBuilder<'a> {
    cx.text(TEXT)
}
fn view<'a>(cx: &'a mut UiContext<'_>) -> NodeBuilder<'a> {
    cx.view(|_| {})
}
/// Two boxes in a row that leaves room on both axes.
fn row<'a>(cx: &'a mut UiContext<'_>) -> NodeBuilder<'a> {
    cx.hstack(|cx| {
        cx.view(|_| {}).width(60.0).height(20.0);
        cx.view(|_| {}).width(40.0).height(30.0);
    })
    .width(300.0)
    .height(100.0)
}
fn field<'a>(cx: &'a mut UiContext<'_>) -> NodeBuilder<'a> {
    let text = cx.create_signal(String::new());
    cx.text_input(text)
}
fn slider<'a>(cx: &'a mut UiContext<'_>) -> NodeBuilder<'a> {
    let value = cx.create_signal(0.3);
    cx.slider(value, 0.0..=1.0)
}
fn image<'a>(cx: &'a mut UiContext<'_>) -> NodeBuilder<'a> {
    cx.image(ImageSource::Url("https://example.com/a.png".into()))
}
fn web<'a>(cx: &'a mut UiContext<'_>) -> NodeBuilder<'a> {
    cx.web_view(web_config("https://example.com/"))
}
fn web_config(url: &str) -> WebViewConfig {
    WebViewConfig::new(url, WebViewPolicy::new(["example.com"]).unwrap()).unwrap()
}
fn list<'a>(cx: &'a mut UiContext<'_>) -> NodeBuilder<'a> {
    cx.lazy_list(3, |cx, _| cx.text("row").id()).height(100.0)
}

/// A call on the second of two boxes in a row 300 points wide and 100 high.
fn inside_row(cases: &mut Cases, name: &str, width: f32, call: fn(NodeBuilder<'_>) -> NodeBuilder<'_>) {
    let scene: Scene = Box::new(move |cx, on, _| {
        cx.screen(|cx| {
            cx.hstack(|cx| {
                cx.view(|_| {}).width(width).height(20.0);
                let node = cx.view(|_| {}).width(width).height(20.0);
                let _ = if on { call(node) } else { node };
            })
            .width(300.0)
            .height(100.0);
        });
    });
    assert!(cases.insert(format!("NodeBuilder::{name}"), scene).is_none(), "{name} twice");
}

/// A call on the screen itself, with a box that fills it.
fn on_screen(cases: &mut Cases, name: &str, call: fn(NodeBuilder<'_>) -> NodeBuilder<'_>) {
    let scene: Scene = Box::new(move |cx, on, _| {
        let screen = cx.screen(|cx| {
            cx.view(|_| {}).flex_grow(1.0);
        });
        let _ = if on { call(screen) } else { screen };
    });
    assert!(cases.insert(format!("NodeBuilder::{name}"), scene).is_none(), "{name} twice");
}

#[allow(clippy::too_many_lines)]
fn cases() -> Cases {
    let mut cases = Cases::new();
    let c = &mut cases;
    let all = Insets::all(12.0);

    // Layout.
    builder(c, "padding", text, move |n| n.padding(all));
    builder(c, "padding_all", text, |n| n.padding_all(12.0));
    builder(c, "padding_start", text, |n| n.padding_start(12.0));
    builder(c, "padding_end", text, |n| n.padding_end(12.0));
    builder(c, "margin", view, move |n| n.margin(all));
    builder(c, "margin_start", view, |n| n.margin_start(12.0));
    builder(c, "margin_end", view, |n| n.margin_end(12.0));
    builder(c, "gap", row, |n| n.gap(12.0));
    builder(c, "width", view, |n| n.width(50.0));
    builder(c, "width_pct", view, |n| n.width_pct(50.0));
    builder(c, "height", view, |n| n.height(50.0));
    builder(c, "height_pct", view, |n| n.height_pct(50.0));
    builder(c, "min_width", |cx| cx.view(|_| {}).width(10.0), |n| n.min_width(50.0));
    builder(c, "min_height", view, |n| n.min_height(50.0));
    builder(c, "max_width", text, |n| n.max_width(50.0));
    builder(c, "max_height", text, |n| n.max_height(10.0));
    builder(c, "aspect_ratio", |cx| cx.view(|_| {}).width(100.0), |n| n.aspect_ratio(2.0));
    builder(c, "flex_grow", view, |n| n.flex_grow(1.0));
    inside_row(c, "flex_shrink", 200.0, |n| n.flex_shrink(0.0));
    inside_row(c, "align_self", 50.0, |n| n.align_self(Align::End));
    builder(c, "flex_wrap", crowd, |n| n.flex_wrap(true));
    builder(c, "wrap", crowd, |n| n.wrap());
    builder(c, "fluid_font", text, |n| n.fluid_font(20.0, 10.0, 60.0));
    builder(c, "fluid_padding", text, |n| n.fluid_padding(4.0, 5.0, 40.0));
    builder(c, "fluid_gap", row, |n| n.fluid_gap(4.0, 5.0, 40.0));
    builder(c, "align_items", row, |n| n.align_items(Align::End));
    builder(c, "justify_content", row, |n| n.justify_content(Justify::End));
    builder(c, "layout", view, |n| n.layout(LayoutStyle { height: Dimension::Px(70.0), never_wraps: true, ..LayoutStyle::default() }));
    on_screen(c, "ignore_safe_area", |n| n.ignore_safe_area());
    on_screen(c, "avoid_keyboard", |n| n.avoid_keyboard(KeyboardBehavior::PadBottom));
    builder(
        c,
        "min_lines",
        |cx| {
            let text = cx.create_signal(String::new());
            cx.rich_text_input(text)
        },
        |n| n.min_lines(6),
    );

    // Responsive rules.
    let tall = |style: ResponsiveStyle| style.height(77.0);
    builder(c, "responsive_rule", view, move |n| {
        n.responsive_rule(ResponsiveCondition::SizeClass(SizeClass::Compact), tall)
    });
    builder(c, "on_compact_narrow", view, move |n| n.on_compact_narrow(tall));
    builder(c, "on_compact", view, move |n| n.on_compact(tall));
    builder(c, "on_medium", view, move |n| n.on_medium(tall));
    builder(c, "on_expanded", view, move |n| n.on_expanded(tall));
    builder(c, "on_landscape", view, move |n| n.on_landscape(tall));
    builder(c, "on_portrait", view, move |n| n.on_portrait(tall));

    // Text.
    builder(c, "font_size", text, |n| n.font_size(30.0));
    builder(c, "font_weight", text, |n| n.font_weight(700));
    builder(c, "font_family", text, |n| n.font_family("Inter"));
    builder(c, "line_height", text, |n| n.line_height(2.0));
    builder(c, "letter_spacing", text, |n| n.letter_spacing(0.2));
    builder(c, "text_align", text, |n| n.text_align(TextAlign::Center));
    builder(c, "max_lines", text, |n| n.max_lines(1));
    builder(c, "text_color", text, |n| n.text_color(0xff00_00ff));
    builder(c, "placeholder", field, |n| n.placeholder("Name"));
    builder(c, "return_key_type", field, |n| n.return_key_type(ReturnKeyType::Search));
    builder(c, "keyboard", field, |n| n.keyboard(Keyboard::Email));
    builder(c, "private", field, |n| n.private());
    builder(c, "content_type", field, |n| n.content_type(TextContent::OneTimeCode));
    builder(c, "capitals", field, |n| n.capitals(Capitals::All));
    builder(c, "autocorrect", field, |n| n.autocorrect(false));

    // Looks.
    builder(c, "background", view, |n| n.background(0xff00_00ff));
    builder(c, "corner_radius", view, |n| n.corner_radius(8.0));
    builder(c, "border", view, |n| n.border(1.0, 0xff00_00ff));
    builder(c, "shadow", view, |n| n.shadow(Shadow::new(0x0000_0040, 2.0, 6.0)));
    builder(c, "gradient", view, |n| n.gradient(Gradient::linear(0.0, [1, 2])));
    builder(c, "corners", view, |n| n.corners(Corners::TOP_LEFT));
    builder(c, "hidden", view, |n| n.hidden(true));
    builder(c, "opacity", view, |n| n.opacity(0.5));
    builder(c, "transform", view, |n| n.transform(Transform { translate_x: 5.0, ..Transform::IDENTITY }));
    builder(c, "transition", |cx| cx.view(|_| {}).opacity(0.5), |n| n.transition(TransitionSpec::ease(200)));
    builder(c, "content_mode", image, |n| n.content_mode(ContentMode::Contain));
    builder(c, "placeholder_color", image, |n| n.placeholder_color(0xeeee_eeffu32));
    builder(c, "fallback_asset", image, |n| n.fallback_asset("broken"));

    // Assistive technology and tests.
    builder(c, "a11y_label", view, |n| n.a11y_label("Label"));
    builder(c, "a11y_role", view, |n| n.a11y_role(A11yRole::Button));
    builder(c, "a11y_state", view, |n| n.a11y_state(A11yState::checked(true)));
    builder(c, "a11y_tree", view, |n| n.a11y_tree(A11yTree::Group));
    builder(c, "a11y_group", view, |n| n.a11y_group());
    builder(c, "a11y_modal", view, |n| n.a11y_modal());
    builder(c, "a11y_hidden", view, |n| n.a11y_hidden(true));
    builder(c, "a11y_hint", view, |n| n.a11y_hint("Hint"));
    builder(c, "test_id", view, |n| n.test_id("id"));
    builder(c, "semantics", view, |n| n.semantics(SemanticsNode::new(SemanticsRole::Button).disabled(true)));

    // Controls.
    builder(c, "step", slider, |n| n.step(0.5));
    builder(c, "control_enabled", slider, |n| n.control_enabled(false));
    builder(c, "control_colors", slider, |n| n.control_colors(1, 2, 3));

    // What a user does, and what the app does about it.
    builder(c, "on_tap", view, |n| n.on_tap(|| hear("tap")));
    builder(c, "on_event", view, |n| n.on_event(EventKind::Tap, |_| hear("event")));
    builder(c, "on_text_changed", field, |n| n.on_text_changed(hear));
    builder(c, "on_focus_changed", field, |n| n.on_focus_changed(|focus| hear(format!("focus {focus}"))));
    builder(c, "on_value_changed", slider, |n| n.on_value_changed(|value| hear(format!("value {value}"))));
    builder(c, "on_submit", field, |n| n.on_submit(|| hear("submit")));
    builder(c, "on_long_press", view, |n| n.on_long_press(|| hear("long press")));
    builder(c, "on_swipe", view, |n| n.on_swipe(|_| hear("swipe")));
    let asks: Base = |cx| {
        let open = cx.create_signal(true);
        cx.overlay(open, true, |_| {})
    };
    builder(c, "requires_answer", asks, |n| n.requires_answer());
    builder(c, "on_pan", view, |n| n.on_pan(|_| hear("pan")));
    builder(c, "on_navigation", web, |n| n.on_navigation(|event| hear(event.url)));
    let scroller: Base = |cx| cx.scroll_view(ScrollAxis::Vertical, |_| {});
    builder(c, "on_refresh", scroller, |n| n.on_refresh(|| hear("refresh")));
    builder(c, "inert", |cx| cx.view(|_| {}).on_tap(|| hear("tap")), |n| n.inert(true));
    builder(c, "haptic", view, |n| n.haptic(HapticStyle::Light));
    builder(c, "on_appear", view, |n| n.on_appear(|| hear("appeared")));
    builder(c, "on_dispose", view, |n| n.on_dispose(|| hear("disposed")));
    builder(c, "with_native_view", view, |n| n.with_native_view(|_| hear("native view")));
    builder(c, "reactive", view, |n| n.reactive(|patch| patch.set_opacity(0.5)));
    c.insert(
        "NodeBuilder::refreshing".into(),
        Box::new(|cx, on, _| {
            let busy = cx.create_signal(true);
            cx.screen(|cx| {
                let scroller = cx.scroll_view(ScrollAxis::Vertical, |_| {});
                let _ = if on { scroller.refreshing(busy) } else { scroller };
            });
        }),
    );
    builder(c, "gesture_ownership", |cx| cx.platform_view("map"), |n| n.gesture_ownership(GestureOwnership::HostFirst));

    builder(c, "tag", view, |n| n.tag("tag"));
    builder(c, "entrance_stagger", view, |n| n.entrance_stagger(1, 40));
    builder(c, "template_id", list, |n| n.template_id(4));
    builder(c, "spring", view, |n| n.spring(SpringSpec::snappy()));

    // Changes to a node that is on screen already.
    let fluid = Some(FluidValue::new(20.0, 10.0, 60.0));
    patch(c, "set_text", text, |p| p.set_text("Other"));
    patch(c, "set_image", image, |p| p.set_image(ImageSource::Asset("b".into()), ContentMode::Fill));
    patch(c, "set_text_style", text, |p| p.set_text_style(ResolvedTextStyle { weight: 700, ..ResolvedTextStyle::default() }));
    patch(c, "set_platform_params", |cx| cx.platform_view("map"), |p| p.set_platform_params("{}"));
    patch(c, "set_a11y_label", view, |p| p.set_a11y_label("Label"));
    patch(c, "set_a11y_disabled", view, |p| p.set_a11y_disabled(true));
    patch(c, "set_a11y_state", view, |p| p.set_a11y_state(A11yState::selected(true)));
    patch(c, "set_a11y_tree", view, |p| p.set_a11y_tree(A11yTree::Group));
    patch(c, "set_a11y_hidden", view, |p| p.set_a11y_hidden(true));
    patch(c, "set_control_value", |cx| cx.spinner(), |p| p.set_control_value(1.0));
    patch(c, "set_control_enabled", slider, |p| p.set_control_enabled(false));
    patch(c, "set_control_colors", slider, |p| p.set_control_colors(1, 2, 3));
    patch(c, "set_progress", |cx| cx.progress_bar(ProgressValue::Determinate(0.1)), |p| {
        p.set_progress(ProgressValue::Determinate(0.9));
    });
    patch(c, "set_web_view", web, |p| p.set_web_view(web_config("https://example.com/b")));
    patch(c, "set_refreshing", scroller, |p| p.set_refreshing(true));
    patch(c, "set_font_size", text, |p| p.set_font_size(30.0));
    patch(c, "set_max_lines", text, |p| p.set_max_lines(1));
    patch(c, "set_fluid_font_size", text, move |p| p.set_fluid_font_size(fluid));
    patch(c, "set_fluid_padding", text, move |p| p.set_fluid_padding(fluid));
    patch(c, "set_fluid_gap", row, move |p| p.set_fluid_gap(fluid));
    patch(c, "set_width_pct", view, |p| p.set_width_pct(Some(50.0)));
    patch(c, "set_height_pct", view, |p| p.set_height_pct(Some(50.0)));
    patch(c, "set_min_width", |cx| cx.view(|_| {}).width(10.0), |p| p.set_min_width(50.0));
    patch(c, "set_max_width", text, |p| p.set_max_width(50.0));
    patch(c, "set_padding", text, |p| p.set_padding(Insets::all(20.0)));
    patch(c, "set_min_height", view, |p| p.set_min_height(50.0));
    patch(c, "set_max_height", text, |p| p.set_max_height(10.0));
    patch(c, "set_aspect_ratio", |cx| cx.view(|_| {}).width(100.0), |p| p.set_aspect_ratio(Some(2.0)));
    patch(c, "set_text_color", text, |p| p.set_text_color(0xff00_00ff));
    patch(c, "set_background_color", view, |p| p.set_background_color(0xff00_00ff));
    patch(c, "set_background", view, |p| p.set_background(BackgroundStyle { border_width: 1.0, ..BackgroundStyle::default() }));
    patch(c, "set_shadow", view, |p| p.set_shadow(Shadow::new(0x0000_0040, 2.0, 6.0)));
    patch(c, "set_gradient", view, |p| p.set_gradient(Some(Gradient::linear(0.0, [1, 2]))));
    patch(c, "set_corners", view, |p| p.set_corners(Corners::TOP_LEFT));
    patch(c, "set_hidden", view, |p| p.set_hidden(true));
    patch(c, "set_inert", |cx| cx.view(|_| {}).on_tap(|| hear("tap")), |p| p.set_inert(true));
    patch(c, "set_opacity", view, |p| p.set_opacity(0.5));
    patch(c, "set_layout", view, |p| p.set_layout(LayoutStyle { height: Dimension::Px(70.0), ..LayoutStyle::default() }));
    patch(c, "set_lazy_item_count", list, |p| p.set_lazy_item_count(9));

    // What a rule may override.
    responsive(c, "container", row, |s| s.container(ContainerKind::VStack));
    responsive(c, "padding", text, |s| s.padding(Insets::all(9.0)));
    responsive(c, "padding_all", text, |s| s.padding_all(9.0));
    responsive(c, "gap", row, |s| s.gap(9.0));
    responsive(c, "width", view, |s| s.width(50.0));
    responsive(c, "height", view, |s| s.height(50.0));
    responsive(c, "width_pct", view, |s| s.width_pct(50.0));
    responsive(c, "height_pct", view, |s| s.height_pct(50.0));
    responsive(c, "min_width", |cx| cx.view(|_| {}).width(10.0), |s| s.min_width(50.0));
    responsive(c, "max_width", text, |s| s.max_width(50.0));
    responsive(c, "min_height", view, |s| s.min_height(50.0));
    responsive(c, "max_height", text, |s| s.max_height(10.0));
    responsive(c, "aspect_ratio", |cx| cx.view(|_| {}).width(100.0), |s| s.aspect_ratio(2.0));
    responsive(c, "flex_grow", view, |s| s.flex_grow(1.0));
    responsive(c, "flex_shrink", |cx| cx.view(|_| {}).height(2000.0), |s| s.flex_shrink(0.0));
    responsive(c, "wrap", crowd, |s| s.wrap(true));
    responsive(c, "align_items", row, |s| s.align_items(Align::End));
    responsive(c, "align_self", row, |s| s.align_self(Align::End));
    responsive(c, "justify_content", row, |s| s.justify_content(Justify::End));
    responsive(c, "font_size", text, |s| s.font_size(30.0));
    responsive(c, "fluid_font", text, |s| s.fluid_font(20.0, 10.0, 60.0));
    responsive(c, "fluid_padding", text, |s| s.fluid_padding(4.0, 5.0, 40.0));
    responsive(c, "fluid_gap", row, |s| s.fluid_gap(4.0, 5.0, 40.0));
    responsive(c, "hidden", view, |s| s.hidden(true));
    cases
}

/// Three boxes in a row with room for two.
fn crowd<'a>(cx: &'a mut UiContext<'_>) -> NodeBuilder<'a> {
    cx.hstack(|cx| {
        for _ in 0..3 {
            cx.view(|_| {}).width(150.0).height(20.0);
        }
    })
    .width(300.0)
}

/// Every public method of `type_name`, as the source has them.
fn methods(source: &str, header: &str, type_name: &str) -> BTreeSet<String> {
    let start = source.find(header).unwrap_or_else(|| panic!("no `{header}`"));
    let body = &source[start..];
    let body = &body[..body.find("\n}").expect("it ends")];
    let names = body.lines().filter_map(|line| {
        let rest = line.strip_prefix("    pub fn ").or_else(|| line.strip_prefix("    pub const fn "))?;
        let end = rest.find(|c: char| !c.is_alphanumeric() && c != '_')?;
        Some(format!("{type_name}::{}", &rest[..end]))
    });
    names.collect()
}

#[test]
fn every_builder_patch_and_rule_reaches_a_host() {
    let cases = cases();
    let mut known: BTreeSet<String> = cases.keys().cloned().collect();
    known.extend(NOT_A_CHANGE.iter().map(|name| (*name).to_owned()));
    let mut real = methods(RUNTIME, "impl<'a> NodeBuilder<'a> {", "NodeBuilder");
    real.extend(methods(NODE, "impl<'a> NodePatch<'a> {", "NodePatch"));
    real.extend(methods(NODE, "impl ResponsiveStyle {", "ResponsiveStyle"));
    assert!(real.len() > 150, "the source reads differently now: {} methods", real.len());
    let missing: Vec<_> = real.difference(&known).collect();
    assert!(missing.is_empty(), "add a case that shows what a host gets from {missing:?}");
    let gone: Vec<_> = known.difference(&real).collect();
    assert!(gone.is_empty(), "these are no longer there: {gone:?}");

    let mut wrong = Vec::new();
    for (name, scene) in &cases {
        let (without, with) = (watch(scene, false), watch(scene, true));
        let works = without.given != with.given;
        let dead = DEAD.iter().find(|(dead, _)| dead == name);
        let read = READ_OFF_THE_NODE.iter().find(|(read, _)| read == name);
        match (works, dead, read) {
            (true, None, None) => {}
            (true, Some(_), _) => wrong.push(format!("{name} works now: take it off DEAD")),
            (true, None, Some(_)) => wrong.push(format!("{name} reaches a host by itself now: take it off READ_OFF_THE_NODE")),
            (false, Some((_, why)), _) => {
                let method = name.split("::").nth(1).unwrap();
                let source = if name.starts_with("NodePatch") { NODE } else { RUNTIME };
                let before = &source[..source.find(&format!("pub fn {method}(")).unwrap_or(0)];
                let marked = before.lines().last().or(Some("")).into_iter().chain(before.lines().rev().take(2)).any(|l| l.contains("#[deprecated"));
                if *why == "deprecated" && !marked {
                    wrong.push(format!("{name} does nothing and no longer says so"));
                }
            }
            (false, None, Some((_, readers))) => {
                if without.nodes == with.nodes {
                    wrong.push(format!("{name} does not even change the node"));
                }
                for (file, line) in *readers {
                    let path = format!("{}/tests/{file}", env!("CARGO_MANIFEST_DIR"));
                    if !std::fs::read_to_string(&path).unwrap().contains(line) {
                        wrong.push(format!("{file} no longer has `{line}`: does anything read {name}?"));
                    }
                }
            }
            (false, None, None) => wrong.push(format!("{name} does nothing: no host is given anything different")),
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

/// The fields of two values that differ. Naming a type's fields without `..` stops compiling when it
/// gets another one, which then needs a line in the test below.
macro_rules! differing {
    ($type:ident { $($field:ident),* $(,)? }, $a:expr, $b:expr) => {{
        let ($type { $($field: _),* }, a, b) = ($a, $a, $b);
        [$((stringify!($field), a.$field != b.$field)),*].into_iter().filter(|f| f.1).map(|f| f.0).collect::<Vec<_>>()
    }};
}

fn node_fields(a: &UiNode, b: &UiNode) -> Vec<&'static str> {
    differing!(
        UiNode {
            id, kind, tag, motion_site, parent, children, text, placeholder, image, placeholder_color, fallback_asset,
            return_key_type, refreshing, is_overlay, overlay_dismiss_on_backdrop, transform,
            entrance_stagger, progress, control, spring, haptic, transition, a11y_label, a11y_role,
            a11y_hint, a11y_disabled, a11y_state, a11y_tree, test_id, text_style, is_secret, is_private, background, surface, visibility, inert,
            layout, responsive_rules, frame, content_size, lazy_item_count, lazy_template_id, web_view, platform_slot,
            platform_params, platform_gestures, min_lines, event_handlers,
        },
        a,
        b
    )
}

fn layout_fields(a: &LayoutStyle, b: &LayoutStyle) -> Vec<&'static str> {
    differing!(
        LayoutStyle {
            container, padding, padding_logical, margin, margin_logical, gap, width, height, width_pct, height_pct,
            min_width, min_height, max_width, max_height, aspect_ratio, fluid_font_size, fluid_padding, fluid_gap,
            flex_grow, flex_shrink, flex_wrap, never_wraps, align_items, align_self, justify_content, ignore_safe_area,
            avoid_keyboard, scroll_axis,
        },
        a,
        b
    )
}

/// Each field of a node is written by some call that works. A field that only dead calls write is one
/// nothing reads.
#[test]
fn every_field_of_a_node_is_behind_something_that_works() {
    let mut written = BTreeSet::new();
    for (name, scene) in &cases() {
        if DEAD.iter().any(|(dead, _)| dead == name) {
            continue;
        }
        let (without, with) = (watch(scene, false), watch(scene, true));
        for (a, b) in without.nodes.iter().zip(&with.nodes) {
            written.extend(node_fields(a, b).into_iter().map(|field| format!("UiNode::{field}")));
            written.extend(layout_fields(&a.layout, &b.layout).into_iter().map(|field| format!("LayoutStyle::{field}")));
        }
    }
    // Set by the constructor of a kind of node, by the arena or by layout, not by a builder.
    let constructed = [
        "UiNode::id", "UiNode::kind", "UiNode::parent", "UiNode::children", "UiNode::platform_slot",
        "UiNode::is_overlay", "UiNode::overlay_dismiss_on_backdrop", "UiNode::content_size",
        "LayoutStyle::container", "LayoutStyle::scroll_axis",
        // Tells content that a rebuild brings back from content that is new (`exit.rs`).
        "UiNode::motion_site",
        // Follows from a `font_family` that masks a field, and is for the tools that read a node, not for a host.
        "UiNode::is_secret",
    ];
    let dead = [
        "UiNode::spring", "UiNode::fallback_asset",
        "UiNode::lazy_template_id", "UiNode::lazy_item_count",
    ];
    let mut unread: Vec<String> = Vec::new();
    for (struct_name, header) in [("UiNode", "pub struct UiNode {"), ("LayoutStyle", "pub struct LayoutStyle {")] {
        let body = &NODE[NODE.find(header).unwrap()..];
        let body = &body[..body.find("\n}").unwrap()];
        for line in body.lines() {
            let Some(name) = line.strip_prefix("    pub ").and_then(|rest| rest.split(':').next()) else { continue };
            let field = format!("{struct_name}::{name}");
            if !written.contains(&field) && !constructed.contains(&field.as_str()) {
                unread.push(field);
            }
        }
    }
    unread.sort_unstable();
    let mut expected: Vec<String> = dead.iter().map(|field| (*field).to_owned()).collect();
    expected.sort_unstable();
    assert_eq!(unread, expected, "left: fields that nothing which works writes; right: those known to be dead");
}

/// A rebuild (a theme switch, a reset) keeps the views that are there when the tree is the same, and
/// sends only what changed. What it does not compare stays as it was: the call is made, and nothing
/// happens until the app is restarted.
#[test]
fn a_rebuild_that_keeps_the_views_still_changes_them() {
    let build = |scene: &Scene, on| {
        let mut rt = Runtime::with_viewport(viewport(390.0, 800.0));
        let flag = rt.create_signal(false);
        rt.build(|cx| scene(cx, on, flag));
        rt
    };
    let mounted = |seen: Seen| seen.given.into_iter().filter(|line| line.starts_with("mounted")).collect::<Vec<_>>();
    let mut stale = Vec::new();
    for (name, scene) in cases().iter().filter(|(name, _)| !name.starts_with("NodePatch")) {
        if mounted(watch(scene, false)) == mounted(watch(scene, true)) || name == "NodeBuilder::transition" {
            // Nothing to see at first, or part of the next op that moves the view.
            continue;
        }
        let mut layout = LayoutEngine::new();
        let mut settle = |rt: &mut Runtime| {
            let mut ops = rt.flush_mutations();
            if rt.is_layout_dirty() {
                ops.extend(layout.compute(rt, &mut MockTextMeasurer::new()));
            }
            ops.len()
        };
        let mut old = build(scene, false);
        settle(&mut old);
        HEARD.with(|heard| heard.borrow_mut().clear());
        let mut fresh = build(scene, true);
        // Trees that differ are taken down and mounted anew, which the test above covers.
        if fresh.adopt_mounted_from(&old) && settle(&mut fresh) == 0 && HEARD.with(|heard| heard.borrow().is_empty()) {
            stale.push(name.clone());
        }
    }
    let _ = drain_requests();
    assert!(stale.is_empty(), "a rebuild does not carry over a change of {stale:#?}");
}
