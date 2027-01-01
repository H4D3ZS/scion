//! `scion mcp` — JSON-RPC 2.0 stdio Model Context Protocol (MCP) server driving a live
//! headless `scion-core` + `scion-layout` runtime for Codex, Claude Code, and ACP clients.

mod app;

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};

use scion_core::{
    EventKind, EventPayload, Insets, NodeId, Runtime, SwipeDirection, UiNode, Viewport, node_id_from_u64, node_id_to_u64,
};
use scion_layout::{LayoutEngine, MockTextMeasurer};
use serde_json::{Value, json};

use crate::check::{run_check, run_check_strict, run_check_strict_read_only};
use crate::{compact, redact};
use crate::verify::{
    is_framework_checkout, run_verify_hello_lippie, run_verify_hello_lippie_on_screen,
    run_verify_project,
};
use crate::{context_native, context_scope, intelligence, task_context};
use crate::workspace::Workspace;

pub use app::serve_app;

/// Returns `true` if `host` is a loopback address (`127.0.0.1`, `::1`, or `localhost`).
///
/// `scion mcp` / `scion web dev` bind to loopback by default; a non-loopback `--host` is treated
/// as remotely reachable and therefore requires a bearer session token.
pub fn is_loopback_host(host: &str) -> bool {
    let h = host.trim();
    h.eq_ignore_ascii_case("localhost")
        || h.parse::<std::net::IpAddr>()
            .map(|ip| ip.is_loopback())
            .unwrap_or(false)
}

/// Why a request to a server without a token is refused: any web page can reach a loopback port, so
/// only what a page cannot send is accepted.
fn browser_request(head: &str) -> Option<&'static str> {
    let header = |wanted: &str| {
        head.lines().skip(1).find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.trim().eq_ignore_ascii_case(wanted).then(|| value.trim())
        })
    };
    if header("origin").is_some() {
        return Some("requests from web pages (with an Origin header) are not accepted");
    }
    // A page whose own name resolves to this machine still sends that name.
    let local = |host: &str| {
        let name = match host.strip_prefix('[') {
            Some(v6) => v6.split(']').next().unwrap_or_default(),
            None => host.split(':').next().unwrap_or_default(),
        };
        is_loopback_host(name)
    };
    if !header("host").is_some_and(local) {
        return Some("the Host header must name this machine's loopback address");
    }
    let json = |value: &str| value.split(';').next().unwrap_or_default().trim().eq_ignore_ascii_case("application/json");
    if !header("content-type").is_some_and(json) {
        return Some("the Content-Type must be application/json");
    }
    None
}

/// Live headless Project Scion MCP server handling JSON-RPC 2.0 requests (`initialize`,
/// `tools/list`, `tools/call`) against a `Runtime` + `LayoutEngine`.
pub struct McpServer {
    runtime: Runtime,
    layout: LayoutEngine,
    measurer: MockTextMeasurer,
    /// Project the workspace tools (`search`, `patch_apply`, `scion_check`, `scion_verify`)
    /// operate on; `None` leaves only the live-runtime tools available.
    workspace: Option<Workspace>,
    /// What no answer may repeat: the passwords and tokens in this process's environment, and what was typed into a masked field.
    secrets: Vec<String>,
    /// In the process of a user's app: how it is built.
    own: Option<app::Own>,
    /// In the server: the process of the user's app, once a tool asked for it, and where it keeps its data.
    running: Option<app::Running>,
    app_data: Option<crate::temp_dir::TempDirGuard>,
    /// Whether that app's requests may leave this computer.
    network_allowed: bool,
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
            let _ = crate::reference_app::build_hello_lippie(rt);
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
            ..Viewport::default()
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
            workspace: None,
            secrets: redact::environment_secrets(),
            own: None,
            running: None,
            app_data: None,
            network_allowed: false,
        }
    }

    /// Attaches the project directory the workspace tools may read and (unless the workspace
    /// is read-only) patch. Paths in tool calls are relative to its root and confined to it.
    #[must_use]
    pub fn with_workspace(mut self, workspace: Workspace) -> Self {
        self.workspace = Some(workspace);
        self
    }

    fn workspace(&self) -> Result<&Workspace, String> {
        self.workspace
            .as_ref()
            .ok_or_else(|| "no workspace root: start `scion mcp --root <dir>`".to_string())
    }

    /// Runs the blocking JSON-RPC 2.0 line-delimited stdio loop until EOF.
    pub fn run_stdio(&mut self) -> Result<(), String> {
        let stdout = std::io::stdout();
        let mut out = stdout.lock();

        for line in crate::build_lock::cancellable_requests() {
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

    /// Serves the MCP JSON-RPC API over HTTP/1.1 (one JSON-RPC message per `POST` body).
    ///
    /// When `required_token` is `Some`, every request must carry a matching
    /// `Authorization: Bearer <token>` header or it is rejected with `401 Unauthorized`. A
    /// non-loopback `host` must always pass a token (see [`is_loopback_host`]). Without one, requests
    /// that a web page could have made are rejected with `403 Forbidden`. Blocks forever,
    /// handling one connection at a time (dev server; not for production traffic).
    pub fn serve_http(
        &mut self,
        host: &str,
        port: u16,
        required_token: Option<String>,
    ) -> Result<(), String> {
        let listener = TcpListener::bind((host, port))
            .map_err(|e| format!("failed to bind {host}:{port}: {e}"))?;
        for stream in listener.incoming() {
            let mut stream = match stream {
                Ok(s) => s,
                Err(_) => continue,
            };
            let Some(raw) = read_http_request(&mut stream) else {
                continue;
            };
            let _watch = crate::build_lock::DisconnectWatch::new(&stream);
            let response = self.handle_http_request(&raw, required_token.as_deref());
            let _ = stream.write_all(&response);
            let _ = stream.flush();
        }
        Ok(())
    }

    /// Parses one raw HTTP/1.1 request, enforces bearer auth when `required_token` is `Some`, and
    /// returns the full HTTP response bytes. Pure (no I/O) so auth + dispatch are unit-testable.
    pub fn handle_http_request(&mut self, raw: &[u8], required_token: Option<&str>) -> Vec<u8> {
        let text = String::from_utf8_lossy(raw);
        let (head, body) = match text.split_once("\r\n\r\n") {
            Some((h, b)) => (h, b),
            None => (text.as_ref(), ""),
        };

        // Bearer authentication: reject any request lacking the exact token.
        if let Some(expected) = required_token {
            let presented = head.lines().find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.trim()
                    .eq_ignore_ascii_case("authorization")
                    .then(|| value.trim())
            });
            let authorized = presented
                .and_then(|v| v.strip_prefix("Bearer ").or_else(|| v.strip_prefix("bearer ")))
                .map(|tok| bytes_eq_ct(tok.trim().as_bytes(), expected.as_bytes()))
                .unwrap_or(false);
            if !authorized {
                let body = r#"{"error":"unauthorized","message":"missing or invalid Authorization: Bearer <SCION_MCP_TOKEN>"}"#;
                return http_response(401, "Unauthorized", body, true);
            }
        } else if let Some(reason) = browser_request(head) {
            let body = json!({ "error": "forbidden", "message": reason }).to_string();
            return http_response(403, "Forbidden", &body, false);
        }

        let req: Value = match serde_json::from_str(body.trim()) {
            Ok(v) => v,
            Err(err) => {
                let payload = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("parse error: {err}") }
                });
                return http_response(200, "OK", &payload.to_string(), false);
            }
        };
        let body = match self.handle_request(&req) {
            Some(resp) => resp.to_string(),
            None => String::new(), // notification: no body
        };
        http_response(200, "OK", &body, false)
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
                    "tools": all_tool_definitions(self.workspace.as_ref().is_some_and(Workspace::is_read_only), self.has_project())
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
                let before = self.tree_before_event(name, &args);
                match self.dispatch_tool(name, &args) {
                    Ok(mut payload) => {
                        if self.own.is_some() && payload["tree"].is_object() {
                            payload["tree"] = self.seen_tree(payload["tree"].take());
                        }
                        if let Some(before) = before {
                            payload = compact::changes_only(&before, payload);
                        }
                        let png = payload.as_object_mut().and_then(|fields| fields.remove(app::PNG));
                        redact::hide_known(&mut payload, &self.secrets);
                        redact::hide_known(&mut payload, &self.masked_texts());
                        let mut content = vec![json!({ "type": "text", "text": payload.to_string() })];
                        content.extend(png.map(|data| json!({ "type": "image", "data": data, "mimeType": "image/png" })));
                        Some(json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": {
                                "content": content,
                                "structuredContent": payload,
                                "isError": false
                            }
                        }))
                    }
                    Err(err) => {
                        let mut text = Value::String(err);
                        redact::hide_known(&mut text, &self.secrets);
                        redact::hide_known(&mut text, &self.masked_texts());
                        Some(json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": {
                                "content": [{ "type": "text", "text": text }],
                                "isError": true
                            }
                        }))
                    }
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

    /// The tree to compare against, for an event tool called without `tree: true`.
    fn tree_before_event(&self, name: &str, args: &Value) -> Option<Value> {
        let event = matches!(
            name,
            "tap_node" | "type_text" | "focus_node" | "submit_input" | "long_press_node" | "swipe_node" | "trigger_refresh"
        );
        // The user's app compares in its own process.
        let asks = event && !self.has_project() && args.get("tree").and_then(Value::as_bool) != Some(true);
        // In an app of the user's, what comes up is new, whole and with its words, and what goes away is removed.
        asks.then(|| if self.own.is_some() { self.seen_tree(self.tool_inspect_tree()) } else { self.tool_inspect_tree() })
    }

    fn dispatch_tool(&mut self, name: &str, args: &Value) -> Result<Value, String> {
        if self.has_project() && app::handles(name) {
            return self.call_app(name, args);
        }
        if let Some(answer) = self.call_own(name, args) {
            return answer;
        }
        match name {
            "inspect_tree" => {
                let tree = compact::drop_empty(self.tool_inspect_tree());
                let all = self.own.is_none() || args.get("all").and_then(Value::as_bool) == Some(true);
                Ok(if all { tree } else { self.seen_tree(tree) })
            }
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
                let full = serde_json::to_value(report).map_err(|e| e.to_string())?;
                let wants_full = args.get("full").and_then(Value::as_bool) == Some(true);
                Ok(if wants_full { full } else { compact_verify_report(full) })
            }
            "scion_api" => crate::api::mcp_tool(args),
            "scion_native" => context_native::report(args.get("query").and_then(Value::as_str)),
            "scion_layer" => context_scope::report(self.workspace()?, args.get("path").and_then(Value::as_str)),
            "search" => self.tool_search(args),
            "patch_apply" => self.tool_patch_apply(args),
            "scion_check" => self.tool_scion_check(args),
            "scion_verify" => self.tool_scion_verify(args),
            "scion_imports" => Ok(tool_scion_imports(args)),
            "scion_ios_devices" => tool_scion_ios_devices(),
            "scion_ios_doctor" => tool_scion_ios_doctor(),
            "scion_ios_deploy" => self.tool_scion_ios_deploy(args),
            task_context::TOOL => task_context::call(args, self.workspace.as_ref().map(Workspace::root)),
            name if intelligence::handles(name) => {
                intelligence::call(name, args, self.workspace.as_ref())
            }
            other => Err(format!("unknown MCP tool '{other}'")),
        }
    }

    fn flush_runtime_and_layout(&mut self) -> usize {
        if self.own.is_some() {
            return self.settle();
        }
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
        if let Some(name) = args.get("tag").and_then(Value::as_str) {
            return self.node_called(name);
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

    /// The node with this `tag`, or else this `test_id`, label or text. One that can be seen comes before one that is hidden.
    fn node_called(&self, name: &str) -> Result<NodeId, String> {
        let asks: [fn(&UiNode) -> Option<&str>; 4] =
            [|node| node.tag.as_deref(), |node| node.test_id.as_deref(), |node| node.a11y_label.as_deref(), UiNode::shown_text];
        let viewport = self.runtime.viewport();
        for of in asks {
            let found: Vec<NodeId> = self.runtime.nodes().filter(|(_, node)| of(node) == Some(name)).map(|(id, _)| id).collect();
            let seen: Vec<NodeId> = found.iter().copied().filter(|id| !crate::verify::hidden_in_tree(&self.runtime, *id, &viewport)).collect();
            let candidates = if seen.is_empty() { found } else { seen };
            match candidates[..] {
                [] => {}
                [id] => return Ok(id),
                _ => {
                    let ids: Vec<String> = candidates.iter().take(8).map(|id| node_id_to_u64(*id).to_string()).collect();
                    return Err(format!("{} nodes are called '{name}'; pass the `node_id` of one: {}", candidates.len(), ids.join(", ")));
                }
            }
        }
        Err(format!("no node has the tag, test_id, label or text '{name}'"))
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
            "test_id": node.test_id,
            "label": node.a11y_label,
            "parent_id": node.parent.map(node_id_to_u64),
            "children": node.children.iter().copied().map(node_id_to_u64).collect::<Vec<_>>(),
            "text": node.shown_text(),
            "value": node.control.map(|control| control.value),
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
                node.shown_text().map(|t| {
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
        let shown = {
            let (mut stores, mut history) = (self.runtime.store_snapshots(), self.runtime.store_history());
            for store in &mut stores {
                store.state_debug = redact::mask_debug(&store.state_debug);
            }
            for step in &mut history {
                step.event_debug = redact::mask_debug(&step.event_debug);
                step.state_debug = redact::mask_debug(&step.state_debug);
            }
            Some((json!(stores), json!(history)))
        };
        #[cfg(not(debug_assertions))]
        let shown = None;

        let mut out = json!({
            "store_count": self.runtime.store_count(),
            "clock_now_ms": self.runtime.clock().now_ms(),
            "pending_timers": self.runtime.clock().pending_count(),
        });
        add_stores(&mut out, shown);
        out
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
        let meant = self.resolve_target_node(args)?;
        if self.own.is_some() && crate::verify::hidden_in_tree(&self.runtime, meant, &self.runtime.viewport()) {
            return Err(format!("node {} is hidden, so nobody can tap it", node_id_to_u64(meant)));
        }
        // A finger on the text of a row taps the row. A control that is off keeps the tap to itself.
        let mut id = meant;
        while !self.runtime.tap(id) {
            let node = self.runtime.get_node(id);
            match node.filter(|node| node.control.is_none()).and_then(|node| node.parent) {
                Some(parent) => id = parent,
                None => {
                    return Err(format!(
                        "node {} has no Tap handler bound and is not a switch that is enabled, and neither is anything around it",
                        node_id_to_u64(meant)
                    ));
                }
            }
        }
        let mutation_count = self.flush_runtime_and_layout();
        Ok(json!({
            "node_id": node_id_to_u64(id),
            "dispatched": true,
            "mutation_count": mutation_count,
            "tree": self.tool_inspect_tree()
        }))
    }

    fn tool_type_text(&mut self, args: &Value) -> Result<Value, String> {
        let id = self.resolve_target_node(args)?;
        let text = args
            .get("text")
            .and_then(Value::as_str)
            .ok_or("type_text requires string `text`")?;
        if !self.runtime.enter_text(id, text) {
            return Err(format!(
                "node {} has no TextChanged handler bound, and is not a slider that takes this text",
                node_id_to_u64(id)
            ));
        }
        let mutation_count = self.flush_runtime_and_layout();
        Ok(json!({
            "node_id": node_id_to_u64(id),
            "text": self.runtime.get_node(id).and_then(UiNode::shown_text),
            "dispatched": true,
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

    fn tool_search(&self, args: &Value) -> Result<Value, String> {
        let ws = self.workspace()?;
        let query = args
            .get("query")
            .and_then(Value::as_str)
            .ok_or_else(|| "search requires a string `query`".to_string())?;
        let path = args.get("path").and_then(Value::as_str);
        let extensions: Option<Vec<String>> = args.get("extensions").and_then(|v| {
            v.as_array().map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(|s| s.trim_start_matches('.').to_string())
                    .collect()
            })
        });
        let max_results = args
            .get("max_results")
            .and_then(Value::as_u64)
            .map_or(DEFAULT_SEARCH_RESULTS, |n| n as usize);
        let max_results = Some(max_results);
        if let Some(key) = extensions.iter().flatten().find(|extension| redact::is_key_file(extension)) {
            return Err(format!("search does not open .{key} files: they hold a key and nothing else"));
        }
        let report = ws.search(query, path, extensions.as_deref(), max_results)?;
        serde_json::to_value(report).map_err(|e| e.to_string())
    }

    fn tool_patch_apply(&self, args: &Value) -> Result<Value, String> {
        let ws = self.workspace()?;
        let diff = args
            .get("diff")
            .and_then(Value::as_str)
            .ok_or_else(|| "patch_apply requires a unified `diff` string".to_string())?;
        let report = ws.patch_apply(diff)?;
        Ok(json!({
            "applied": true,
            "root": ws.root().display().to_string(),
            "files": report.files,
        }))
    }

    fn tool_scion_check(&self, args: &Value) -> Result<Value, String> {
        let ws = self.workspace()?;
        let strict = args.get("strict").and_then(Value::as_bool).unwrap_or(true);
        // `cargo check` can take minutes on a cold tree; static rules are the default.
        let cargo = args.get("cargo").and_then(Value::as_bool).unwrap_or(false);
        if cargo && ws.is_read_only() {
            return Err(
                "workspace is read-only: scion_check with `cargo` runs its build scripts"
                    .to_string(),
            );
        }
        let report = if strict && ws.is_read_only() {
            run_check_strict_read_only(ws.root())
        } else if strict {
            run_check_strict(ws.root(), cargo)
        } else {
            run_check(ws.root(), cargo)
        };
        let diagnostics: Vec<Value> = report
            .diagnostics
            .iter()
            .map(|d| {
                json!({
                    "severity": format!("{:?}", d.severity).to_lowercase(),
                    "code": d.code,
                    "file": d.file,
                    "message": d.message,
                })
            })
            .collect();
        Ok(json!({
            "passed": report.passed,
            "status": format!("{:?}", report.status).to_lowercase(),
            "project_root": report.project_root,
            "rust_files_scanned": report.rust_files_scanned,
            "diagnostic_count": diagnostics.len(),
            "diagnostics": diagnostics,
            "receipt": serde_json::to_value(&report.receipt).unwrap_or(Value::Null),
        }))
    }

    fn tool_scion_verify(&self, args: &Value) -> Result<Value, String> {
        let ws = self.workspace()?;
        let screen = args.get("screen").and_then(Value::as_str);
        if args.get("gate").and_then(Value::as_bool) == Some(true) {
            if ws.is_read_only() {
                return Err("workspace is read-only: scion_verify runs the app".to_string());
            }
            return Ok(crate::gate::to_json(&crate::gate::run(ws.root())?));
        }
        let full = if is_framework_checkout(ws.root()) {
            serde_json::to_value(run_verify_hello_lippie_on_screen(screen))
                .map_err(|e| e.to_string())?
        } else if ws.is_read_only() {
            return Err("workspace is read-only: scion_verify runs the app".to_string());
        } else {
            run_verify_project(ws.root(), screen)?
        };
        let mut compact = compact_verify_report(full);
        if compact["passed"] == false {
            let found = crate::diagnose::retrieve(&compact.to_string(), Some(ws.root()));
            if !found.is_empty() {
                compact["diagnoses"] = serde_json::to_value(&found.report.diagnoses).unwrap_or_default();
                compact["knowledge_cards"] = serde_json::to_value(&found.knowledge).unwrap_or_default();
            }
        }
        Ok(compact)
    }

    fn tool_scion_ios_deploy(&self, args: &Value) -> Result<Value, String> {
        let ws = self.workspace()?;
        if ws.is_read_only() {
            return Err("workspace is read-only: scion_ios_deploy is disabled".to_string());
        }
        if args.get("p12_password").is_some() {
            return Err(
                "passing `p12_password` in MCP arguments is forbidden; set SCION_IOS_P12_PASSWORD in the environment"
                    .to_string(),
            );
        }

        let app_path = match args.get("app_path").and_then(Value::as_str) {
            Some(rel) => Some(ws.resolve(rel)?),
            None => None,
        };
        let p12_path = match args.get("p12_path").and_then(Value::as_str) {
            Some(rel) => Some(ws.resolve(rel)?),
            None => None,
        };
        let profile_path = match args.get("profile_path").and_then(Value::as_str) {
            Some(rel) => Some(ws.resolve(rel)?),
            None => None,
        };
        let out_ipa = match args.get("out_ipa").and_then(Value::as_str) {
            Some(rel) => Some(ws.resolve(rel)?),
            None => None,
        };

        let package = match args.get("package").and_then(Value::as_str) {
            Some(pkg) => {
                validate_safe_package_name(pkg)?;
                Some(pkg.to_string())
            }
            None => None,
        };
        if app_path.is_none() && package.is_none() {
            return Err("scion_ios_deploy requires either `app_path` or `package`".to_string());
        }

        let bundle_id = match args.get("bundle_id").and_then(Value::as_str) {
            Some(bid) => {
                if bid.is_empty()
                    || bid.chars().any(|c| c.is_whitespace() || c.is_control())
                {
                    return Err(format!("invalid bundle_id '{bid}'"));
                }
                Some(bid.to_string())
            }
            None => None,
        };

        let target = args
            .get("target")
            .and_then(Value::as_str)
            .map(ToString::to_string);
        let release = args
            .get("release")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let sign_only = args
            .get("sign_only")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let launch = args
            .get("launch")
            .and_then(Value::as_bool)
            .unwrap_or(!sign_only);
        let phonycode = args
            .get("phonycode")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        let opts = crate::ios_deploy::IosDeployCliOptions {
            app_path,
            package,
            features: None,
            p12_path,
            p12_password: None,
            profile_path,
            bundle_id,
            udid: None,
            target,
            release,
            phonycode,
            min_ios: args
                .get("min_ios")
                .and_then(Value::as_str)
                .map(ToString::to_string),
            out_ipa,
            install_profile: false,
            sign_only,
            no_sign: false,
            no_install: false,
            launch,
            logs: false,
            timeout_secs: None,
            stop_on: None,
            launch_args: Vec::new(),
            launch_env: Vec::new(),
            // stdout is the protocol here; the summary is the tool's result.
            json: false,
        };

        let summary = crate::ios_deploy::run_deploy_ios(&opts)?;
        serde_json::to_value(summary).map_err(|e| e.to_string())
    }
}

/// Puts the snapshots of the stores and their history into the answer of `get_stores`, or why there are none.
/// An empty list would say that no store exists or that nothing has happened.
fn add_stores(out: &mut Value, shown: Option<(Value, Value)>) {
    if shown.is_none() {
        out["status"] = json!("unsupported");
        out["reason"] = json!(
            "this `scion` is a release build, and those hold no snapshots or history of stores; a debug build of the CLI does"
        );
    }
    let (stores, history) = shown.unwrap_or_default();
    out["stores"] = stores;
    out["history"] = history;
}

fn validate_safe_package_name(pkg: &str) -> Result<(), String> {
    if pkg.is_empty()
        || pkg.starts_with('-')
        || !pkg
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(format!("invalid Cargo package name '{pkg}'"));
    }
    Ok(())
}

fn tool_scion_ios_devices() -> Result<Value, String> {
    let payload = crate::ios_deploy::discover_ios_targets_payload()?;
    serde_json::to_value(payload).map_err(|e| e.to_string())
}

fn tool_scion_ios_doctor() -> Result<Value, String> {
    let report = crate::ios_deploy::collect_ios_doctor_report()?;
    serde_json::to_value(report).map_err(|e| e.to_string())
}

/// Keeps a verify report small enough for a tool result: failing scenarios in full, passing
/// ones as names only.
pub fn compact_verify_report(mut full: Value) -> Value {
    let Some(obj) = full.as_object_mut() else {
        return full;
    };
    if let Some(Value::Array(scenarios)) = obj.remove("scenarios") {
        let (failed, passed): (Vec<Value>, Vec<Value>) = scenarios
            .into_iter()
            .partition(|s| s.get("passed").and_then(Value::as_bool) == Some(false));
        let passed_names: Vec<Value> = passed
            .iter()
            .filter_map(|s| s.get("name").cloned())
            .collect();
        obj.insert("failed_scenarios".to_string(), Value::Array(failed));
        obj.insert("passed_scenarios".to_string(), Value::Array(passed_names));
    }
    // A verified route is named in `routes.verified`; only the others need their details.
    if let Some(details) = obj.get_mut("routes").and_then(|routes| routes.get_mut("details")).and_then(Value::as_array_mut) {
        details.retain(|route| route["outcome"] != "passed");
    }
    full
}

/// The verified import map (`ai/imports.rs`, compile-tested) with optional substring filter.
fn tool_scion_imports(args: &Value) -> Value {
    const IMPORTS: &str = include_str!("../bundled/imports.rs");
    let query = args.get("query").and_then(Value::as_str).unwrap_or("").trim();
    let matches: Vec<Value> = if query.is_empty() {
        Vec::new()
    } else {
        IMPORTS
            .lines()
            .enumerate()
            .filter(|(_, l)| l.contains(query))
            .map(|(i, l)| json!({ "line": i + 1, "text": l.trim() }))
            .collect()
    };
    let mut out = json!({
        "source": "ai/imports.rs",
        "one_import": "use scion::prelude::*;",
        "query": query,
    });
    if query.is_empty() {
        out["imports"] = json!(IMPORTS);
    } else {
        if matches.is_empty() {
            out["nearest"] = json!(crate::api::nearest_names(query, 5));
        }
        out["matches"] = json!(matches);
    }
    out
}

/// Reads one HTTP/1.1 request (headers + `Content-Length` body) from `stream`.
fn read_http_request(stream: &mut TcpStream) -> Option<Vec<u8>> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    // Read until the end of headers.
    let header_end = loop {
        if let Some(pos) = find_subslice(&buf, b"\r\n\r\n") {
            break pos + 4;
        }
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.len() > 8 * 1024 * 1024 {
            return None; // headers too large
        }
    };
    // Determine the declared body length and read the remainder.
    let head = String::from_utf8_lossy(&buf[..header_end]);
    let content_length = head
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.trim()
                .eq_ignore_ascii_case("content-length")
                .then(|| value.trim().parse::<usize>().ok())
                .flatten()
        })
        .unwrap_or(0)
        .min(16 * 1024 * 1024);
    while buf.len() < header_end + content_length {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    Some(buf)
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// Builds a complete `HTTP/1.1` response. `auth_challenge` adds a `WWW-Authenticate` header.
fn http_response(status: u16, reason: &str, body: &str, auth_challenge: bool) -> Vec<u8> {
    let challenge = if auth_challenge {
        "WWW-Authenticate: Bearer\r\n"
    } else {
        ""
    };
    format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {len}\r\n{challenge}Connection: close\r\n\r\n{body}",
        len = body.len(),
    )
    .into_bytes()
}

/// Length-aware constant-time byte-slice comparison for bearer tokens (avoids early-exit timing
/// leaks on the shared session secret).
fn bytes_eq_ct(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Hits `search` returns unless `max_results` asks for more; `truncated` says there are more.
const DEFAULT_SEARCH_RESULTS: usize = 50;

/// Tools a read-only server refuses outright are not listed: an agent reads this list in every
/// request, and a refused tool is only context spent.
const WRITING_TOOLS: &[&str] = &["patch_apply", "scion_verify", "scion_ios_deploy"];

/// `project` is whether the UI tools are about an app of the user's.
fn all_tool_definitions(read_only: bool, project: bool) -> Value {
    let mut tools = tool_definitions();
    if let Some(list) = tools.as_array_mut() {
        if project {
            // `scion_verify` is about the project; the audit of the reference app is not.
            list.retain(|t| t["name"] != "run_verify");
            if let Some(tree) = list.iter_mut().find(|t| t["name"] == "inspect_tree") {
                tree["description"] = json!("The nodes on the screen of your app, which every UI tool drives: id, kind, tag, test_id, label, text, snapped frame. It is built and started when it is first asked for. `all` adds the hidden ones.");
                tree["inputSchema"]["properties"] = json!({ "all": { "type": "boolean" } });
            }
            list.extend(app::tool_definitions());
            if read_only {
                list.retain(|t| !app::handles(t["name"].as_str().unwrap_or_default()));
            }
        }
        list.push(task_context::tool_definition());
        list.extend(intelligence::tool_definitions());
        if read_only {
            list.retain(|t| !WRITING_TOOLS.contains(&t["name"].as_str().unwrap_or_default()));
        }
    }
    tools
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "inspect_tree",
            "description": "The nodes of the built-in reference app, which every UI tool drives here (your app with `--root`): id, kind, tag, text, visibility, snapped frame.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        },
        {
            "name": "get_signals",
            "description": "Signal count, dirty nodes, virtual clock and text node values.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        },
        {
            "name": "get_stores",
            "description": "Registered stores, their state and recent events (debug builds).",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        },
        {
            "name": "get_viewport",
            "description": "The viewport: size, scale, font scale, dark mode, insets, keyboard.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        },
        {
            "name": "set_viewport",
            "description": "Change the viewport and lay out again.",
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
            "description": "Move the virtual clock on by `ms`, firing timers and debouncers, without waiting.",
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
            "description": "Tap a node (or turn a switch) by `node_id`, `tag` (or a test_id, label or text), or (`x`, `y`). Returns the `changed` nodes; pass `tree: true` for the whole tree (every event tool accepts it).",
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
            "description": "Set the text of a TextInput, or a slider to the number in `text`, by `node_id` or `tag`.",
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
            "description": "Focus a TextInput by `node_id` or `tag`.",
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
            "description": "Press return in a TextInput, by `node_id` or `tag`.",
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
            "description": "Long-press a node by `node_id` or `tag`.",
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
            "description": "Swipe a node by `node_id` or `tag`.",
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
            "description": "Pull to refresh a scroller, by `node_id` or `tag`.",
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
            "description": "Audit the reference app over every viewport, theme and font scale. Passing scenarios come back by name; `full` returns them whole.",
            "inputSchema": { "type": "object", "properties": { "full": { "type": "boolean" } }, "additionalProperties": false }
        },
        {
            "name": "search",
            "description": "Substring search over the project's text files, without `target/`, `.git/` and symlinks. Returns `{path, line, text}` hits, credentials masked before matching; `truncated` means there are more than `max_results` (default 50).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string" },
                    "path": { "type": "string", "description": "Root-relative directory to scope the search to." },
                    "extensions": { "type": "array", "items": { "type": "string" } },
                    "max_results": { "type": "integer", "minimum": 1, "maximum": 200 }
                },
                "required": ["query"],
                "additionalProperties": false
            }
        },
        {
            "name": "patch_apply",
            "description": "Apply a unified diff (`--- a/path` / `+++ b/path`, `/dev/null` for create or delete) to the project atomically: nothing is written unless every hunk applies. Paths are root-relative, not in `.git` or `.cargo`. Refused under --read-only.",
            "inputSchema": {
                "type": "object",
                "properties": { "diff": { "type": "string" } },
                "required": ["diff"],
                "additionalProperties": false
            }
        },
        {
            "name": "scion_check",
            "description": "Run `scion check` on the project root and return compact JSON diagnostics (code, file, message) plus the gate receipt. `strict` (default true) enables the release rules; `cargo` (default false) also runs `cargo check`, which is refused under --read-only.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "strict": { "type": "boolean" },
                    "cargo": { "type": "boolean" }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "scion_verify",
            "description": "Run `scion verify` for the project root (in a checkout of Scion, the reference app): failing scenarios in full, passing ones by name. `gate` adds the tests and `scion check --strict`: one short answer that ends a task. Refused under --read-only.",
            "inputSchema": {
                "type": "object",
                "properties": { "screen": { "type": "string" }, "gate": { "type": "boolean" } },
                "additionalProperties": false
            }
        },
        {
            "name": "scion_api",
            "description": "Look up the framework API before writing code. `search` lists items matching all words of `query`; `show` returns one item's signature, docs, source line, example and iOS/Android/Web support; `platforms` reports what each platform lacks (`query` narrows it). A name that does not exist is an error listing the nearest real names.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["search", "show", "platforms"] },
                    "query": { "type": "string" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 100 }
                },
                "required": ["action"],
                "additionalProperties": false
            }
        },
        {
            "name": "scion_native",
            "description": "What a widget, component or `scion:` tag really is on iOS, Android and the web, read from the hosts' code: the view class, or whether the host mounts it natively, and what is drawn if not. `query`: any of those names, or a platform class; omit it for an overview.",
            "inputSchema": {
                "type": "object",
                "properties": { "query": { "type": "string" } },
                "additionalProperties": false
            }
        },
        {
            "name": "scion_layer",
            "description": "Where a file or crate of your project belongs: its architecture layer, what it may and does depend on, and who uses it. `path`: a file (it need not exist yet), directory or crate name; omit it for every layer and the dependencies that break the rule.",
            "inputSchema": {
                "type": "object",
                "properties": { "path": { "type": "string" } },
                "additionalProperties": false
            }
        },
        {
            "name": "scion_imports",
            "description": "Return the compile-verified Scion import map (every name resolves), or only the lines containing `query`.",
            "inputSchema": {
                "type": "object",
                "properties": { "query": { "type": "string" } },
                "additionalProperties": false
            }
        },
        {
            "name": "scion_ios_devices",
            "description": "List the iOS targets: USB and Wi-Fi devices and Simulators. Virtual iPhones are blocked.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        },
        {
            "name": "scion_ios_doctor",
            "description": "Whether an iOS build can run here, or what blocks it: iPhoneOS.sdk, Rust target, clang/lld, and what finds devices.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        },
        {
            "name": "scion_ios_deploy",
            "description": "Build and sign (on a Mac only), install and launch an iOS app on a device or Simulator. Refused under --read-only; paths are workspace-relative.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "package": { "type": "string", "description": "Cargo binary package to build for aarch64-apple-ios." },
                    "app_path": { "type": "string", "description": "An existing .app or .ipa instead of building." },
                    "p12_path": { "type": "string", "description": "PKCS#12 signing identity." },
                    "profile_path": { "type": "string", "description": ".mobileprovision profile." },
                    "out_ipa": { "type": "string", "description": "Where to write the .ipa." },
                    "target": { "type": "string", "description": "Device id, name or kind: usb, wifi, sim." },
                    "bundle_id": { "type": "string" },
                    "release": { "type": "boolean", "description": "Needs p12_path and profile_path; runs the 2.5.2 audit." },
                    "sign_only": { "type": "boolean", "description": "Sign without installing or launching." },
                    "launch": { "type": "boolean", "description": "Default true unless sign_only." },
                    "phonycode": { "type": "boolean", "description": "clang/lld build without Xcode's, on a Mac." },
                    "min_ios": { "type": "string", "description": "Default 16.0." }
                },
                "additionalProperties": false
            }
        }
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A test build has the snapshots, so the answer of a release build is made here from its parts.
    #[test]
    fn a_build_without_snapshots_says_so_and_shows_no_empty_list() {
        let mut out = json!({ "store_count": 2 });
        add_stores(&mut out, None);
        assert_eq!(out["status"], "unsupported", "{out}");
        assert!(out["reason"].as_str().is_some_and(|why| why.contains("release build")), "{out}");
        assert!(out["stores"].is_null() && out["history"].is_null(), "{out}");

        let mut out = json!({ "store_count": 0 });
        add_stores(&mut out, Some((json!([]), json!([]))));
        assert_eq!(out, json!({ "store_count": 0, "stores": [], "history": [] }), "here an empty list is the answer");
    }
}
