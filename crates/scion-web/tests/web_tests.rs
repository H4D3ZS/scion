use scion_core::{A11yRole, Bloc, Effect, Runtime};
use scion_web::{
    WebBridge, WebDevicePreset, generate_web_loader_js, generate_web_shell_html,
};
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
