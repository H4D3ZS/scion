//! `scion mcp` — JSON-RPC 2.0 stdio Model Context Protocol (MCP) server driving a live
//! headless `scion-core` + `scion-layout` runtime for Codex, Claude Code, and ACP clients.

use std::io::{BufRead, Write};

use scion_core::{
    EventKind, EventPayload, Insets, NodeId, Runtime, SwipeDirection, Viewport, node_id_from_u64,
    node_id_to_u64,
};
use scion_layout::{LayoutEngine, MockTextMeasurer};
use serde_json::{Value, json};

use crate::verify::run_verify_hello_lippie;

/// Live headless Project Scion MCP server handling JSON-RPC 2.0 requests (`initialize`,
/// `tools/list`, `tools/call`) against a `Runtime` + `LayoutEngine`.
pub struct McpServer {
    runtime: Runtime,
    layout: LayoutEngine,
    measurer: MockTextMeasurer,
}

impl Default for McpServer {
    fn default() -> Self {
        Self::new_hello_lippie()
    }
}

impl McpServer {
    /// Creates an [`McpServer`] pre-loaded with the `examples/hello-lippie` reference app.
    pub fn new_hello_lippie() -> Self {
        Self::with_builder(|rt| {
            let _ = hello_lippie::build_hello_lippie(rt);
        })
    }

    /// Creates an [`McpServer`] initialized with any `scion-core` UI builder closure.
    pub fn with_builder(builder: impl FnOnce(&mut Runtime)) -> Self {
        let mut runtime = Runtime::with_viewport(Viewport {
            width: 375.0,
            height: 812.0,
            scale_factor: 3.0,
            font_scale: 1.0,
            dark_mode: false,
            safe_insets: Insets {
                top: 47.0,
                bottom: 34.0,
                left: 0.0,
                right: 0.0,
            },
            keyboard_height: 0.0,
        });
        builder(&mut runtime);
        let _ = runtime.flush_mutations();

        let mut layout = LayoutEngine::new();
        let mut measurer = MockTextMeasurer::new();
        let _ = layout.compute(&mut runtime, &mut measurer);

        Self {
            runtime,
            layout,
            measurer,
        }
    }

    /// Runs the blocking JSON-RPC 2.0 line-delimited stdio loop until EOF.
    pub fn run_stdio(&mut self) -> Result<(), String> {
        let stdin = std::io::stdin();
        let stdout = std::io::stdout();
        let mut out = stdout.lock();

        for line in stdin.lock().lines() {
            let line = line.map_err(|e| format!("stdin read error: {e}"))?;
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let req: Value = match serde_json::from_str(trimmed) {
                Ok(v) => v,
                Err(err) => {
                    let resp = json!({
                        "jsonrpc": "2.0",
                        "id": Value::Null,
                        "error": { "code": -32700, "message": format!("parse error: {err}") }
                    });
                    writeln!(out, "{resp}").map_err(|e| e.to_string())?;
                    out.flush().map_err(|e| e.to_string())?;
                    continue;
                }
            };
            if let Some(resp) = self.handle_request(&req) {
                writeln!(out, "{resp}").map_err(|e| e.to_string())?;
                out.flush().map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }

    /// Handles a single JSON-RPC 2.0 message, returning `Some(response)` for requests and
    /// `None` for notifications.
    pub fn handle_request(&mut self, req: &Value) -> Option<Value> {
        let id = req.get("id").cloned();
        let method = req.get("method").and_then(Value::as_str).unwrap_or("");
        let params = req.get("params").cloned().unwrap_or(Value::Null);

        // Notifications have no `id` and expect no response.
        if id.is_none() && method.starts_with("notifications/") {
            return None;
        }
        let id = id.unwrap_or(Value::Null);

        match method {
            "initialize" => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": "2024-11-05",
                    "capabilities": {
                        "tools": {}
                    },
                    "serverInfo": {
                        "name": "scion-mcp",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }
            })),
            "ping" => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {}
            })),
            "tools/list" => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "tools": tool_definitions()
                }
            })),
            "tools/call" => {
                let name = params
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let args = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                match self.dispatch_tool(name, &args) {
                    Ok(payload) => {
                        let text = serde_json::to_string_pretty(&payload)
                            .unwrap_or_else(|_| payload.to_string());
                        Some(json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": {
                                "content": [{ "type": "text", "text": text }],
                                "structuredContent": payload,
                                "isError": false
                            }
                        }))
                    }
                    Err(err) => Some(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "content": [{ "type": "text", "text": err }],
                            "isError": true
                        }
                    })),
                }
            }
            _ => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": {
                    "code": -32601,
                    "message": format!("method not found: {method}")
                }
            })),
        }
    }

    fn dispatch_tool(&mut self, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "inspect_tree" => Ok(self.tool_inspect_tree()),
            "get_signals" => Ok(self.tool_get_signals()),
            "get_stores" => Ok(self.tool_get_stores()),
            "get_viewport" => Ok(self.tool_get_viewport()),
            "set_viewport" => self.tool_set_viewport(args),
            "advance_clock" => self.tool_advance_clock(args),
            "tap_node" => self.tool_tap_node(args),
            "type_text" => self.tool_type_text(args),
            "focus_node" => self.tool_focus_node(args),
            "submit_input" => self.tool_submit_input(args),
            "long_press_node" => self.tool_long_press_node(args),
            "swipe_node" => self.tool_swipe_node(args),
            "trigger_refresh" => self.tool_trigger_refresh(args),
            "run_verify" => {
                let report = run_verify_hello_lippie();
                serde_json::to_value(report).map_err(|e| e.to_string())
            }
            other => Err(format!("unknown MCP tool '{other}'")),
        }
    }

    fn flush_runtime_and_layout(&mut self) -> usize {
        let core_ops = self.runtime.flush_mutations();
        let layout_ops = if self.runtime.is_layout_dirty() || !core_ops.is_empty() {
            self.layout.compute(&mut self.runtime, &mut self.measurer)
        } else {
            Vec::new()
        };
        core_ops.len() + layout_ops.len()
    }

    fn resolve_target_node(&self, args: &Value) -> Result<NodeId, String> {
        if let Some(raw_id) = args.get("node_id").and_then(Value::as_u64) {
            let id = node_id_from_u64(raw_id);
            if self.runtime.get_node(id).is_some() {
                return Ok(id);
            }
            return Err(format!("node_id {raw_id} not found in active arena"));
        }
        if let Some(tag) = args.get("tag").and_then(Value::as_str) {
            if let Some((id, _)) = self
                .runtime
                .nodes()
                .find(|(_, node)| node.tag.as_deref() == Some(tag))
            {
                return Ok(id);
            }
            return Err(format!("no node found with tag '{tag}'"));
        }
        if let (Some(x), Some(y)) = (
            args.get("x").and_then(Value::as_f64),
            args.get("y").and_then(Value::as_f64),
        ) {
            return self
                .layout
                .hit_test(&self.runtime, x as f32, y as f32)
                .ok_or_else(|| format!("no visible node hit at ({x}, {y})"));
        }
        Err("specify `node_id`, `tag`, or (`x`, `y`)".to_string())
    }

    fn tool_inspect_tree(&self) -> Value {
        let mut nodes = Vec::new();
        if let Some(root) = self.runtime.root() {
            self.collect_tree_json(root, &mut nodes);
        }
        json!({
            "root_id": self.runtime.root().map(node_id_to_u64),
            "node_count": nodes.len(),
            "nodes": nodes
        })
    }

    fn collect_tree_json(&self, id: NodeId, out: &mut Vec<Value>) {
        let Some(node) = self.runtime.get_node(id) else {
            return;
        };
        let frame = self.layout.frame(id).or(node.frame).map(|f| {
            json!({
                "x": f.x,
                "y": f.y,
                "width": f.width,
                "height": f.height
            })
        });
        let content_size = self
            .layout
            .content_size(id)
            .or(node.content_size)
            .map(|s| json!({ "width": s.width, "height": s.height }));
        let events: Vec<String> = node
            .event_handlers
            .keys()
            .map(|k| format!("{k:?}"))
            .collect();

        out.push(json!({
            "node_id": node_id_to_u64(id),
            "kind": format!("{:?}", node.kind),
            "tag": node.tag,
            "parent_id": node.parent.map(node_id_to_u64),
            "children": node.children.iter().copied().map(node_id_to_u64).collect::<Vec<_>>(),
            "text": node.text,
            "hidden": node.visibility.hidden,
            "opacity": node.visibility.opacity,
            "events": events,
            "frame": frame,
            "content_size": content_size
        }));

        for &child in &node.children {
            self.collect_tree_json(child, out);
        }
    }

    fn tool_get_signals(&self) -> Value {
        let texts: Vec<Value> = self
            .runtime
            .nodes()
            .filter_map(|(id, node)| {
                node.text.as_ref().map(|t| {
                    json!({
                        "node_id": node_id_to_u64(id),
                        "tag": node.tag,
                        "kind": format!("{:?}", node.kind),
                        "text": t
                    })
                })
            })
            .collect();

        json!({
            "signal_count": self.runtime.signal_count(),
            "dirty_nodes": self.runtime.dirty_nodes().into_iter().map(node_id_to_u64).collect::<Vec<_>>(),
            "clock_now_ms": self.runtime.clock().now_ms(),
            "pending_timers": self.runtime.clock().pending_count(),
            "text_nodes": texts
        })
    }

    fn tool_get_stores(&self) -> Value {
        #[cfg(debug_assertions)]
        let (stores, history) = (
            self.runtime.store_snapshots(),
            self.runtime.store_history(),
        );
        #[cfg(not(debug_assertions))]
        let (stores, history): (Vec<Value>, Vec<Value>) = (Vec::new(), Vec::new());

        json!({
            "store_count": self.runtime.store_count(),
            "clock_now_ms": self.runtime.clock().now_ms(),
            "pending_timers": self.runtime.clock().pending_count(),
            "stores": stores,
            "history": history
        })
    }

    fn tool_get_viewport(&self) -> Value {
        let vp = self.runtime.viewport();
        json!({
            "width": vp.width,
            "height": vp.height,
            "scale_factor": vp.scale_factor,
            "font_scale": vp.font_scale,
            "dark_mode": vp.dark_mode,
            "size_class": format!("{:?}", vp.size_class()),
            "safe_insets": {
                "top": vp.safe_insets.top,
                "bottom": vp.safe_insets.bottom,
                "left": vp.safe_insets.left,
                "right": vp.safe_insets.right
            },
            "keyboard_height": vp.keyboard_height
        })
    }

    fn tool_set_viewport(&mut self, args: &Value) -> Result<Value, String> {
        let mut vp = self.runtime.viewport();
        if let Some(w) = args.get("width").and_then(Value::as_f64) {
            vp.width = w as f32;
        }
        if let Some(h) = args.get("height").and_then(Value::as_f64) {
            vp.height = h as f32;
        }
        if let Some(s) = args.get("scale_factor").and_then(Value::as_f64) {
            vp.scale_factor = s as f32;
        }
        if let Some(fs) = args.get("font_scale").and_then(Value::as_f64) {
            vp.font_scale = fs as f32;
        }
        if let Some(dm) = args.get("dark_mode").and_then(Value::as_bool) {
            vp.dark_mode = dm;
        }
        if let Some(kb) = args.get("keyboard_height").and_then(Value::as_f64) {
            vp.keyboard_height = kb as f32;
        }

        self.runtime.set_viewport(vp);
        let mutation_count = self.flush_runtime_and_layout();
        Ok(json!({
            "viewport": self.tool_get_viewport(),
            "mutation_count": mutation_count
        }))
    }

    fn tool_advance_clock(&mut self, args: &Value) -> Result<Value, String> {
        let ms = args
            .get("ms")
            .and_then(Value::as_u64)
            .ok_or("advance_clock requires integer `ms`")?;
        let fired = self.runtime.advance_clock(ms);
        let mutation_count = self.flush_runtime_and_layout();
        Ok(json!({
            "now_ms": self.runtime.clock().now_ms(),
            "fired_timers": fired.into_iter().map(|t| t.0).collect::<Vec<_>>(),
            "mutation_count": mutation_count
        }))
    }

    fn tool_tap_node(&mut self, args: &Value) -> Result<Value, String> {
        let id = self.resolve_target_node(args)?;
        let handler_id = self
            .runtime
            .get_node(id)
            .and_then(|n| n.event_handlers.get(&EventKind::Tap).copied())
            .ok_or_else(|| format!("node {} has no Tap handler bound", node_id_to_u64(id)))?;

        let dispatched = self.runtime.dispatch_event(handler_id, EventPayload::Click);
        let mutation_count = self.flush_runtime_and_layout();
        Ok(json!({
            "node_id": node_id_to_u64(id),
            "dispatched": dispatched,
            "mutation_count": mutation_count,
            "tree": self.tool_inspect_tree()
        }))
    }

    fn tool_type_text(&mut self, args: &Value) -> Result<Value, String> {
        let id = self.resolve_target_node(args)?;
        let text = args
            .get("text")
            .and_then(Value::as_str)
            .ok_or("type_text requires string `text`")?
            .to_string();
        let handler_id = self
            .runtime
            .get_node(id)
            .and_then(|n| n.event_handlers.get(&EventKind::TextChanged).copied())
            .ok_or_else(|| {
                format!(
                    "node {} has no TextChanged handler bound",
                    node_id_to_u64(id)
                )
            })?;

        let dispatched = self
            .runtime
            .dispatch_event(handler_id, EventPayload::Text(text.clone()));
        let mutation_count = self.flush_runtime_and_layout();
        Ok(json!({
            "node_id": node_id_to_u64(id),
            "text": text,
            "dispatched": dispatched,
            "mutation_count": mutation_count,
            "tree": self.tool_inspect_tree()
        }))
    }

    fn dispatch_bound_event(
        &mut self,
        id: NodeId,
        event: EventKind,
        payload: EventPayload,
        missing: &str,
    ) -> Result<bool, String> {
        let handler_id = self
            .runtime
            .get_node(id)
            .and_then(|n| n.event_handlers.get(&event).copied())
            .ok_or_else(|| format!("node {} has no {missing} handler bound", node_id_to_u64(id)))?;
        Ok(self.runtime.dispatch_event(handler_id, payload))
    }

    fn tool_focus_node(&mut self, args: &Value) -> Result<Value, String> {
        let id = self.resolve_target_node(args)?;
        self.runtime.focus(id);
        // Deliver the native focus-changed edge to any bound handler as well.
        let dispatched = self
            .runtime
            .get_node(id)
            .and_then(|n| n.event_handlers.get(&EventKind::FocusChanged).copied())
            .map(|h| self.runtime.dispatch_event(h, EventPayload::Focus(true)))
            .unwrap_or(false);
        let mutation_count = self.flush_runtime_and_layout();
        Ok(json!({
            "node_id": node_id_to_u64(id),
            "focused_node": self.runtime.focused_node().map(node_id_to_u64),
            "handler_dispatched": dispatched,
            "mutation_count": mutation_count,
            "tree": self.tool_inspect_tree()
        }))
    }

    fn tool_submit_input(&mut self, args: &Value) -> Result<Value, String> {
        let id = self.resolve_target_node(args)?;
        let dispatched =
            self.dispatch_bound_event(id, EventKind::Submit, EventPayload::Empty, "Submit")?;
        let mutation_count = self.flush_runtime_and_layout();
        Ok(json!({
            "node_id": node_id_to_u64(id),
            "dispatched": dispatched,
            "mutation_count": mutation_count,
            "tree": self.tool_inspect_tree()
        }))
    }

    fn tool_long_press_node(&mut self, args: &Value) -> Result<Value, String> {
        let id = self.resolve_target_node(args)?;
        let dispatched =
            self.dispatch_bound_event(id, EventKind::LongPress, EventPayload::Empty, "LongPress")?;
        let mutation_count = self.flush_runtime_and_layout();
        Ok(json!({
            "node_id": node_id_to_u64(id),
            "dispatched": dispatched,
            "mutation_count": mutation_count,
            "tree": self.tool_inspect_tree()
        }))
    }

    fn tool_swipe_node(&mut self, args: &Value) -> Result<Value, String> {
        let id = self.resolve_target_node(args)?;
        let direction = match args.get("direction").and_then(Value::as_str) {
            Some("left") => SwipeDirection::Left,
            Some("right") => SwipeDirection::Right,
            Some("up") => SwipeDirection::Up,
            Some("down") => SwipeDirection::Down,
            _ => return Err("swipe_node requires `direction` of left|right|up|down".to_string()),
        };
        let dispatched = self.dispatch_bound_event(
            id,
            EventKind::Swipe,
            EventPayload::Swipe(direction),
            "Swipe",
        )?;
        let mutation_count = self.flush_runtime_and_layout();
        Ok(json!({
            "node_id": node_id_to_u64(id),
            "direction": format!("{direction:?}").to_lowercase(),
            "dispatched": dispatched,
            "mutation_count": mutation_count,
            "tree": self.tool_inspect_tree()
        }))
    }

    fn tool_trigger_refresh(&mut self, args: &Value) -> Result<Value, String> {
        let id = self.resolve_target_node(args)?;
        let dispatched =
            self.dispatch_bound_event(id, EventKind::Refresh, EventPayload::Empty, "Refresh")?;
        let mutation_count = self.flush_runtime_and_layout();
        Ok(json!({
            "node_id": node_id_to_u64(id),
            "dispatched": dispatched,
            "mutation_count": mutation_count,
            "tree": self.tool_inspect_tree()
        }))
    }
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "inspect_tree",
            "description": "Inspect the live Scion UI arena with NodeIds, WidgetKinds, tags, text, visibility, and DPI-snapped frames.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        },
        {
            "name": "get_signals",
            "description": "Read reactive signal count, dirty NodeIds, VirtualClock timestamp, and current text node values.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        },
        {
            "name": "get_stores",
            "description": "Inspect registered BLoC Stores, current debug state snapshots, and recent event transition history (debug builds).",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        },
        {
            "name": "get_viewport",
            "description": "Read the current responsive Viewport (width, height, scale_factor, font_scale, dark_mode, safe_insets, keyboard_height).",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        },
        {
            "name": "set_viewport",
            "description": "Resize the Viewport or toggle dark_mode / font_scale / keyboard_height and immediately recompute taffy layout.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "width": { "type": "number" },
                    "height": { "type": "number" },
                    "scale_factor": { "type": "number" },
                    "font_scale": { "type": "number" },
                    "dark_mode": { "type": "boolean" },
                    "keyboard_height": { "type": "number" }
                }
            }
        },
        {
            "name": "advance_clock",
            "description": "Fast-forward VirtualClock by `ms` milliseconds in 0ms wall time, firing scheduled timers and debouncers deterministically.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "ms": { "type": "integer", "minimum": 0 }
                },
                "required": ["ms"]
            }
        },
        {
            "name": "tap_node",
            "description": "Dispatch a native Tap event to a node by `node_id`, `tag`, or (`x`, `y`) hit-test coordinates and flush reactive + layout diffs.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "node_id": { "type": "integer" },
                    "tag": { "type": "string" },
                    "x": { "type": "number" },
                    "y": { "type": "number" }
                }
            }
        },
        {
            "name": "type_text",
            "description": "Dispatch a TextChanged event to a TextInput node by `node_id` or `tag` and flush reactive + layout diffs.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "node_id": { "type": "integer" },
                    "tag": { "type": "string" },
                    "text": { "type": "string" }
                },
                "required": ["text"]
            }
        },
        {
            "name": "focus_node",
            "description": "Move native input focus to a TextInput node by `node_id` or `tag`, emitting SetFocus and delivering any FocusChanged handler, then flush diffs.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "node_id": { "type": "integer" },
                    "tag": { "type": "string" }
                }
            }
        },
        {
            "name": "submit_input",
            "description": "Dispatch a keyboard Submit / return-key event to a TextInput node by `node_id` or `tag` and flush diffs.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "node_id": { "type": "integer" },
                    "tag": { "type": "string" }
                }
            }
        },
        {
            "name": "long_press_node",
            "description": "Dispatch a LongPress gesture to a node by `node_id` or `tag` and flush diffs.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "node_id": { "type": "integer" },
                    "tag": { "type": "string" }
                }
            }
        },
        {
            "name": "swipe_node",
            "description": "Dispatch a directional Swipe gesture (`direction`: left|right|up|down) to a node by `node_id` or `tag` and flush diffs.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "node_id": { "type": "integer" },
                    "tag": { "type": "string" },
                    "direction": { "type": "string", "enum": ["left", "right", "up", "down"] }
                },
                "required": ["direction"]
            }
        },
        {
            "name": "trigger_refresh",
            "description": "Trigger pull-to-refresh on a ScrollView / LazyList node by `node_id` or `tag` and flush diffs.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "node_id": { "type": "integer" },
                    "tag": { "type": "string" }
                }
            }
        },
        {
            "name": "run_verify",
            "description": "Run the autonomous multi-viewport (375pt/680pt/834pt, light/dark, 1.0x/1.5x font_scale) and 42-case parity conformance audit.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }
    ])
}
