//! `scion mcp`-compatible JSON bridge for driving a Project Scion app inside Browser Website View
//! (`inspect_tree`, `get_stores`, `get_viewport`, `set_viewport`, `tap_node`, `type_text`,
//! `advance_clock`).

use scion_core::{Insets, MotionHost, MutationOp, Runtime, Viewport, node_id_to_u64};
use scion_layout::{LayoutEngine, MockTextMeasurer};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Responsive mobile/tablet device preview presets offered by the Website View shell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WebDevicePreset {
    /// Compact iPhone (`375×812`, 3x DPR).
    Phone375x812,
    /// Modern iPhone Pro (`393×852`, 3x DPR).
    Phone393x852,
    /// Tablet 11" (`834×1194`, 2x DPR).
    Tablet834x1194,
}

impl WebDevicePreset {
    /// Parses a preset string (`"375x812"`, `"393x852"`, `"834x1194"`).
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "375x812" => Some(Self::Phone375x812),
            "393x852" => Some(Self::Phone393x852),
            "834x1194" => Some(Self::Tablet834x1194),
            _ => None,
        }
    }

    /// Converts this device preset + theme flag into a concrete [`Viewport`].
    pub fn viewport(self, dark_mode: bool) -> Viewport {
        match self {
            Self::Phone375x812 => Viewport {
                width: 375.0,
                height: 812.0,
                scale_factor: 3.0,
                font_scale: 1.0,
                dark_mode,
                safe_insets: Insets {
                    top: 47.0,
                    bottom: 34.0,
                    left: 0.0,
                    right: 0.0,
                },
                keyboard_height: 0.0,
                ..Viewport::default()
            },
            Self::Phone393x852 => Viewport {
                width: 393.0,
                height: 852.0,
                scale_factor: 3.0,
                font_scale: 1.0,
                dark_mode,
                safe_insets: Insets {
                    top: 59.0,
                    bottom: 34.0,
                    left: 0.0,
                    right: 0.0,
                },
                keyboard_height: 0.0,
                ..Viewport::default()
            },
            Self::Tablet834x1194 => Viewport {
                width: 834.0,
                height: 1194.0,
                scale_factor: 2.0,
                font_scale: 1.0,
                dark_mode,
                safe_insets: Insets {
                    top: 24.0,
                    bottom: 20.0,
                    left: 0.0,
                    right: 0.0,
                },
                keyboard_height: 0.0,
                ..Viewport::default()
            },
        }
    }
}

/// Live JS/JSON bridge wrapping a Scion [`Runtime`] + [`LayoutEngine`] with `scion mcp` tool parity.
pub struct WebBridge {
    runtime: Runtime,
    layout: LayoutEngine,
    measurer: MockTextMeasurer,
    /// Plays motion out on the bridge's own clock, unseen, so that what waits for one to end runs.
    motion: MotionHost,
    preset: WebDevicePreset,
    dark_mode: bool,
    pending_ops: Vec<MutationOp>,
}

impl WebBridge {
    /// Creates a new [`WebBridge`] initialized with `preset` and `builder`.
    pub fn new(
        preset: WebDevicePreset,
        dark_mode: bool,
        builder: impl FnOnce(&mut Runtime),
    ) -> Self {
        let mut runtime = Runtime::with_viewport(preset.viewport(dark_mode));
        builder(&mut runtime);
        let mut bridge = Self {
            runtime,
            layout: LayoutEngine::new(),
            measurer: MockTextMeasurer::new(),
            motion: MotionHost::new(),
            preset,
            dark_mode,
            pending_ops: Vec::new(),
        };
        bridge.pending_ops = bridge.flush_cycle();
        bridge
    }

    /// Drains all unconsumed [`MutationOp`]s emitted since the last flush.
    pub fn take_mutation_ops(&mut self) -> Vec<MutationOp> {
        std::mem::take(&mut self.pending_ops)
    }

    /// Switches the active mobile preview preset and recomputes snapped layout frames.
    pub fn set_preset(&mut self, preset: WebDevicePreset) -> Vec<MutationOp> {
        self.preset = preset;
        let vp = self.preset.viewport(self.dark_mode);
        self.runtime.set_viewport(vp);
        self.flush_cycle()
    }

    /// Toggles dark/light mode and recomputes responsive styles/frames.
    pub fn set_dark_mode(&mut self, dark_mode: bool) -> Vec<MutationOp> {
        self.dark_mode = dark_mode;
        let vp = self.preset.viewport(self.dark_mode);
        self.runtime.set_viewport(vp);
        self.flush_cycle()
    }

    /// Executes a `scion mcp`-compatible tool request encoded as JSON
    /// (`{"tool":"inspect_tree","arguments":{}}`) and returns a JSON response string.
    pub fn handle_command_json(&mut self, request_json: &str) -> String {
        let parsed: Value = match serde_json::from_str(request_json) {
            Ok(v) => v,
            Err(err) => {
                return json!({ "ok": false, "error": format!("invalid JSON: {err}") }).to_string();
            }
        };
        let tool = parsed
            .get("tool")
            .or_else(|| parsed.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let args = parsed
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));

        let result = self.handle_tool(tool, &args);
        result.to_string()
    }

    /// Executes a `scion mcp`-compatible browser agent tool directly.
    pub fn handle_tool(&mut self, tool: &str, args: &Value) -> Value {
        match tool {
            "inspect_tree" => json!({ "ok": true, "tree": self.snapshot_tree() }),
            "get_stores" => self.snapshot_stores(),
            "get_viewport" => json!({ "ok": true, "viewport": self.runtime.viewport() }),
            "set_viewport" => {
                let mut vp = self.runtime.viewport();
                if let Some(preset_name) = args.get("preset").and_then(Value::as_str)
                    && let Some(p) = WebDevicePreset::parse(preset_name) {
                        self.preset = p;
                        vp = p.viewport(self.dark_mode);
                    }
                if let Some(w) = args.get("width").and_then(Value::as_f64) {
                    vp.width = w as f32;
                }
                if let Some(h) = args.get("height").and_then(Value::as_f64) {
                    vp.height = h as f32;
                }
                if let Some(d) = args.get("dark_mode").and_then(Value::as_bool) {
                    self.dark_mode = d;
                    vp.dark_mode = d;
                }
                if let Some(fs) = args.get("font_scale").and_then(Value::as_f64) {
                    vp.font_scale = fs as f32;
                }
                if let Some(kb) = args.get("keyboard_height").and_then(Value::as_f64) {
                    vp.keyboard_height = kb as f32;
                }
                self.runtime.set_viewport(vp);
                let ops = self.flush_cycle();
                self.pending_ops.extend(ops);
                json!({ "ok": true, "viewport": self.runtime.viewport(), "tree": self.snapshot_tree() })
            }
            "tap_node" => {
                let target = self.resolve_target_node(args);
                let dispatched = target.is_some_and(|id| self.runtime.tap(id));
                let ops = self.flush_cycle();
                self.pending_ops.extend(ops);
                json!({
                    "ok": true,
                    "dispatched": dispatched,
                    "node_id": target.map(node_id_to_u64),
                    "tree": self.snapshot_tree(),
                })
            }
            "type_text" => {
                let text = args.get("text").and_then(Value::as_str).unwrap_or("");
                let target = self.resolve_target_node(args);
                let dispatched = target.is_some_and(|id| self.runtime.enter_text(id, text));
                let ops = self.flush_cycle();
                self.pending_ops.extend(ops);
                json!({
                    "ok": true,
                    "dispatched": dispatched,
                    "node_id": target.map(node_id_to_u64),
                    "tree": self.snapshot_tree(),
                })
            }
            "advance_clock" => {
                let ms = args.get("ms").and_then(Value::as_u64).unwrap_or(0);
                let fired = self.advance(ms);
                let ops = self.flush_cycle();
                self.pending_ops.extend(ops);
                json!({
                    "ok": true,
                    "now_ms": self.runtime.clock().now_ms(),
                    "fired_timers": fired,
                    "tree": self.snapshot_tree(),
                })
            }
            other => {
                json!({ "ok": false, "error": format!("unknown browser bridge tool '{other}'") })
            }
        }
    }

    fn flush_cycle(&mut self) -> Vec<MutationOp> {
        let mut ops = self.runtime.flush_mutations();
        if self.runtime.is_layout_dirty() {
            ops.extend(self.layout.compute(&mut self.runtime, &mut self.measurer));
        }
        // Motion holds a destroy back for the length of an exit. There is nobody here to look at one.
        self.motion.observe(&mut ops.clone());
        self.motion.drain_requests();
        // The mounters' own queue: effects that nothing waits for.
        drop(scion_layout::motion::drain());
        ops
    }

    /// Moves the clock on by `ms`, and with it, a displayed frame at a time, whatever is animating.
    fn advance(&mut self, ms: u64) -> Vec<scion_core::TimerId> {
        const FRAME_MS: u64 = 16;
        let mut fired = Vec::new();
        let mut frame = Vec::new();
        let mut left = ms;
        while left > 0 && !self.motion.is_idle() {
            let step = left.min(FRAME_MS);
            left -= step;
            fired.extend(self.runtime.advance_clock(step));
            let now = self.runtime.clock().now_ms() as f64 / 1000.0;
            self.motion.step(now, &mut frame);
            self.runtime.end_plays(self.motion.take_ended());
            self.motion.drain_requests();
        }
        fired.extend(self.runtime.advance_clock(left));
        self.runtime.end_plays(self.motion.take_ended());
        fired
    }

    fn resolve_target_node(&self, args: &Value) -> Option<scion_core::NodeId> {
        if let Some(raw_id) = args.get("node_id").and_then(Value::as_u64) {
            let id = scion_core::node_id_from_u64(raw_id);
            if self.runtime.get_node(id).is_some() {
                return Some(id);
            }
        }
        if let Some(tag) = args.get("tag").and_then(Value::as_str) {
            return self
                .runtime
                .nodes()
                .find(|(_, node)| node.tag.as_deref() == Some(tag))
                .map(|(id, _)| id);
        }
        if let (Some(x), Some(y)) = (
            args.get("x").and_then(Value::as_f64),
            args.get("y").and_then(Value::as_f64),
        ) {
            return self.layout.hit_test(&self.runtime, x as f32, y as f32);
        }
        None
    }

    fn snapshot_tree(&self) -> Value {
        let vp = self.runtime.viewport();
        let nodes: Vec<Value> = self
            .runtime
            .nodes()
            .map(|(id, node)| {
                let frame = self.layout.frame(id);
                json!({
                    "node_id": node_id_to_u64(id),
                    "kind": format!("{:?}", node.kind),
                    "tag": node.tag,
                    "text": node.shown_text(),
                    "value": node.control.map(|control| control.value),
                    "a11y_label": node.a11y_label,
                    "hidden": node.resolved_visibility(&vp).hidden,
                    "frame": frame.map(|f| json!({
                        "x": f.x, "y": f.y, "width": f.width, "height": f.height
                    })),
                })
            })
            .collect();
        json!({
            "viewport": vp,
            "node_count": nodes.len(),
            "nodes": nodes,
        })
    }

    fn snapshot_stores(&self) -> Value {
        #[cfg(debug_assertions)]
        {
            let stores = self.runtime.store_snapshots();
            let history = self.runtime.store_history();
            json!({
                "ok": true,
                "store_count": self.runtime.store_count(),
                "stores": stores,
                "history": history,
            })
        }
        #[cfg(not(debug_assertions))]
        {
            // An empty list would say that no store exists or that nothing has happened.
            json!({
                "ok": false,
                "status": "unsupported",
                "reason": "this page is a release build, and those hold no snapshots or history of stores; a debug build does",
                "store_count": self.runtime.store_count(),
                "stores": null,
                "history": null,
            })
        }
    }
}
