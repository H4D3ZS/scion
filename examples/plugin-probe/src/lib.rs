//! `plugin-probe` — one screen over one native plugin, to see on a device what crosses the plugin bridge.
//!
//! It asks `device-power` for the battery, keeps the screen on and watches the power state, and shows and
//! logs how each of them ended. The crate of the plugin is in `.scion/plugins/`, as `scion plugin add
//! device-power` wrote it, so what runs here is what an app gets. `docs/evidence/framework-09/plugin-bridge/`
//! has what it said on a device, and what it said when its adapter lacked a method and when it was not there.

#![deny(unsafe_code)]

use scion::prelude::*;
use scion_plugin_device_power::{DevicePowerPlugin, NativeFailure};

/// The nodes of the screen that a test reads or taps.
#[derive(Default)]
pub struct ProbeHandles {
    /// How the plugin as a whole stands in this build.
    pub linked: NodeId,
    /// How `battery_state` ended.
    pub battery: NodeId,
    /// How `keep_awake` ended.
    pub awake: NodeId,
    /// What `watch_power_state` said last, and how often it has.
    pub watch: NodeId,
    /// Asks for the battery again.
    pub again: NodeId,
    /// Lets the screen sleep again.
    pub sleep: NodeId,
    /// Drops the stream.
    pub stop: NodeId,
}

/// Has the plugin's two tables compared when the app starts.
pub fn on_launch() {
    DevicePowerPlugin::declare();
}

/// Builds the screen over the plugin of this app.
pub fn build_probe(rt: &mut Runtime) -> ProbeHandles {
    build_over(rt, DevicePowerPlugin::linked())
}

/// The app's root, under the name `scion verify` looks for.
pub fn build_app(rt: &mut Runtime) {
    let _ = build_probe(rt);
}

/// [`build_probe`] over `plugin`, which a test writes.
pub fn build_over(rt: &mut Runtime, plugin: Result<DevicePowerPlugin, NativeFailure>) -> ProbeHandles {
    let mut handles = ProbeHandles::default();
    rt.build(|cx| {
        let waiting = || String::from("waiting");
        let (battery, awake, watch) = (cx.use_state(waiting()), cx.use_state(waiting()), cx.use_state(waiting()));
        let watching = cx.use_state(true);
        let wanted = cx.use_state((0_u32, true));
        let linked = match &plugin {
            Ok(plugin) => {
                let support = plugin.support();
                let gaps: Vec<String> = support.gaps().iter().map(|gap| format!("{}={}", gap.name, gap.failure.text())).collect();
                format!("linked, {} gaps {}", gaps.len(), gaps.join("; "))
            }
            Err(failure) => failure.text(),
        };
        say("linked", &linked);

        cx.screen(|cx| {
            cx.vstack(|cx| {
                let linked = cx.text(format!("plugin: {linked}")).test_id("probe.linked").id();
                let line = |cx: &mut UiContext<'_>, name: &'static str, said: Signal<String>| {
                    cx.reactive_text(move || format!("{name}: {}", said.get())).test_id(format!("probe.{name}")).id()
                };
                let battery_line = line(cx, "battery_state", battery);
                let awake_line = line(cx, "keep_awake", awake);
                let watch_line = line(cx, "watch_power_state", watch);
                let again = cx.button("Read again").test_id("probe.again").min_height(48.0).on_tap(move || wanted.update(|w| w.0 += 1)).id();
                let sleep = cx.button("Let it sleep").test_id("probe.sleep").min_height(48.0).on_tap(move || wanted.update(|w| w.1 = false)).id();
                let stop = cx.button("Stop watching").test_id("probe.stop").min_height(48.0).on_tap(move || watching.set(false)).id();

                if let Ok(plugin) = plugin {
                    ask(cx, &plugin, wanted, battery, awake);
                    listen(cx, plugin, watching, watch);
                }
                handles = ProbeHandles { linked, battery: battery_line, awake: awake_line, watch: watch_line, again, sleep, stop };
            })
            .padding(Insets { top: 16.0, bottom: 16.0, left: 16.0, right: 16.0 })
            .gap(12.0)
            .id();
        })
        .id();
    });
    handles
}

/// Calls both methods, and again when `wanted` changes.
fn ask(cx: &mut UiContext<'_>, plugin: &DevicePowerPlugin, wanted: Signal<(u32, bool)>, battery: Signal<String>, awake: Signal<String>) {
    let read = plugin.clone();
    cx.keyed(ContainerKind::VStack, move || vec![wanted.with(|w| w.0)], move |cx, _: &u32| {
        let read = read.clone();
        cx.spawn(async move {
            let end = read.battery_state().await.map(|power| shown(power.level, power.charging, power.low_power, &power.thermal));
            battery.set(report("battery_state", end));
        });
        cx.view(|_| {})
    });
    let keep = plugin.clone();
    cx.keyed(ContainerKind::VStack, move || vec![wanted.with(|w| w.1)], move |cx, on: &bool| {
        let (keep, on) = (keep.clone(), *on);
        cx.spawn(async move {
            let end = keep.keep_awake(on).await.map(|()| format!("on={on}"));
            awake.set(report("keep_awake", end));
        });
        cx.view(|_| {})
    });
}

/// Watches the power state while `watching`. The stream belongs to a task of the child, and ends with it.
fn listen(cx: &mut UiContext<'_>, plugin: DevicePowerPlugin, watching: Signal<bool>, watch: Signal<String>) {
    cx.keyed(ContainerKind::VStack, move || if watching.get() { vec![0_u8] } else { Vec::new() }, move |cx, _: &u8| {
        let plugin = plugin.clone();
        cx.spawn(async move {
            let mut events = plugin.watch_power_state();
            let mut count = 0_u32;
            while let Some(event) = events.next().await {
                count += 1;
                let end = event.map(|power| {
                    format!("event {count} {}", shown(power.level, power.charging, power.low_power, &power.thermal))
                });
                watch.set(report("watch_power_state", end));
            }
            say("watch_power_state", "over");
        });
        cx.view(|_| {})
    });
}

fn shown(level: Option<f64>, charging: bool, low_power: bool, thermal: &str) -> String {
    let level = level.map_or_else(|| "unknown".to_string(), |level| format!("{level:.2}"));
    format!("level={level} charging={charging} low_power={low_power} thermal={thermal}")
}

/// How a call ended, in the words of the six states.
fn report(method: &str, end: Result<String, NativeFailure>) -> String {
    let line = end.map_or_else(|failure| failure.text(), |value| format!("passed {value}"));
    say(method, &line);
    line
}

/// A line in the system's log. Android throws away what a process prints, and an app of safe Rust has no other
/// way in than the `log` command that is on every device.
fn say(what: &str, line: &str) {
    let line = format!("pid={} {what}: {line}", std::process::id());
    #[cfg(target_os = "android")]
    let _ = std::process::Command::new("/system/bin/log").args(["-t", "PluginProbe", &line]).status();
    #[cfg(not(target_os = "android"))]
    println!("{line}");
}

scion::android_entry!(build_app, launch = on_launch);

#[cfg(test)]
mod tests {
    use super::*;
    use scion_plugin_device_power::{ScriptedNative, json};

    fn shown_by(rt: &Runtime, node: NodeId) -> String {
        rt.get_node(node).and_then(|node| node.text.clone()).unwrap_or_default()
    }

    fn tap(rt: &mut Runtime, node: NodeId) {
        let handler = rt.get_node(node).and_then(|node| node.event_handlers.get(&EventKind::Tap).copied()).unwrap();
        assert!(rt.dispatch_event(handler, EventPayload::Click));
        // The first builds the child, whose task asks the host for the second, which runs it.
        rt.flush_mutations();
        rt.flush_mutations();
    }

    /// The screen over `native`, after what it asked has been answered.
    fn screen(native: ScriptedNative) -> (Runtime, ProbeHandles, std::sync::Arc<ScriptedNative>) {
        let (plugin, native) = DevicePowerPlugin::scripted(native);
        let mut rt = Runtime::new();
        let handles = build_over(&mut rt, Ok(plugin));
        rt.flush_mutations();
        (rt, handles, native)
    }

    fn answering() -> ScriptedNative {
        ScriptedNative::new()
            .answers("battery_state", json!({ "level": 0.57, "charging": true, "low_power": false, "thermal": "nominal" }))
            .answers("keep_awake", json!(null))
            .stays_open("watch_power_state")
    }

    #[test]
    fn each_answer_is_shown_and_the_stream_ends_with_its_child() {
        let (mut rt, handles, native) = screen(answering());
        assert_eq!(shown_by(&rt, handles.battery), "battery_state: passed level=0.57 charging=true low_power=false thermal=nominal");
        assert_eq!(shown_by(&rt, handles.awake), "keep_awake: passed on=true");
        assert!(native.emit("watch_power_state", json!({ "level": null, "charging": false, "low_power": true, "thermal": "serious" })));
        rt.flush_mutations();
        assert_eq!(shown_by(&rt, handles.watch), "watch_power_state: passed event 1 level=unknown charging=false low_power=true thermal=serious");
        tap(&mut rt, handles.stop);
        assert_eq!(native.cancelled(), ["watch_power_state"]);
        tap(&mut rt, handles.sleep);
        assert_eq!(native.calls().last().unwrap(), &("keep_awake".to_string(), json!({ "on": false })));
    }

    #[test]
    fn a_method_the_adapter_lacks_is_unsupported_and_never_asked() {
        let (rt, handles, native) = screen(answering().without("battery_state"));
        assert!(shown_by(&rt, handles.battery).starts_with("battery_state: unsupported (method_missing)"));
        assert_eq!(shown_by(&rt, handles.awake), "keep_awake: passed on=true");
        assert!(native.calls().iter().all(|(method, _)| method != "battery_state"));
    }

    #[test]
    fn without_a_native_half_everything_is_blocked() {
        let mut rt = Runtime::new();
        let handles = build_probe(&mut rt);
        rt.flush_mutations();
        assert!(shown_by(&rt, handles.linked).starts_with("plugin: blocked ("));
        assert_eq!(shown_by(&rt, handles.battery), "battery_state: waiting");
    }
}
