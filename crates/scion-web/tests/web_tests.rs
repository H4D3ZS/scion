use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::process::{Command, Output};

use scion_core::{
    A11yRole, A11yState, Bloc, ContentMode, ControlStyle, Effect, EventKind, EventPayload, FontWeight, GestureOwnership,
    HapticStyle, ImageSource, MutationOp, NodeId, ProgressValue, ReturnKeyType, Runtime, ScrollAxis,
    TransitionSpec, WebViewConfig, WebViewPolicy, WidgetKind, node_id_from_u64, node_id_to_u64,
};
use scion_wasm_abi::HostAction;
use scion_web::{WebBridge, WebDevicePreset, generate_web_loader_js, generate_web_shell_html};
use serde_json::{Value, json};

#[derive(Clone, Debug, Default)]
struct CounterState {
    value: i32,
}

#[derive(Clone, Debug)]
enum CounterEvent {
    IncDelayed,
    IncNow,
}

struct CounterBloc;

impl Bloc for CounterBloc {
    type State = CounterState;
    type Event = CounterEvent;

    fn reduce(state: &mut Self::State, event: Self::Event) -> Effect<Self::Event> {
        match event {
            CounterEvent::IncDelayed => Effect::delay(250, CounterEvent::IncNow),
            CounterEvent::IncNow => {
                state.value += 1;
                Effect::none()
            }
        }
    }
}

#[test]
fn web_bridge_drives_mcp_compatible_tools_and_device_presets() {
    let mut bridge = WebBridge::new(WebDevicePreset::Phone375x812, false, |rt: &mut Runtime| {
        let store = rt.create_debug_store::<CounterBloc>(CounterState::default());
        let val = rt.enter(|| store.select(|s| s.value));
        let input_sig = rt.create_signal(String::new());
        rt.build(|cx| {
            cx.screen(|cx| {
                cx.reactive_text(move || format!("Value: {}", val.get()))
                    .tag("counter_text");
                cx.button("Delay +1")
                    .tag("inc_btn")
                    .a11y_label("Increment delayed")
                    .a11y_role(A11yRole::Button)
                    .min_height(48.0)
                    .on_tap(move || store.dispatch(CounterEvent::IncDelayed));
                cx.text_input(input_sig)
                    .tag("note_input")
                    .a11y_label("Note")
                    .min_height(48.0);
            });
        });
    });

    assert!(!bridge.take_mutation_ops().is_empty());

    // 1. inspect_tree
    let tree_resp: Value =
        serde_json::from_str(&bridge.handle_command_json(r#"{"tool":"inspect_tree"}"#)).unwrap();
    assert_eq!(tree_resp["ok"], true);
    assert_eq!(tree_resp["tree"]["viewport"]["width"], 375.0);

    // 2. tap_node + advance_clock(250) updates BLoC Store deterministically
    let tap = bridge.handle_tool("tap_node", &json!({ "tag": "inc_btn" }));
    assert_eq!(tap["dispatched"], true);
    let adv = bridge.handle_tool("advance_clock", &json!({ "ms": 250 }));
    assert_eq!(adv["now_ms"], 250);
    let nodes = adv["tree"]["nodes"].as_array().unwrap();
    let label = nodes
        .iter()
        .find(|n| n["tag"] == "counter_text")
        .and_then(|n| n["text"].as_str())
        .unwrap();
    assert_eq!(label, "Value: 1");

    // 3. type_text updates TextInput
    let typed = bridge.handle_tool("type_text", &json!({ "tag": "note_input", "text": "hello" }));
    assert_eq!(typed["dispatched"], true);

    // 4. get_stores reports registered BLoC store
    let stores = bridge.handle_tool("get_stores", &json!({}));
    assert_eq!(stores["ok"], true);
    assert_eq!(stores["store_count"], 1);

    // 5. set_viewport switches to tablet preset + dark mode
    let resized = bridge.handle_tool(
        "set_viewport",
        &json!({ "preset": "834x1194", "dark_mode": true }),
    );
    assert_eq!(resized["viewport"]["width"], 834.0);
    assert_eq!(resized["viewport"]["dark_mode"], true);
}

#[test]
fn web_shell_html_and_js_loader_contain_presets_dom_mounter_and_agent_bridge() {
    let html = generate_web_shell_html("Hello Lippie", "hello_lippie_wasm.wasm", "scion-loader.js");
    for needle in [
        "Hello Lippie",
        "375x812",
        "393x852",
        "834x1194",
        "theme-toggle",
        "scion-root",
        "scion-loader.js",
    ] {
        assert!(html.contains(needle), "HTML shell missing {needle}");
    }

    // Dev bundle: the browser agent bridge is present.
    let js = generate_web_loader_js("hello_lippie_wasm.wasm", true);
    for needle in [
        "scion_host",
        "host_measure_text",
        "host_emit_effect",
        "host_log",
        "scion_init",
        "scion_dispatch_event",
        "scion_advance_clock",
        "scion_on_viewport",
        "window.scionAgent",
        "inspect_tree",
        "get_stores",
        "tap_node",
        "type_text",
        "advance_clock",
        "scion_probe_tick",
        "scionAcceptance",
    ] {
        assert!(js.contains(needle), "JS loader missing {needle}");
    }

    // Release bundle: zero inspection / synthetic-input hooks ship.
    let release_js = generate_web_loader_js("hello_lippie_wasm.wasm", false);
    for forbidden in [
        "window.scionAgent",
        "inspect_tree",
        "scion_store_summary",
        "get_stores",
        "scion_probe",
        "scionAcceptance",
        "SCION-ACCEPT",
    ] {
        assert!(
            !release_js.contains(forbidden),
            "release JS loader must not ship agent hook '{forbidden}'"
        );
    }
    // The core runtime (mounting, host imports) must still be present in release.
    assert!(release_js.contains("scion_init"));
    assert!(release_js.contains("host_measure_text"));
}

/// Runs `node`, or says on the real stderr that the test was skipped: libtest hides what a passing
/// test prints through `eprintln!`.
fn run_node(command: &mut Command) -> Option<Output> {
    match command.output() {
        Ok(out) => Some(out),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            let test = std::thread::current()
                .name()
                .unwrap_or("a loader test")
                .to_owned();
            let _ = writeln!(std::io::stderr(), "skipped: {test}: node is not installed");
            None
        }
        Err(err) => panic!("could not run node: {err}"),
    }
}

/// Runs `script` and returns the JSON it prints, or `None` without Node.
fn node_json(script: &str) -> Option<Value> {
    let out = run_node(Command::new("node").args(["-e", script]))?;
    Some(serde_json::from_slice(&out.stdout).unwrap_or_else(|_| {
        panic!(
            "the loader code failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        )
    }))
}

/// The part of `js` from `start` up to and including `end`.
fn section<'a>(js: &'a str, start: &str, end: &str) -> &'a str {
    let from = js
        .find(start)
        .unwrap_or_else(|| panic!("the loader has no {start}"));
    let len = js[from..]
        .find(end)
        .unwrap_or_else(|| panic!("the loader has no end of {start}"));
    &js[from..from + len + end.len()]
}

fn decoder_js(js: &str) -> &str {
    section(js, "function decodeMutationOps(", "\n}\n")
}

/// The generated loader has to actually parse. A syntax error in a `format!`-built script would
/// otherwise only surface in a browser console, long after the build reported success.
#[test]
fn the_generated_loader_is_valid_javascript() {
    let js = generate_web_loader_js("app.wasm", true);
    let dir = std::env::temp_dir().join(format!("scion-loader-check-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("scion-loader.mjs");
    std::fs::write(&path, &js).expect("write loader");

    let checked = run_node(Command::new("node").arg("--check").arg(&path));
    let _ = std::fs::remove_dir_all(&dir);
    // Without Node the structural assertions below still run.
    if let Some(out) = checked {
        assert!(
            out.status.success(),
            "node --check rejected the generated loader:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    // Braces survived `format!` escaping: a mangled template would leave stray `{{`.
    assert!(!js.contains("{{"), "unescaped format braces leaked into the loader");
    assert!(!js.contains("}}"), "unescaped format braces leaked into the loader");
}

fn node(n: u64) -> NodeId {
    node_id_from_u64((1 << 32) | n)
}

/// One of every op, and both states of every optional field. No sampled float is a whole number,
/// because JavaScript prints `1.0` as `1`.
fn sample_ops() -> Vec<MutationOp> {
    let id = node(1);
    let policy = WebViewPolicy::new(["example.com", "*.example.org"])
        .and_then(|policy| policy.with_callback("myapp://done"))
        .expect("a valid policy");
    let web = WebViewConfig::new("https://example.com/pay", policy).expect("a valid page");
    let spring = TransitionSpec {
        duration_ms: 300,
        spring_damping: Some(0.75),
        spring_response: Some(0.25),
    };
    let frame = |transition| MutationOp::SetFrame {
        id,
        x: 1.5,
        y: -2.5,
        width: 100.5,
        height: 40.25,
        transition,
    };
    let visibility = |hidden, transition| MutationOp::SetVisibility {
        id,
        hidden,
        opacity: 0.5,
        transition,
    };
    let text_style = |font_family| MutationOp::SetTextStyle {
        id,
        font_size: 17.5,
        weight: 600,
        color_rgba: 0xFF00_80FF,
        font_family,
    };
    let image = |source, content_mode| MutationOp::SetImage {
        id,
        source,
        content_mode,
    };
    let a11y = |label, hint, disabled, test_id| MutationOp::SetAccessibility {
        id,
        label,
        role: A11yRole::Header,
        hint,
        disabled,
        test_id,
    };
    let route = |title| MutationOp::PushRoute {
        route_id: "/home".into(),
        title,
        animated: true,
    };
    vec![
        MutationOp::CreateView {
            id,
            kind: WidgetKind::PlatformView,
        },
        MutationOp::DestroyView { id },
        MutationOp::AttachChild {
            parent: id,
            child: node(2),
            index: 3,
        },
        MutationOp::DetachChild {
            parent: id,
            child: node(2),
        },
        frame(None),
        frame(Some(TransitionSpec::ease(200))),
        frame(Some(spring)),
        MutationOp::SetContentSize {
            id,
            width: 320.5,
            height: 900.25,
        },
        MutationOp::SetText {
            id,
            text: "h\u{e9}llo".into(),
        },
        text_style(None),
        text_style(Some("Inter".into())),
        MutationOp::SetBackground {
            id,
            color_rgba: 0x1122_33FF,
            corner_radius: 8.5,
            border_width: 1.5,
            border_rgba: 0x4455_66FF,
        },
        visibility(true, None),
        visibility(false, Some(spring)),
        MutationOp::BindEvent {
            id,
            event: EventKind::Navigation,
            handler_id: (1 << 40) | 7,
        },
        image(ImageSource::Bytes(vec![1, 2, 3]), ContentMode::Cover),
        image(ImageSource::Asset("logo.png".into()), ContentMode::Contain),
        image(
            ImageSource::Url("https://example.com/a.png".into()),
            ContentMode::Fill,
        ),
        a11y(None, None, false, None),
        a11y(Some("Title".into()), None, true, None),
        a11y(None, Some("Opens".into()), false, None),
        a11y(None, None, false, Some("title".into())),
        a11y(
            Some("Title".into()),
            Some("Opens".into()),
            true,
            Some("title".into()),
        ),
        MutationOp::BindListTemplate {
            id,
            template_id: 4,
            item_count: 500,
        },
        MutationOp::UpdateListItem {
            id,
            template_id: 4,
            slot_index: 5,
            item_index: 6,
        },
        route(None),
        route(Some("Home".into())),
        MutationOp::PopRoute { animated: true },
        MutationOp::PresentSheet {
            sheet_id: "empty".into(),
            detents: vec![],
            animated: false,
        },
        MutationOp::PresentSheet {
            sheet_id: "pay".into(),
            detents: vec![0.5, 0.875],
            animated: true,
        },
        MutationOp::DismissSheet { animated: true },
        MutationOp::RegisterFont {
            family: "Inter".into(),
            weight: FontWeight::Bold,
            bytes: vec![9, 8],
        },
        MutationOp::SetImagePlaceholder {
            id,
            color_rgba: 0xCCCC_CCFF,
        },
        MutationOp::SetFocus { id: None },
        MutationOp::SetFocus { id: Some(id) },
        MutationOp::SetReturnKeyType {
            id,
            kind: ReturnKeyType::Send,
        },
        MutationOp::SetRefreshing {
            id,
            refreshing: true,
        },
        MutationOp::PresentOverlay {
            id,
            dismiss_on_backdrop: true,
        },
        MutationOp::DismissOverlay { id },
        MutationOp::SetTransform {
            id,
            translate_x: 1.5,
            translate_y: 2.5,
            scale_x: 0.5,
            scale_y: 0.25,
            rotation_rad: 0.125,
            opacity: 0.75,
        },
        MutationOp::SetProgress {
            id,
            value: ProgressValue::Indeterminate,
        },
        MutationOp::SetProgress {
            id,
            value: ProgressValue::Determinate(0.5),
        },
        MutationOp::PerformHaptic {
            style: HapticStyle::Warning,
        },
        MutationOp::SetScrollAxis {
            id,
            axis: ScrollAxis::Both,
        },
        MutationOp::LoadWebView { id, config: web },
        MutationOp::BindPlatformView {
            id,
            slot: "map".into(),
            params: r#"{"lat":48.85}"#.into(),
            gestures: GestureOwnership::HostFirst,
        },
        MutationOp::UpdatePlatformView {
            id,
            params: r#"{"lat":51.5}"#.into(),
        },
        MutationOp::RetainGhost { id, ghost: node(3) },
        MutationOp::SetPlaceholder { id, text: "Your name".into() },
        MutationOp::SetTextInsets { id, insets: scion_core::Insets { top: 1.5, bottom: 2.5, left: 3.5, right: 4.5 } },
        MutationOp::SetSurface {
            id,
            surface: Box::new(scion_core::SurfaceStyle {
                shadow: Some(scion_core::Shadow { x: 1.5, ..scion_core::Shadow::new(0x0000_0040, 8.0, 24.0).spread(-2.0) }),
                corners: scion_core::Corners::TOP,
                gradient: Some(scion_core::Gradient::linear(45.0, [0xFF00_00FF, 0x00FF_0080, 0x0000_FFFF])),
            }),
        },
        MutationOp::SetSurface {
            id,
            surface: Box::new(scion_core::SurfaceStyle {
                gradient: Some(scion_core::Gradient::radial(0.25, 0.75, 1.5, [0xFFFF_FFFF, 0x0000_00FF])),
                ..Default::default()
            }),
        },
        MutationOp::SetSurface { id, surface: Box::default() },
        MutationOp::SetControl {
            id,
            control: ControlStyle {
                value: 2.5,
                min: -1.5,
                max: 10.5,
                step: 0.5,
                enabled: true,
                active_rgba: 0x1122_33FF,
                track_rgba: 0x4455_6680,
                thumb_rgba: 0xFFFF_FFFF,
            },
        },
        MutationOp::SetA11yState { id, state: A11yState { selected: Some(true), ..A11yState::checked(false) } },
        MutationOp::SetA11yState { id, state: A11yState::value("3 of 5") },
        MutationOp::SetA11yTree { id, tree: scion_core::A11yTree::Group },
        MutationOp::SetA11yTree { id, tree: scion_core::A11yTree::Modal },
        MutationOp::SetA11yTree { id, tree: scion_core::A11yTree::Hidden },
        MutationOp::AnnounceScreen { id },
    ]
}

/// What the loader must make of `op`. Every variant and every field is spelled out, without `..`
/// or `_`, so that a new one does not compile until the loader's side of it is stated here.
fn decoded(op: &MutationOp) -> Value {
    let id = |id: &NodeId| node_id_to_u64(*id).to_string();
    let transition = |spec: &Option<TransitionSpec>| {
        spec.map(|TransitionSpec { duration_ms, spring_damping, spring_response }| {
            match (spring_damping, spring_response) {
                (None, None) => json!({ "durationMs": duration_ms }),
                (damping, response) => {
                    json!({ "durationMs": duration_ms, "damping": damping, "response": response })
                }
            }
        })
    };
    match op {
        MutationOp::CreateView { id: view, kind } => {
            json!({ "op": "CreateView", "id": id(view), "kind": *kind as u8 })
        }
        MutationOp::DestroyView { id: view } => json!({ "op": "DestroyView", "id": id(view) }),
        MutationOp::AttachChild {
            parent,
            child,
            index,
        } => {
            json!({ "op": "AttachChild", "parent": id(parent), "child": id(child), "index": index })
        }
        MutationOp::DetachChild { parent, child } => {
            json!({ "op": "DetachChild", "parent": id(parent), "child": id(child) })
        }
        MutationOp::SetFrame {
            id: view,
            x,
            y,
            width,
            height,
            transition: spec,
        } => json!({
            "op": "SetFrame", "id": id(view), "x": x, "y": y, "width": width, "height": height,
            "transition": transition(spec),
        }),
        MutationOp::SetContentSize {
            id: view,
            width,
            height,
        } => {
            json!({ "op": "SetContentSize", "id": id(view), "width": width, "height": height })
        }
        MutationOp::SetText { id: view, text } => {
            json!({ "op": "SetText", "id": id(view), "text": text })
        }
        MutationOp::SetTextStyle {
            id: view,
            font_size,
            weight,
            color_rgba,
            font_family,
        } => json!({
            "op": "SetTextStyle", "id": id(view), "fontSize": font_size, "weight": weight,
            "colorRgba": color_rgba, "fontFamily": font_family,
        }),
        MutationOp::SetBackground {
            id: view,
            color_rgba,
            corner_radius,
            border_width,
            border_rgba,
        } => json!({
            "op": "SetBackground", "id": id(view), "colorRgba": color_rgba, "cornerRadius": corner_radius,
            "borderWidth": border_width, "borderRgba": border_rgba,
        }),
        MutationOp::SetVisibility {
            id: view,
            hidden,
            opacity,
            transition: spec,
        } => json!({
            "op": "SetVisibility", "id": id(view), "hidden": hidden, "opacity": opacity,
            "transition": transition(spec),
        }),
        MutationOp::BindEvent {
            id: view,
            event,
            handler_id,
        } => json!({
            "op": "BindEvent", "id": id(view), "event": *event as u8, "handlerId": handler_id.to_string(),
        }),
        MutationOp::SetImage {
            id: view,
            source,
            content_mode,
        } => {
            let (kind, src) = match source {
                ImageSource::Bytes(bytes) => (0, json!(bytes)),
                ImageSource::Asset(name) => (1, json!(name)),
                ImageSource::Url(url) => (2, json!(url)),
            };
            json!({
                "op": "SetImage", "id": id(view), "contentMode": *content_mode as u8, "srcKind": kind, "src": src,
            })
        }
        MutationOp::SetAccessibility {
            id: view,
            label,
            role,
            hint,
            disabled,
            test_id,
        } => json!({
            "op": "SetAccessibility", "id": id(view), "role": *role as u8, "label": label, "hint": hint,
            "disabled": disabled, "testId": test_id,
        }),
        MutationOp::BindListTemplate {
            id: view,
            template_id,
            item_count,
        } => json!({
            "op": "BindListTemplate", "id": id(view), "templateId": template_id, "itemCount": item_count,
        }),
        MutationOp::UpdateListItem {
            id: view,
            template_id,
            slot_index,
            item_index,
        } => json!({
            "op": "UpdateListItem", "id": id(view), "templateId": template_id, "slotIndex": slot_index,
            "itemIndex": item_index,
        }),
        MutationOp::PushRoute {
            route_id,
            title,
            animated,
        } => {
            json!({ "op": "PushRoute", "routeId": route_id, "title": title, "animated": animated })
        }
        MutationOp::PopRoute { animated } => json!({ "op": "PopRoute", "animated": animated }),
        MutationOp::PresentSheet {
            sheet_id,
            detents,
            animated,
        } => {
            json!({ "op": "PresentSheet", "sheetId": sheet_id, "detents": detents, "animated": animated })
        }
        MutationOp::DismissSheet { animated } => {
            json!({ "op": "DismissSheet", "animated": animated })
        }
        MutationOp::RegisterFont {
            family,
            weight,
            bytes,
        } => {
            json!({ "op": "RegisterFont", "family": family, "weight": *weight as u8, "bytes": bytes })
        }
        MutationOp::SetImagePlaceholder {
            id: view,
            color_rgba,
        } => {
            json!({ "op": "SetImagePlaceholder", "id": id(view), "colorRgba": color_rgba })
        }
        MutationOp::SetFocus { id: view } => {
            json!({ "op": "SetFocus", "id": view.as_ref().map(id) })
        }
        MutationOp::SetReturnKeyType { id: view, kind } => {
            json!({ "op": "SetReturnKeyType", "id": id(view), "kind": *kind as u8 })
        }
        MutationOp::SetRefreshing {
            id: view,
            refreshing,
        } => {
            json!({ "op": "SetRefreshing", "id": id(view), "refreshing": refreshing })
        }
        MutationOp::PresentOverlay {
            id: view,
            dismiss_on_backdrop,
        } => {
            json!({ "op": "PresentOverlay", "id": id(view), "dismissOnBackdrop": dismiss_on_backdrop })
        }
        MutationOp::DismissOverlay { id: view } => {
            json!({ "op": "DismissOverlay", "id": id(view) })
        }
        MutationOp::SetTransform {
            id: view,
            translate_x,
            translate_y,
            scale_x,
            scale_y,
            rotation_rad,
            opacity,
        } => json!({
            "op": "SetTransform", "id": id(view), "translateX": translate_x, "translateY": translate_y,
            "scaleX": scale_x, "scaleY": scale_y, "rotationRad": rotation_rad, "opacity": opacity,
        }),
        MutationOp::SetProgress { id: view, value } => {
            let fraction = match value {
                ProgressValue::Determinate(fraction) => Some(fraction),
                ProgressValue::Indeterminate => None,
            };
            json!({ "op": "SetProgress", "id": id(view), "fraction": fraction })
        }
        MutationOp::PerformHaptic { style } => {
            json!({ "op": "PerformHaptic", "style": *style as u8 })
        }
        MutationOp::SetScrollAxis { id: view, axis } => {
            json!({ "op": "SetScrollAxis", "id": id(view), "axis": *axis as u8 })
        }
        MutationOp::LoadWebView { id: view, config } => json!({
            "op": "LoadWebView", "id": id(view), "url": config.url(),
            "allowedHosts": config.policy().allowed_hosts(), "callbacks": config.policy().callbacks(),
        }),
        MutationOp::BindPlatformView {
            id: view,
            slot,
            params,
            gestures,
        } => json!({
            "op": "BindPlatformView", "id": id(view), "slot": slot.name(), "params": params,
            "gestures": *gestures as u8,
        }),
        MutationOp::UpdatePlatformView { id: view, params } => {
            json!({ "op": "UpdatePlatformView", "id": id(view), "params": params })
        }
        MutationOp::RetainGhost { id: view, ghost } => {
            json!({ "op": "RetainGhost", "id": id(view), "ghost": id(ghost) })
        }
        MutationOp::SetPlaceholder { id: view, text } => {
            json!({ "op": "SetPlaceholder", "id": id(view), "text": text })
        }
        MutationOp::SetTextInsets { id: view, insets } => {
            json!({ "op": "SetTextInsets", "id": id(view), "top": insets.top, "bottom": insets.bottom, "left": insets.left, "right": insets.right })
        }
        MutationOp::SetSurface { id: view, surface } => {
            let scion_core::SurfaceStyle { shadow, corners, gradient } = &**surface;
            json!({
                "op": "SetSurface", "id": id(view), "corners": corners.bits(),
                "shadow": shadow.map(|scion_core::Shadow { color_rgba, x, y, blur, spread }| {
                    json!({ "colorRgba": color_rgba, "x": x, "y": y, "blur": blur, "spread": spread })
                }),
                "gradient": gradient.as_ref().map(|scion_core::Gradient { shape, stops }| {
                    let (radial, at) = match *shape {
                        scion_core::GradientShape::Linear { angle_deg } => (false, vec![angle_deg]),
                        scion_core::GradientShape::Radial { x, y, radius } => (true, vec![x, y, radius]),
                    };
                    let stops: Vec<Value> = stops.iter().map(|s| json!([s.color_rgba, s.position])).collect();
                    json!({ "radial": radial, "at": at, "stops": stops })
                }),
            })
        }
        MutationOp::SetControl { id: view, control } => {
            let ControlStyle { value, min, max, step, enabled, active_rgba, track_rgba, thumb_rgba } = control;
            json!({
                "op": "SetControl", "id": id(view), "value": value, "min": min, "max": max, "step": step,
                "enabled": enabled, "activeRgba": active_rgba, "trackRgba": track_rgba, "thumbRgba": thumb_rgba,
            })
        }
        MutationOp::SetA11yState { id: view, state } => {
            json!({ "op": "SetA11yState", "id": id(view), "flags": state.flags(), "value": state.value })
        }
        MutationOp::SetA11yTree { id: view, tree } => {
            json!({ "op": "SetA11yTree", "id": id(view), "tree": tree.code() })
        }
        MutationOp::AnnounceScreen { id: view } => json!({ "op": "AnnounceScreen", "id": id(view) }),
    }
}

/// `value` with every number as a float: `JSON.stringify` writes `1.0` as `1`.
fn as_floats(value: &Value) -> Value {
    match value {
        Value::Number(n) => json!(n.as_f64()),
        Value::Array(items) => items.iter().map(as_floats).collect(),
        Value::Object(fields) => fields.iter().map(|(name, v)| (name.clone(), as_floats(v))).collect(),
        other => other.clone(),
    }
}

/// The op tags `scion-wasm-abi` knows: anything else is refused by name before a field is read.
fn known_op_tags() -> BTreeSet<u8> {
    (0..=u8::MAX)
        .filter(|&tag| {
            let batch = [b"SCOP".as_slice(), &1u32.to_le_bytes(), &[tag]].concat();
            !matches!(
                scion_wasm_abi::decode_mutation_ops(&batch),
                Err(scion_wasm_abi::AbiError::InvalidTag {
                    kind: "MutationOp",
                    ..
                })
            )
        })
        .collect()
}

/// The loader's decoder and the encoder in `scion-wasm-abi` are written by hand in two languages.
/// A field known to one of them only shifts every op after it, so this decodes one batch of every
/// op with the shipped loader code; the decoder itself throws unless it ends on the last byte.
#[test]
fn the_loader_decodes_every_op_the_encoder_writes() {
    let ops = sample_ops();
    let js = generate_web_loader_js("app.wasm", false);
    let decoder = decoder_js(&js);

    // Every op is sampled, and the loader has a case for exactly the ops that exist.
    let known = known_op_tags();
    let sampled: BTreeSet<u8> = ops
        .iter()
        .map(|op| scion_wasm_abi::encode_mutation_ops(std::slice::from_ref(op))[8])
        .collect();
    assert_eq!(sampled, known, "sample_ops() must hold every op");
    let cases: BTreeSet<u8> = decoder
        .lines()
        .filter_map(|line| {
            line.trim()
                .strip_prefix("case ")?
                .split_once(':')?
                .0
                .parse()
                .ok()
        })
        .collect();
    assert_eq!(
        cases, known,
        "the loader's cases differ from the ops of the ABI"
    );

    // Every optional field is sampled with a value; `null` alone would hide what follows its flag.
    let expected: Vec<Value> = ops.iter().map(decoded).collect();
    let mut seen_set: BTreeMap<(String, String), bool> = BTreeMap::new();
    for op in &expected {
        for (field, value) in op.as_object().expect("an object") {
            *seen_set
                .entry((op["op"].to_string(), field.clone()))
                .or_default() |= !value.is_null();
        }
    }
    let unset: Vec<_> = seen_set
        .iter()
        .filter(|(_, set)| !**set)
        .map(|(field, _)| field)
        .collect();
    assert!(unset.is_empty(), "sample_ops() never sets {unset:?}");

    let bytes = scion_wasm_abi::encode_mutation_ops(&ops);
    let script = format!(
        "const decoder = new TextDecoder();\n{decoder}\n\
         const plain = (_, v) => v instanceof Uint8Array ? [...v] : v;\n\
         console.log(JSON.stringify(decodeMutationOps(new Uint8Array({bytes:?})), plain));"
    );
    let Some(actual) = node_json(&script) else {
        return;
    };
    let actual = actual.as_array().expect("an array of ops");
    for (actual, expected) in actual.iter().zip(&expected) {
        assert_eq!(as_floats(actual), as_floats(expected));
    }
    assert_eq!(actual.len(), expected.len());
}

/// Applies `batches` with the shipped mounter to a stub document. Returns, after each batch, every
/// element by node id and the focused node, then the warnings.
fn mount(js: &str, batches: &[Vec<MutationOp>]) -> Option<Value> {
    let batches: Vec<Vec<u8>> = batches
        .iter()
        .map(|ops| scion_wasm_abi::encode_mutation_ops(ops))
        .collect();
    let script = format!(
        r#"const decoder = new TextDecoder();
class El {{
  constructor(tag) {{ Object.assign(this, {{ tagName: tag.toUpperCase(), style: {{ setProperty(k, v) {{ this[k] = v; }} }}, dataset: {{}}, attrs: {{}}, children: [] }}); }}
  setAttribute(name, value) {{ this.attrs[name] = value; }}
  getAttribute(name) {{ return this.attrs[name] ?? null; }}
  removeAttribute(name) {{ delete this.attrs[name]; delete this[name]; }}
  insertBefore(child) {{ this.children.push(child); child.parentNode = this; }}
  prepend(child) {{ this.children.unshift(child); child.parentNode = this; }}
  appendChild(child) {{ this.insertBefore(child); }}
  remove() {{
    if (this.parentNode) {{
      this.parentNode.children = this.parentNode.children.filter((c) => c !== this);
      this.parentNode = null;
    }}
  }}
  contains(el) {{ for (; el; el = el.parentNode) if (el === this) return true; return false; }}
  focus() {{ if (root.contains(this)) document.activeElement = this; }}
  blur() {{ document.activeElement = null; }}
}}
const document = {{ activeElement: null, createElement: (tag) => new El(tag) }};
const root = new El("div");
const views = new Map(), parents = new Map(), frames = new Map(), handlers = new Map(), imageUrls = new Map();
const pumpHostActions = () => {{}}, pumpMotionBinds = () => {{}}, requestMotionFrame = () => {{}}, requestClockFrame = () => {{}};
const warnings = [];
console.warn = (text) => warnings.push(text);
{rgba}
{surface}
const loadSymbols = async () => new Map([["heart.fill", "M1 1z"]]);
{symbols}
{controls}
{text}
{decoder}
{mounter}
const steps = {batches:?}.map((bytes) => {{
  applyOps(decodeMutationOps(new Uint8Array(bytes)));
  const nodes = {{}};
  for (const [id, el] of views) nodes[BigInt(id) & 0xffffffffn] = {{ tag: el.tagName, style: {{ ...el.style }}, attrs: {{ ...el.attrs }}, inert: Boolean(el.inert), value: el.value, type: el.type, checked: el.checked, disabled: el.disabled, range: [el.min, el.max, el.step], tabIndex: el.tabIndex, enterKeyHint: el.enterKeyHint, placeholder: el.placeholder, text: el.textContent, spans: el.children.filter((c) => c.tagName === "SPAN").map((c) => ({{ text: c.textContent, ...c.style }})) }};
  return {{ nodes, handlers: handlers.size, page: root.children.map((el) => el.dataset.nodeId), focused: document.activeElement?.dataset.nodeId ?? null }};
}});
// A symbol's drawing arrives after the op that names it.
setTimeout(() => console.log(JSON.stringify({{ steps, warnings, sources: [...views.values()].map((el) => el.src ?? null) }})));"#,
        rgba = section(js, "function rgbaToCss(", "\n}\n"),
        surface = section(js, "function cornerCss(", "at ${a * 100}% ${b * 100}%, ${stops})`;\n}\n"),
        symbols = section(js, "async function drawSymbol(", "\n}\n"),
        controls = section(js, "const ROLES =", "el.scionHint].filter(Boolean).join(\", \"));\n}\n"),
        text = [
            section(js, "const FAMILIES =", "    el.appendChild(span);\n  }\n}\n"),
            section(js, "const KEYBOARDS =", "  else el.removeAttribute(\"autocomplete\");\n}\n"),
        ]
        .concat(),
        decoder = decoder_js(js),
        mounter = section(
            js,
            "  // Frees everything held for a view",
            "    requestMotionFrame();\n  };\n"
        ),
    );
    node_json(&script)
}

fn view_in_screen(kind: WidgetKind) -> Vec<MutationOp> {
    vec![
        MutationOp::CreateView {
            id: node(1),
            kind: WidgetKind::Screen,
        },
        MutationOp::CreateView { id: node(2), kind },
        MutationOp::AttachChild {
            parent: node(1),
            child: node(2),
            index: 0,
        },
    ]
}

/// A transition belongs to the op that carries it. Left on the element, it would smooth every later
/// change too, including the values motion writes on each frame.
#[test]
fn a_transition_ends_with_the_op_that_asked_for_it() {
    let frame = |x, transition| MutationOp::SetFrame {
        id: node(2),
        x,
        y: 0.0,
        width: 10.0,
        height: 10.0,
        transition,
    };
    let fade = |transition| MutationOp::SetVisibility {
        id: node(2),
        hidden: false,
        opacity: 0.5,
        transition,
    };
    let ease = Some(TransitionSpec::ease(200));
    let js = generate_web_loader_js("app.wasm", false);
    let Some(run) = mount(
        &js,
        &[
            [
                view_in_screen(WidgetKind::View),
                vec![fade(ease), frame(1.0, ease)],
            ]
            .concat(),
            vec![frame(2.0, None)],
            vec![fade(None)],
        ],
    ) else {
        return;
    };
    let style = |step: usize| {
        run["steps"][step]["nodes"]["2"]["style"]["transition"]
            .as_str()
            .unwrap()
    };
    assert_eq!(
        style(0),
        "opacity 200ms ease, left 200ms ease, top 200ms ease, width 200ms ease, height 200ms ease"
    );
    assert_eq!(style(1), "opacity 200ms ease");
    assert_eq!(style(2), "");

    let motion = section(&js, "const applyMotionBuffer =", "\n  };\n");
    assert!(
        motion.contains(r#"setTransition(el, "opacity", null)"#),
        "motion must not be smoothed twice"
    );
}

#[test]
fn the_loader_applies_focus_progress_transform_placeholder_and_test_id() {
    let id = node(2);
    let test_id = |test_id| MutationOp::SetAccessibility {
        id,
        label: None,
        role: A11yRole::None,
        hint: None,
        disabled: false,
        test_id,
    };
    let fill = |color_rgba| MutationOp::SetBackground {
        id,
        color_rgba,
        corner_radius: 0.0,
        border_width: 0.0,
        border_rgba: 0,
    };
    let js = generate_web_loader_js("app.wasm", true);

    // Focus is asked for before the field is attached.
    let mut field = view_in_screen(WidgetKind::TextInput);
    field.insert(0, MutationOp::SetFocus { id: Some(id) });
    field.extend([
        test_id(Some("email".into())),
        MutationOp::SetReturnKeyType {
            id,
            kind: ReturnKeyType::Search,
        },
        MutationOp::SetPlaceholder { id, text: "you@example.com".into() },
        MutationOp::SetImagePlaceholder { id, color_rgba: 0xFF00_00FF },
        MutationOp::SetTextInsets { id, insets: scion_core::Insets { top: 1.0, bottom: 2.5, left: 3.0, right: 4.5 } },
        MutationOp::SetTransform {
            id,
            translate_x: 1.5,
            translate_y: 2.5,
            scale_x: 0.5,
            scale_y: 0.25,
            rotation_rad: 0.125,
            opacity: 0.75,
        },
    ]);
    let Some(run) = mount(
        &js,
        &[
            field,
            vec![test_id(None), MutationOp::SetFocus { id: None }],
        ],
    ) else {
        return;
    };
    let first = &run["steps"][0];
    assert_eq!(first["focused"], node_id_to_u64(id).to_string());
    assert_eq!(first["nodes"]["2"]["attrs"]["data-testid"], "email");
    assert_eq!(first["nodes"]["2"]["enterKeyHint"], "search");
    // A field's placeholder color is for its hint, not its fill.
    assert_eq!(first["nodes"]["2"]["placeholder"], "you@example.com");
    assert_eq!(first["nodes"]["2"]["style"]["--scion-placeholder"], "rgba(255, 0, 0, 1.000)");
    assert!(first["nodes"]["2"]["style"].get("background").is_none());
    assert_eq!(first["nodes"]["2"]["style"]["padding"], "1px 4.5px 2.5px 3px");
    assert_eq!(
        first["nodes"]["2"]["style"]["transform"],
        "translate(1.5px, 2.5px) rotate(0.125rad) scale(0.5, 0.25)"
    );
    assert_eq!(first["nodes"]["2"]["style"]["opacity"], "0.75");
    let second = &run["steps"][1];
    assert!(second["focused"].is_null());
    assert!(second["nodes"]["2"]["attrs"].get("data-testid").is_none());
    assert_eq!(run["warnings"], json!([]));

    let progress = |value| MutationOp::SetProgress { id, value };
    let bar = [
        view_in_screen(WidgetKind::ProgressBar),
        vec![progress(ProgressValue::Determinate(1.5))],
    ]
    .concat();
    let run =
        mount(&js, &[bar, vec![progress(ProgressValue::Indeterminate)]]).expect("node ran above");
    assert_eq!(run["steps"][0]["nodes"]["2"]["tag"], "PROGRESS");
    assert_eq!(run["steps"][0]["nodes"]["2"]["value"], 1);
    assert!(run["steps"][1]["nodes"]["2"].get("value").is_none());

    // A field nobody styled is as clear as a phone's, and one with a fill and a border keeps them.
    let bordered = MutationOp::SetBackground {
        id,
        color_rgba: 0x0000_FFFF,
        corner_radius: 4.0,
        border_width: 1.0,
        border_rgba: 0xFF00_00FF,
    };
    let run = mount(&js, &[view_in_screen(WidgetKind::TextInput), vec![bordered]]).expect("node ran above");
    let style = |step: usize| &run["steps"][step]["nodes"]["2"]["style"];
    assert_eq!((&style(0)["backgroundColor"], &style(0)["border"]), (&json!("transparent"), &json!("none")));
    assert_eq!(style(1)["backgroundColor"], "rgba(0, 0, 255, 1.000)");
    assert_eq!(style(1)["border"], "1px solid rgba(255, 0, 0, 1.000)");

    // The placeholder shows through a clear fill, and an opaque fill replaces it.
    let image = [
        view_in_screen(WidgetKind::Image),
        vec![
            MutationOp::SetImagePlaceholder {
                id,
                color_rgba: 0xFF00_00FF,
            },
            fill(0),
        ],
    ]
    .concat();
    let run = mount(&js, &[image, vec![fill(0x0000_FFFF)]]).expect("node ran above");
    assert_eq!(
        run["steps"][0]["nodes"]["2"]["style"]["backgroundColor"],
        "rgba(255, 0, 0, 1.000)"
    );
    assert_eq!(
        run["steps"][1]["nodes"]["2"]["style"]["backgroundColor"],
        "rgba(0, 0, 255, 1.000)"
    );
}

#[test]
fn the_loader_sets_text_as_its_traits_and_spans_say() {
    let id = node(2);
    let style = |family: &str| MutationOp::SetTextStyle {
        id,
        font_size: 16.0,
        weight: 400,
        color_rgba: 0xFF,
        font_family: Some(family.into()),
    };
    let hide = |hidden| MutationOp::SetVisibility { id, hidden, opacity: 1.0, transition: None };
    let rich = scion_layout::rich::encode(&[
        scion_layout::rich::RichSpan::new("Total "),
        scion_layout::rich::RichSpan {
            weight: Some(700),
            color: Some(0x1122_33FF),
            strikethrough: true,
            underline: true,
            link: Some("scion:a;b".into()),
            ..scion_layout::rich::RichSpan::new("$20")
        },
    ]);
    let js = generate_web_loader_js("app.wasm", true);
    let first = [
        view_in_screen(WidgetKind::Text),
        vec![
            MutationOp::SetText { id, text: rich },
            style("scion:tnum,lh=1.5,ls=-0.02,align=center,lines=2,font=Inter"),
            hide(true),
            hide(false),
        ],
    ]
    .concat();
    let Some(run) = mount(&js, &[first, vec![MutationOp::SetText { id, text: "plain".into() }, style("monospace")]]) else {
        return;
    };
    let text = &run["steps"][0]["nodes"]["2"];
    assert_eq!(text["style"]["fontFamily"], "\"Inter\", system-ui, sans-serif");
    assert_eq!(text["style"]["fontVariantNumeric"], "tabular-nums");
    assert_eq!(text["style"]["lineHeight"], "1.5");
    assert_eq!(text["style"]["letterSpacing"], "-0.02em");
    assert_eq!(text["style"]["textAlign"], "center");
    assert_eq!(text["style"]["webkitLineClamp"], "2");
    // Shown again, the text keeps the box its line limit needs.
    assert_eq!(text["style"]["display"], "-webkit-box");
    assert_eq!(text["spans"][0]["text"], "Total ");
    assert_eq!(text["spans"][1]["text"], "$20");
    assert_eq!(text["spans"][1]["fontWeight"], "700");
    assert_eq!(text["spans"][1]["color"], "#112233FF");
    assert_eq!(text["spans"][1]["textDecoration"], "line-through underline");
    let text = &run["steps"][1]["nodes"]["2"];
    assert_eq!(text["text"], "plain");
    assert_eq!(text["style"]["fontFamily"], "ui-monospace, Menlo, Consolas, monospace");
    assert_eq!(text["style"]["lineHeight"], "");
    assert_eq!(text["style"]["display"], "");
    assert_eq!(run["warnings"], json!([]));
}

/// The page never read `secure`, so a password was there for anyone to see. The items and names are those of
/// `scion_core::TextEntry` and its `EntryNames`.
#[test]
fn a_password_is_masked_and_a_field_says_what_it_is_for() {
    let id = node(2);
    let js = generate_web_loader_js("app.wasm", true);
    let fields = |kind, families: &[&str]| {
        let style = |family: &&str| MutationOp::SetTextStyle {
            id,
            font_size: 16.0,
            weight: 400,
            color_rgba: 0xFF,
            font_family: (!family.is_empty()).then(|| family.to_string()),
        };
        let mut batches: Vec<Vec<MutationOp>> = families.iter().map(|family| vec![style(family)]).collect();
        batches[0].splice(0..0, view_in_screen(kind));
        let run = mount(&js, &batches)?;
        Some(run["steps"].as_array().unwrap().iter().map(|step| step["nodes"]["2"].clone()).collect::<Vec<_>>())
    };
    let said = |field: &Value| {
        ["inputmode", "autocomplete", "autocapitalize", "autocorrect", "spellcheck"]
            .map(|name| field["attrs"][name].as_str().unwrap_or("-").to_string())
            .join(" ")
    };

    // The eye shows it, and masks it again. In between it is no word to learn or to suggest.
    let Some(password) = fields(WidgetKind::TextInput, &["scion:tnum, secure", "scion:tnum", "scion:secure,fill=password"]) else {
        return;
    };
    let kinds: Vec<&str> = password.iter().map(|field| field["type"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["password", "text", "password"]);
    assert_eq!(said(&password[0]), "text off none off false");
    assert_eq!(said(&password[1]), "text off none off false");
    assert_eq!(said(&password[2]), "text current-password none off false");

    let expected = [
        ("", "text - sentences on true"),
        ("Inter", "text - sentences on true"),
        ("scion:kb=email", "email - none off false"),
        ("scion:kb=number", "numeric - none off false"),
        ("scion:kb=decimal", "decimal - none off false"),
        ("scion:kb=phone", "tel - none off false"),
        ("scion:kb=url", "url - none off false"),
        ("scion:fill=name", "text name words off false"),
        ("scion:fill=email", "email email none off false"),
        ("scion:fill=phone", "tel tel none off false"),
        ("scion:fill=url", "url url none off false"),
        ("scion:fill=username,kb=email", "email username none off false"),
        ("scion:fill=new-password", "text new-password none off false"),
        ("scion:fill=one-time-code", "numeric one-time-code none off false"),
        ("scion:fill=one-time-code,kb=text", "text one-time-code none off false"),
        ("scion:fill=street-address", "text street-address words off false"),
        ("scion:fill=postal-code", "text postal-code characters off false"),
        ("scion:fill=card-number", "numeric cc-number none off false"),
        ("scion:fill=card-security-code", "numeric cc-csc none off false"),
        ("scion:caps=all,fix=off", "text - characters off false"),
        ("scion:fill=name,fix=on", "text name words on true"),
        // A name that no host knows asks for nothing.
        ("scion:kb=morse,fill=shoe-size,caps=x,fix=y", "text - sentences on true"),
    ];
    let families: Vec<&str> = expected.iter().map(|(family, _)| *family).collect();
    for kind in [WidgetKind::TextInput, WidgetKind::RichTextInput] {
        let seen = fields(kind, &families).expect("node ran above");
        for ((family, wanted), field) in expected.iter().zip(&seen) {
            assert_eq!(said(field), *wanted, "{kind:?} {family}");
        }
    }

    // Only a field is one: a slider is an `<input>` as well, and stays what it is.
    let slider = fields(WidgetKind::Slider, &["scion:tnum"]).expect("node ran above");
    assert_eq!((&slider[0]["type"], said(&slider[0]).as_str()), (&json!("range"), "- - - - -"));
}

/// Both ways an agent reads the page: the bridge in Rust, and the one the debug bundle puts on it.
#[test]
fn an_agent_is_not_shown_what_is_in_a_password_field() {
    let mut bridge = WebBridge::new(WebDevicePreset::Phone375x812, false, |rt| {
        rt.build(|cx| {
            let (secret, shown, name) = (
                cx.create_signal("hunter2".to_string()),
                cx.create_signal(false),
                cx.create_signal("ada".to_string()),
            );
            cx.screen(|cx| {
                cx.text_input(name).tag("name");
                cx.text_input(secret).tag("secret").font_family("scion:secure").reactive(move |patch| {
                    let family = (!shown.get()).then(|| "scion:secure".to_string());
                    patch.set_text_style(scion_core::ResolvedTextStyle {
                        font_family: family,
                        ..scion_core::ResolvedTextStyle::default()
                    });
                });
                cx.button("eye").tag("eye").on_tap(move || shown.set(true));
            });
        });
    });
    for call in [json!({ "tool": "inspect_tree" }), json!({ "tool": "tap_node", "arguments": { "tag": "eye" } })] {
        let said = bridge.handle_command_json(&call.to_string());
        assert!(!said.contains("hunter2") && said.contains("[REDACTED]") && said.contains("ada"), "{call}: {said}");
    }
    let typed = json!({ "tool": "type_text", "arguments": { "tag": "secret", "text": "hunter3" } });
    assert!(!bridge.handle_command_json(&typed.to_string()).contains("hunter3"));

    let js = generate_web_loader_js("app.wasm", true);
    let inspect = section(&js, "inspect_tree: () =>", "})),\n").trim_end_matches(",\n").replace("inspect_tree: ", "");
    let script = format!(
        "{} const frames = new Map(), el = (more) => ({{ tagName: \"INPUT\", type: \"text\", getAttribute: () => null, ...more }});\n\
         const views = new Map([[\"1\", el({{ value: \"hunter2\", scionSecret: true }})], [\"2\", el({{ value: \"ada\" }})], \
         [\"3\", el({{ value: \"\", type: \"password\", scionSecret: true }})]]);\n\
         console.log(JSON.stringify(({inspect})().map((node) => node.text)));",
        section(&js, "const REDACTED =", ";"),
    );
    if let Some(texts) = node_json(&script) {
        assert_eq!(texts, json!([scion_core::REDACTION_PLACEHOLDER, "ada", ""]));
    }
}

/// What the page animates by itself stops with the system's setting, as the engine's motion does.
#[test]
fn the_pages_own_transitions_follow_reduced_motion() {
    let page = generate_web_shell_html("App", "app.wasm", "scion-loader.js");
    let rule = section(&page, "@media (prefers-reduced-motion: reduce) {", "\n    }\n");
    assert!(rule.contains("#scion-root *::before") && rule.contains("transition-duration: 0.01ms !important"), "{rule}");
}

/// What the browser shell cannot do is said once per kind in a debug bundle, and never in release.
#[test]
fn ignored_ops_are_reported_once_per_kind_in_debug_bundles_only() {
    let id = node(2);
    let haptic = MutationOp::PerformHaptic {
        style: HapticStyle::Light,
    };
    let bind = |event| MutationOp::BindEvent {
        id,
        event,
        handler_id: 1,
    };
    let ops = [
        view_in_screen(WidgetKind::Shimmer),
        vec![
            haptic.clone(),
            haptic,
            bind(EventKind::Tap),
            bind(EventKind::Refresh),
            MutationOp::SetContentSize {
                id,
                width: 1.0,
                height: 1.0,
            },
            MutationOp::SetRefreshing {
                id,
                refreshing: true,
            },
        ],
    ]
    .concat();

    let release = generate_web_loader_js("app.wasm", false);
    assert!(!release.contains("console.warn"));
    let Some(run) = mount(&generate_web_loader_js("app.wasm", true), std::slice::from_ref(&ops)) else {
        return;
    };
    let warnings: Vec<_> = run["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(
        warnings,
        [
            "WidgetKind Shimmer",
            "PerformHaptic",
            "EventKind Refresh",
            "SetRefreshing"
        ]
        .map(|kind| format!("[scion] {kind} does nothing in the browser shell"))
    );
    assert_eq!(
        mount(&release, &[ops]).expect("node ran above")["warnings"],
        json!([])
    );
}

/// The browser motion loop is a platform integration layer: it schedules frames, reports pointer
/// samples and writes the styles Rust names. Any physics appearing here is a bug.
#[test]
fn the_browser_motion_loop_stays_a_thin_integration_layer() {
    let js = generate_web_loader_js("app.wasm", false);

    // The protocol constants must match the Rust encoder exactly.
    assert!(
        js.contains(&format!("const MOTION_MAGIC = 0x{:08x};", scion_core::motion_wire::MAGIC)),
        "the loader's motion magic does not match the Rust encoder"
    );
    assert!(js.contains(&format!("const MOTION_HEADER_BYTES = {};", scion_core::motion_wire::HEADER_BYTES)));
    assert!(js.contains(&format!("const MOTION_FRAME_BYTES = {};", scion_core::motion_wire::FRAME_BYTES)));
    assert!(js.contains(&format!("const MOTION_GHOST_BYTES = {};", scion_core::motion_wire::GHOST_BYTES)));
    assert!(js.contains(&format!("const MOTION_INPUT_MAGIC = 0x{:08x};", scion_core::motion_wire::INPUT_MAGIC)));
    assert!(js.contains(&format!("const MOTION_BIND_MAGIC = 0x{:08x};", scion_core::motion_wire::BIND_MAGIC)));
    assert!(js.contains(&format!("const MOTION_BIND_BYTES = {};", scion_core::motion_wire::BIND_BYTES)));

    // Velocity is measured over the same horizon every other platform uses.
    let horizon_ms = (scion_layout::motion::VELOCITY_HORIZON_S * 1000.0).round() as u32;
    assert!(js.contains(&format!("const VELOCITY_HORIZON_MS = {horizon_ms};")));

    // Frame scheduling, visibility handling, idle shutdown and reduced motion are all present.
    for fragment in [
        "requestAnimationFrame(pumpMotionFrame)",
        "if (document.hidden) return;",
        "wasmExports.scion_motion_frame(",
        "if (!bytes) return; // Rust reports idle by returning nothing",
        "visibilitychange",
        "scion_on_lifecycle(document.hidden ? 2 : 0)",
        "(prefers-reduced-motion: reduce)",
        "wasmExports.scion_set_reduce_motion(",
        "wasmExports.scion_motion_input(",
        "wasmExports.scion_motion_binds()",
        "pointerdown",
        "pointermove",
        "pointercancel",
        "el.style.touchAction = \"none\"",
    ] {
        assert!(js.contains(fragment), "the loader is missing: {fragment}");
    }

    // The first build decides how its transitions run, so it has to know by then.
    let at = |fragment| js.find(fragment).unwrap_or_else(|| panic!("the loader is missing: {fragment}"));
    assert!(at("syncReduceMotion(reduceMotionQuery.matches);\n  applyOps") < at("callBytes(wasmExports.scion_init,"));

    // No physics, no easing and no duplicated application state in JavaScript. (`SetFrame`'s own
    // `transition` is a separate, pre-existing op-level CSS transition, not the motion engine, so
    // `el.style.transition` is deliberately not banned here.)
    for banned in [
        "Math.exp(",
        "Math.pow(",
        "stiffness",
        "damping *",
        "cubic-bezier",
        "el.animate(",
        "setInterval(",
        "new Animation(",
        "@keyframes",
    ] {
        assert!(!js.contains(banned), "the loader must not implement motion itself: {banned}");
    }
}

/// Runs the loader's timer loop against a guest with one 50 ms timer.
#[test]
fn the_loader_runs_guest_timers_and_stops_when_none_wait() {
    let js = generate_web_loader_js("app.wasm", false);
    let clock = section(&js, "const hasClock =", "requestAnimationFrame(pumpClockFrame);\n  };\n");
    let script = format!(
        r#"
        const queue = [];
        const requestAnimationFrame = (f) => queue.push(f);
        const document = {{ hidden: false }};
        const steps = [];
        let left = 50;
        const wasmExports = {{
            scion_clock_pending: () => (left > 0 ? 1 : 0),
            scion_advance_clock: (ms) => {{ steps.push(Number(ms)); left -= Number(ms); return 0n; }},
        }};
        const readPackedBytes = () => null;
        const applyOps = () => {{}};
        const decodeMutationOps = () => [];
        {clock}
        requestClockFrame();
        requestClockFrame();
        const posted = queue.length;
        let t = 1000;
        while (queue.length) {{ queue.shift()(t); t += 16.6; }}
        const fired = steps.slice();
        // The next timer starts at its own first frame, however long nothing ran, and a stall is cut.
        left = 300; steps.length = 0;
        requestClockFrame();
        for (const at of [90000, 90016, 95000, 95016]) queue.shift()(at);
        console.log(JSON.stringify({{ posted, fired, after: steps }}));
        "#
    );
    let Some(out) = node_json(&script) else { return };
    assert_eq!(out["posted"], 1);
    let fired: Vec<u64> = serde_json::from_value(out["fired"].clone()).unwrap();
    let total: u64 = fired.iter().sum();
    assert!((50..=66).contains(&total), "{fired:?}");
    assert_eq!(out["after"], json!([16, 100, 16]));
}

#[test]
fn sliders_switches_and_spinners_are_the_browsers_own_controls() {
    let id = node(2);
    let js = generate_web_loader_js("app.wasm", true);
    let set = |control| MutationOp::SetControl { id, control };
    let volume = ControlStyle { step: 5.0, active_rgba: 0xFF00_00FF, ..ControlStyle::slider(0.0..=20.0) };
    let bind = MutationOp::BindEvent { id, event: EventKind::ValueChanged, handler_id: 9 };
    let first = [view_in_screen(WidgetKind::Slider), vec![set(ControlStyle { value: 15.0, ..volume }), bind]].concat();
    let off = ControlStyle { value: 0.0, enabled: false, ..volume };
    let Some(run) = mount(&js, &[first, vec![set(off)], vec![MutationOp::DestroyView { id }]]) else {
        return;
    };
    let slider = &run["steps"][0]["nodes"]["2"];
    assert_eq!((&slider["tag"], &slider["type"]), (&json!("INPUT"), &json!("range")));
    assert_eq!((&slider["range"], &slider["value"]), (&json!([0, 20, 5]), &json!(15)));
    assert_eq!(slider["style"]["--scion-at"], "0.75");
    assert_eq!(slider["style"]["--scion-active"], "rgba(255, 0, 0, 1.000)");
    // A color the app leaves out is the stylesheet's.
    assert_eq!(slider["style"]["--scion-thumb"], "");
    let slider = &run["steps"][1]["nodes"]["2"];
    assert_eq!((&slider["value"], &slider["disabled"]), (&json!(0), &json!(true)));
    // Its handler goes with it.
    assert_eq!((&run["steps"][1]["handlers"], &run["steps"][2]["handlers"]), (&json!(1), &json!(0)));
    assert_eq!(run["warnings"], json!([]));

    let any = [view_in_screen(WidgetKind::Slider), vec![set(ControlStyle::default())]].concat();
    let run = mount(&js, &[any]).expect("node ran above");
    assert_eq!(run["steps"][0]["nodes"]["2"]["range"], json!([0, 1, "any"]));

    let on = ControlStyle { value: 1.0, ..ControlStyle::default() };
    let toggle = [view_in_screen(WidgetKind::Switch), vec![set(on)]].concat();
    let run = mount(&js, &[toggle, vec![set(ControlStyle::default())]]).expect("node ran above");
    let switch = &run["steps"][0]["nodes"]["2"];
    assert_eq!((&switch["type"], &switch["attrs"]["role"]), (&json!("checkbox"), &json!("switch")));
    assert_eq!((&switch["checked"], &run["steps"][1]["nodes"]["2"]["checked"]), (&json!(true), &json!(false)));

    let run = mount(&js, &[view_in_screen(WidgetKind::Spinner)]).expect("node ran above");
    assert_eq!(run["steps"][0]["nodes"]["2"]["attrs"]["role"], "progressbar");

    // The layout gives them the size the stylesheet draws; later kinds follow.
    assert!(js.contains("const CONTROL_SIZES = {14:[160,48],15:[52,32],16:[24,24]"), "sizes of the trait's defaults");
    assert!(js.contains(&format!("if (weight & {})", scion_wasm_abi::MEASURE_CONTROL)));
}

/// What the loader sends for a moved slider is what the guest decodes.
#[test]
fn the_loader_encodes_a_value_as_the_guest_reads_it() {
    let js = generate_web_loader_js("app.wasm", false);
    let encode = section(&js, "function encodeGuestEvent(", "\n}\n");
    let script = format!(
        "const encoder = new TextEncoder();\n{encode}\nconsole.log(JSON.stringify([[7, 1], [7, 2, 'h\u{e9}'], [7, 8, 2.5]].map((e) => [...encodeGuestEvent(...e)])));"
    );
    let Some(sent) = node_json(&script) else { return };
    let sent: Vec<Vec<u8>> = serde_json::from_value(sent).unwrap();
    let expected = [
        scion_core::EventPayload::Click,
        scion_core::EventPayload::Text("h\u{e9}".into()),
        scion_core::EventPayload::Value(2.5),
    ]
    .map(|payload| scion_wasm_abi::encode_guest_event(&scion_wasm_abi::GuestEvent { handler_id: 7, payload }));
    assert_eq!(sent, expected);
}

#[test]
fn the_loader_says_what_a_view_is_and_its_state() {
    let id = node(2);
    let js = generate_web_loader_js("app.wasm", true);
    let role = |role, hint: Option<&str>| MutationOp::SetAccessibility {
        id,
        label: Some("Name".into()),
        role,
        hint: hint.map(str::to_owned),
        disabled: false,
        test_id: None,
    };
    let state = |state| MutationOp::SetA11yState { id, state };
    let attrs = |ops: Vec<MutationOp>| {
        let run = mount(&js, &[[view_in_screen(WidgetKind::View), ops].concat()])?;
        Some(run["steps"][0]["nodes"]["2"].clone())
    };
    let Some(checkbox) = attrs(vec![role(A11yRole::Checkbox, None), state(A11yState::checked(true))]) else {
        return;
    };
    assert_eq!((&checkbox["attrs"]["role"], &checkbox["attrs"]["aria-checked"]), (&json!("checkbox"), &json!("true")));
    assert_eq!(checkbox["tabIndex"], 0, "it takes the keyboard");

    let said = |ops| attrs(ops).expect("node ran above")["attrs"].clone();
    let tab = said(vec![role(A11yRole::Tab, None), state(A11yState::selected(false))]);
    assert_eq!(tab["aria-selected"], "false");
    // `aria-checked` and `aria-selected` say nothing on a button.
    let chip = said(vec![role(A11yRole::Button, None), state(A11yState { checked: Some(true), ..A11yState::selected(true) })]);
    assert_eq!((&chip["aria-pressed"], &chip["aria-current"]), (&json!("true"), &json!("true")));
    assert!(chip.get("aria-checked").is_none() && chip.get("aria-selected").is_none());

    let menu = said(vec![role(A11yRole::Button, Some("Opens")), state(A11yState { value: Some("3 of 5".into()), ..A11yState::expanded(false) })]);
    assert_eq!((&menu["aria-expanded"], &menu["aria-description"]), (&json!("false"), &json!("3 of 5, Opens")));
    let dial = said(vec![role(A11yRole::Slider, None), state(A11yState::value("20 degrees"))]);
    assert_eq!(dial["aria-valuetext"], "20 degrees");
    assert!(dial.get("aria-description").is_none());

    // A state that is taken back leaves nothing behind.
    let plain = said(vec![role(A11yRole::Checkbox, None), state(A11yState::checked(true)), state(A11yState::default())]);
    assert!(plain.get("aria-checked").is_none());
}

#[test]
fn the_loader_enforces_a11y_tree_modals_groups_and_hidden_decoration() {
    use scion_core::A11yTree;
    let js = generate_web_loader_js("app.wasm", true);
    let create = |n, kind| MutationOp::CreateView { id: node(n), kind };
    let attach = |p, c, idx| MutationOp::AttachChild { parent: node(p), child: node(c), index: idx };
    let batch0 = vec![
        create(1, WidgetKind::Screen),
        create(2, WidgetKind::View),      // main content (sibling of modal)
        create(3, WidgetKind::View),      // grouped row
        create(4, WidgetKind::Text),      // row child text
        create(5, WidgetKind::View),      // decorative icon
        create(6, WidgetKind::View),      // modal overlay
        attach(1, 2, 0),
        attach(2, 3, 0),
        attach(3, 4, 0),
        attach(2, 5, 1),
        attach(1, 6, 1),
        MutationOp::SetA11yTree { id: node(3), tree: A11yTree::Group },
        MutationOp::SetA11yTree { id: node(5), tree: A11yTree::Hidden },
        MutationOp::SetA11yTree { id: node(6), tree: A11yTree::Modal },
    ];
    let batch1 = vec![
        MutationOp::SetVisibility { id: node(6), hidden: true, opacity: 0.0, transition: None },
    ];
    let Some(run) = mount(&js, &[batch0, batch1]) else {
        return;
    };
    let s0 = &run["steps"][0]["nodes"];
    assert_eq!(s0["4"]["attrs"]["aria-hidden"], "true", "grouped child is hidden from duplicate focus");
    assert_eq!(s0["5"]["attrs"]["aria-hidden"], "true", "decorative node is silent");
    assert_eq!(s0["6"]["attrs"]["aria-modal"], "true");
    assert_eq!(s0["6"]["attrs"]["role"], "dialog");
    assert_eq!(s0["2"]["inert"], true, "background sibling is inert while modal is visible");
    assert_eq!(s0["2"]["attrs"]["aria-hidden"], "true");

    let s1 = &run["steps"][1]["nodes"];
    assert_eq!(s1["2"]["inert"], false, "background sibling restored when modal hides");
    assert!(s1["2"]["attrs"].get("aria-hidden").is_none());
    assert_eq!(s1["5"]["attrs"]["aria-hidden"], "true", "decorative node stays hidden after modal closes");
    assert_eq!(s1["4"]["attrs"]["aria-hidden"], "true", "grouped child stays hidden after modal closes");
}

#[test]
fn the_loader_fades_out_before_display_none_and_sends_cancelled_on_pointercancel() {
    let js = generate_web_loader_js("app.wasm", true);
    assert!(js.contains("el.addEventListener(\"pointercancel\", release(3));"));
    assert!(js.contains("el.addEventListener(\"pointerup\", release(2));"));

    // A visibility fade-out leaves `display` visible while opacity transitions to 0 instead of
    // cutting immediately to `display: none`; re-showing cancels the pending hide.
    let fade_out = MutationOp::SetVisibility {
        id: node(2),
        hidden: true,
        opacity: 0.0,
        transition: Some(TransitionSpec::ease(200)),
    };
    let show_again = MutationOp::SetVisibility {
        id: node(2),
        hidden: false,
        opacity: 1.0,
        transition: None,
    };
    let Some(run) = mount(&js, &[view_in_screen(WidgetKind::View), vec![fade_out], vec![show_again]]) else {
        return;
    };
    assert_eq!(run["steps"][1]["nodes"]["2"]["style"]["opacity"], "0");
    assert_ne!(run["steps"][1]["nodes"]["2"]["style"]["display"], "none", "fade-out must not cut to display:none immediately");
    assert_eq!(run["steps"][2]["nodes"]["2"]["style"]["opacity"], "1");
    assert_ne!(run["steps"][2]["nodes"]["2"]["style"]["display"], "none");
}

/// The angle, the corners and the order of a shadow's lengths are CSS's own.
#[test]
fn a_surface_becomes_css() {
    use scion_core::{Corners, Gradient, Shadow, SurfaceStyle};

    let surface = |surface| MutationOp::SetSurface { id: node(2), surface: Box::new(surface) };
    let radius = MutationOp::SetBackground { id: node(2), color_rgba: 0xFFFF_FFFF, corner_radius: 12.0, border_width: 0.0, border_rgba: 0 };
    let styled = surface(SurfaceStyle {
        shadow: Some(Shadow::new(0x0000_0080, 8.0, 24.0).spread(-2.0)),
        corners: Corners::ALL.without(Corners::BOTTOM_LEFT),
        gradient: Some(Gradient::linear(0.0, [0xFF00_00FF, 0x0000_FFFF])),
    });
    let js = generate_web_loader_js("app.wasm", false);
    let mut first = view_in_screen(WidgetKind::View);
    first.extend([radius, styled]);
    let Some(run) = mount(&js, &[first, vec![surface(SurfaceStyle::default())]]) else {
        return;
    };
    let style = |step: usize, name: &str| run["steps"][step]["nodes"]["2"]["style"][name].as_str().unwrap_or("").to_owned();
    assert_eq!(style(0, "borderRadius"), "12px 12px 12px 0px");
    assert!(style(0, "boxShadow").starts_with("0px 8px 24px -2px rgba(0"), "{}", style(0, "boxShadow"));
    assert!(style(0, "backgroundImage").starts_with("linear-gradient(90deg, rgba(255"), "{}", style(0, "backgroundImage"));
    assert_eq!((style(1, "borderRadius"), style(1, "boxShadow"), style(1, "backgroundImage")), ("12px".into(), String::new(), String::new()));
}

/// A tree whose root is a stack around its `Screen` used to mount every view and show none of them.
#[test]
fn a_root_of_any_kind_is_put_on_the_page() {
    let js = generate_web_loader_js("app.wasm", false);
    let create = |n, kind| MutationOp::CreateView { id: node(n), kind };
    let attach = |parent, child| MutationOp::AttachChild { parent: node(parent), child: node(child), index: 0 };
    let Some(result) = mount(
        &js,
        &[
            vec![create(1, WidgetKind::View), create(2, WidgetKind::Text), attach(1, 2)],
            vec![create(3, WidgetKind::Text), attach(1, 3)],
        ],
    ) else {
        return;
    };
    let root = json!([node_id_to_u64(node(1)).to_string()]);
    assert_eq!(result["steps"][0]["page"], root);
    assert_eq!(result["steps"][1]["page"], root, "a view added later goes to its parent only");
}

#[test]
fn a_symbol_is_drawn_in_the_colour_set_after_it() {
    let js = generate_web_loader_js("app.wasm", false);
    let symbol = |name: &str| {
        let mut ops = view_in_screen(WidgetKind::Image);
        ops.push(MutationOp::SetImage {
            id: node(2),
            source: ImageSource::Asset(name.into()),
            content_mode: ContentMode::Contain,
        });
        ops.push(MutationOp::SetTextStyle {
            id: node(2),
            font_size: 20.0,
            weight: 600,
            color_rgba: 0xFF00_00FF,
            font_family: None,
        });
        mount(&js, &[ops])
    };
    let (Some(known), Some(unknown)) = (symbol("sf:heart.fill"), symbol("sf:nothing.like.it")) else {
        return;
    };
    let source = known["sources"][1].as_str().expect("a drawing");
    assert!(source.starts_with("data:image/svg+xml,"), "{source}");
    assert!(source.contains("M1%201z") && source.contains("stroke-width"), "{source}");
    assert!(source.contains("255%2C%200%2C%200") || source.contains("255%2C0%2C0"), "{source}");
    assert_eq!(unknown["sources"][1], Value::Null);
}

/// Binds one event of each kind the page can report, does what a user does, and returns every event
/// the guest is sent.
#[test]
fn the_page_reports_focus_scroll_submit_and_long_press() {
    let js = generate_web_loader_js("app.wasm", false);
    let events = [EventKind::FocusChanged, EventKind::Scroll, EventKind::Submit, EventKind::LongPress, EventKind::Tap];
    let ops: Vec<_> = (0u64..)
        .zip(events)
        .map(|(i, event)| MutationOp::BindEvent { id: node(2), event, handler_id: i + 1 })
        .collect();
    let mut batch = view_in_screen(WidgetKind::TextInput);
    batch.extend(ops);
    let bytes = scion_wasm_abi::encode_mutation_ops(&batch);
    let script = format!(
        r#"const decoder = new TextDecoder(), encoder = new TextEncoder();
const document = {{ activeElement: null, createElement: (tag) => new El(tag) }};
const PAN_SLOP_PX = 8;
const nothing = () => {{}};
const [pumpHostActions, pumpMotionBinds, requestMotionFrame, requestClockFrame] = Array(4).fill(nothing);
class El extends EventTarget {{
  constructor(tag) {{ super(); Object.assign(this, {{ tagName: tag.toUpperCase(), style: {{}}, dataset: {{}}, children: [], scrollLeft: 0, scrollTop: 0 }}); }}
  insertBefore(child) {{ this.children.push(child); child.parentNode = this; }}
  appendChild(child) {{ this.insertBefore(child); }}
  prepend(child) {{ this.insertBefore(child); }}
  remove() {{ this.parentNode = null; }}
}}
const root = new El("div");
const views = new Map(), parents = new Map(), frames = new Map(), handlers = new Map(), imageUrls = new Map();
const frame = [];
const requestAnimationFrame = (f) => frame.push(f);
const sent = [];
const wasmExports = {{ scion_dispatch_event: null }};
const callBytes = (_, bytes) => {{ sent.push([...bytes]); return []; }};
{encoder}
{decoder}
{mounter}
applyOps(decodeMutationOps(new Uint8Array({bytes:?})));
const el = views.values().next().value.children[0];
const key = (more) => ({{ key: "Enter", preventDefault() {{}}, ...more }});
el.onfocus();
el.onblur();
const during = sent.length;
queueMicrotask(async () => {{
  el.scrollTop = 40; el.onscroll();
  el.scrollTop = 90; el.onscroll();
  frame.splice(0).forEach((f) => f());
  el.onkeydown(key({{ isComposing: true }}));
  el.onkeydown(key());
  const press = {{ button: 0, clientX: 5, clientY: 5 }};
  el.onpointerdown(press); el.onpointerup();
  el.onpointerdown(press); el.onpointermove({{ clientX: 5, clientY: 30 }});
  await new Promise((f) => setTimeout(f, 600));
  const held = sent.length;
  el.onpointerdown(press);
  await new Promise((f) => setTimeout(f, 600));
  const click = new Event("click", {{ cancelable: true }});
  let tapped = 0;
  el.addEventListener("click", () => tapped++);
  el.dispatchEvent(click);
  el.dispatchEvent(new Event("click"));
  console.log(JSON.stringify({{ during, held, sent, tapped }}));
}});"#,
        encoder = section(&js, "function encodeGuestEvent(", "\n}\n"),
        decoder = decoder_js(&js),
        mounter = section(&js, "  // Frees everything held for a view", "    requestMotionFrame();\n  };\n"),
    );
    let Some(out) = node_json(&script) else { return };
    let sent: Vec<Vec<u8>> = serde_json::from_value(out["sent"].clone()).unwrap();
    let sent: Vec<_> = sent
        .iter()
        .map(|bytes| {
            let event = scion_wasm_abi::decode_guest_event(bytes).expect("the guest reads it");
            (event.handler_id, event.payload)
        })
        .collect();
    assert_eq!(
        sent,
        [
            (1, EventPayload::Focus(true)),
            (1, EventPayload::Focus(false)),
            (2, EventPayload::Scroll { x: 0.0, y: 90.0 }),
            (3, EventPayload::Empty),
            (4, EventPayload::Empty),
        ]
    );
    assert_eq!(out["during"], 0, "a batch may be half applied when the focus moves");
    assert_eq!(out["held"], 4, "a tap and a drag are not a long press");
    assert_eq!(out["tapped"], 1, "letting go of a long press is not a tap, the next click is");
}

/// The page's half of `scion_layout::motion`: what Rust names is done, and nothing else is decided.
#[test]
fn the_page_carries_out_the_guests_host_actions() {
    let js = generate_web_loader_js("app.wasm", false);
    let actions = |list: &[HostAction]| String::from_utf8(scion_wasm_abi::encode_host_actions(list)).unwrap();
    let (stage, anchor) = (node(2), node(3));
    let first = actions(&[
        HostAction::Style { node: stage, property: "overflow", value: "hidden".into() },
        HostAction::WatchPress { node: stage },
        HostAction::Scroll { node: stage, x: None, y: Some(120.0), animated: true },
        HostAction::Measure { node: stage, of: anchor },
        HostAction::Unplayed { kind: "RollText" },
    ]);
    let answer = actions(&[HostAction::Style { node: stage, property: "translate", value: "1px 2px".into() }]);
    let script = format!(
        r#"const decoder = new TextDecoder();
const reduceMotionQuery = {{ matches: false }};
const log = [], warned = [];
const requestMotionFrame = () => log.push("frame"), warnUnsupported = (op) => warned.push(op.op);
class El extends EventTarget {{
  constructor(id, box) {{ super(); Object.assign(this, {{ style: {{}}, dataset: {{ nodeId: id }}, box, scrollLeft: 7, scrollTop: 0 }}); }}
  getBoundingClientRect() {{ return this.box; }}
  scrollTo(to) {{ log.push(to); }}
  closest() {{ return this; }}
}}
const root = new El("root", {{ x: 10, y: 20 }});
const [stage, anchor] = ["{stage}", "{anchor}"];
const views = new Map([[stage, new El(stage)], [anchor, new El(anchor, {{ x: 30, y: 60, width: 40, height: 20 }})]]);
const texts = [{first:?}, {answer:?}];
const readPackedBytes = (i) => (i < 0 ? null : new TextEncoder().encode(texts[i]));
const wasmExports = {{
  scion_host_actions: () => 0,
  scion_measured: (id, ...rect) => {{ log.push([String(id), ...rect]); return 1; }},
  scion_press: (id, down) => log.push([String(id), down]),
}};
{pump}
pumpHostActions();
const el = views.get(stage);
el.dispatchEvent(new Event("pointerdown"));
el.dispatchEvent(new Event("pointerup"));
el.dispatchEvent(new Event("pointerleave"));
console.log(JSON.stringify({{ log, warned, style: el.style }}));"#,
        stage = node_id_to_u64(stage),
        anchor = node_id_to_u64(anchor),
        pump = section(&js, "  const pumpHostActions =", "el.addEventListener(end, () => report(false));\n  };\n"),
    );
    let Some(out) = node_json(&script) else { return };
    let id = node_id_to_u64(stage).to_string();
    assert_eq!(
        out["log"],
        json!([
            { "left": 7, "top": 120, "behavior": "smooth" },
            [id, 20, 40, 40, 20],
            [id, 1],
            "frame",
            [id, 0],
            "frame"
        ])
    );
    assert_eq!(out["style"], json!({ "overflow": "hidden", "translate": "1px 2px" }));
    assert_eq!(out["warned"], json!(["RollText"]));
}

/// An agent drives an app through the bridge for hours. What nothing on this side plays must not
/// pile up, and what waits for a motion to end must hear that it did.
#[test]
fn the_bridge_plays_motion_out_and_keeps_none_of_it() {
    let ended = std::rc::Rc::new(std::cell::Cell::new(0));
    let heard = ended.clone();
    let mut bridge = WebBridge::new(WebDevicePreset::Phone375x812, false, |rt| {
        rt.build(|cx| {
            cx.screen(|cx| {
                let button = cx.button("Go").tag("go");
                let node = button.id();
                button.on_tap(move || {
                    let kind = scion_layout::motion::MotionKind::Shake;
                    scion_layout::motion::enqueue(scion_layout::motion::MotionCommand { node, kind, haptic: None });
                    let play = scion_core::motion::Play { id: scion_core::motion::PlayId::next(), tracks: Vec::new() };
                    let heard = heard.clone();
                    scion_core::on_play_end(play.id, move |_| heard.set(heard.get() + 1));
                    scion_core::motion::request(scion_core::motion::MotionRequest::Play(play));
                });
            });
        });
    });
    for _ in 0..10 {
        bridge.handle_tool("tap_node", &json!({ "tag": "go" }));
    }
    assert_eq!(scion_layout::motion::pending(), 0);
    assert_eq!(scion_core::motion::pending_requests(), 0);
    bridge.handle_tool("advance_clock", &json!({ "ms": 100 }));
    assert_eq!(ended.get(), 10);
}

/// What an app does when a motion ends runs in the guest during a motion frame. The page has to ask
/// for the result: with no timer waiting and nobody touching it, nothing else would.
#[test]
fn what_a_finished_motion_changes_is_shown_at_once() {
    let js = generate_web_loader_js("app.wasm", false);
    let script = format!(
        r#"
        const queue = [];
        const requestAnimationFrame = (f) => queue.push(f);
        const document = {{ hidden: false }};
        const applyMotionBuffer = () => {{}}, sendMotionInput = () => {{}}, decodeMutationOps = (b) => b;
        const readPackedBytes = (packed) => (packed ? [packed] : null);
        const shown = [];
        const applyOps = (ops) => shown.push(ops);
        const hasMotion = true;
        let motionScheduled = false, frames = 2, ended = false;
        const wasmExports = {{
            scion_motion_frame: () => (frames-- > 0 ? 1 : ((ended = true), 0)),
            scion_clock_pending: () => (ended ? 2 : 0),
            scion_advance_clock: () => {{ ended = false; return "the change"; }},
        }};
        {clock}
        {motion}
        requestMotionFrame();
        let t = 0;
        while (queue.length && t < 1000) queue.shift()((t += 16));
        console.log(JSON.stringify(shown));
        "#,
        clock = section(&js, "const hasClock =", "requestAnimationFrame(pumpClockFrame);\n  };\n"),
        motion = section(&js, "const pumpMotionFrame =", "requestAnimationFrame(pumpMotionFrame);\n  };\n"),
    );
    let Some(shown) = node_json(&script) else { return };
    assert_eq!(shown, json!([["the change"]]));
}
