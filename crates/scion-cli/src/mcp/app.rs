//! The UI tools of `scion mcp` on the user's own app.
//!
//! The app is Rust, so it is compiled and runs in a process of its own: the program that `scion verify` generates, which
//! answers over its standard input and output instead ([`serve_app`]). `scion mcp` builds it, starts it, hands the calls on, and
//! says when the source has changed since. An app that panics ends its own process and not the server.
//!
//! What an app shows is masked where the tree is made, in its process. What it prints is masked here.

use std::collections::VecDeque;
use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash as _, Hasher as _};
use std::io::{BufRead as _, BufReader, Read, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use scion_core::{HOOK_TAG, REDACTION_PLACEHOLDER, NodeId, ROUTE_TAG, Runtime, StateSnapshot, node_id_from_u64, take_rebuild_request};
use scion_layout::LayoutEngine;
use scion_router::probe::{self, RouterProbe};
use serde_json::{Value, json};

use super::McpServer;
use crate::temp_dir::TempDirGuard;
use crate::verify::native::{LOOKS, NativeOptions, verify_native};
use crate::verify::{self, hidden_in_tree, name_of};
use crate::workspace::Workspace;
use crate::compact;

/// Builds and starts the app, or opens a route of it.
pub(super) const OPEN: &str = "open_app";
/// What `scion verify` would say of what is on the screen.
pub(super) const AUDIT: &str = "audit_screen";
/// A picture of a screen in the UIKit host.
pub(super) const PICTURE: &str = "native_picture";
/// The tools that the app answers, once it runs.
const OF_THE_APP: &[&str] = &[
    "inspect_tree", "get_signals", "get_stores", "get_viewport", "set_viewport", "advance_clock", "tap_node", "type_text", "focus_node",
    "submit_input", "long_press_node", "swipe_node", "trigger_refresh", AUDIT,
];
/// Between the two processes, and no tool: what brings the app back to where it is.
const LEAVE: &str = "leave_app";
/// The field of an answer that holds a PNG. It becomes a picture beside the text.
pub(super) const PNG: &str = "png";

/// How long the app may take to answer. It waits for nothing: its clock is virtual.
const PATIENCE: Duration = Duration::from_secs(60);
/// Lines of what the app printed that are kept.
const LINES_KEPT: usize = 40;
/// The shortest text of a masked field that is looked for in an answer. A shorter one would blank ordinary words.
const SHORTEST_TYPED: usize = 4;
/// A picture larger than this is named and not sent.
const LARGEST_PICTURE: u64 = 1_500_000;

/// Whether `name` is about the user's app, given that the server has one.
pub(super) fn handles(name: &str) -> bool {
    OF_THE_APP.contains(&name) || matches!(name, OPEN | PICTURE)
}

/// The definitions that a server with an app of the user's has in addition.
pub(super) fn tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": OPEN,
            "description": "Build your app and run it headless, or open a `route` of it: an id from `routes` in the answer, or a link such as `shop://product/42`. After an edit it builds again and keeps the screen and what was entered; `fresh` starts as after an install. `network` says whether its requests can leave this computer. A compile error names file and line, and the app that ran goes on. The first build can take minutes.",
            "inputSchema": {
                "type": "object",
                "properties": { "route": { "type": "string" }, "fresh": { "type": "boolean" } },
                "additionalProperties": false
            }
        }),
        json!({
            "name": AUDIT,
            "description": "What `scion verify` says of the screen as it is now, in this viewport: kind, message, and where in your source it is written.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": PICTURE,
            "description": "A picture of `route` in the real UIKit host on this Mac, and what is wrong there. It is opened afresh, not as you left it. `look` (default phone-light): phone-dark, phone-light-largest, phone-light-rtl, small-light, tablet-light, ...",
            "inputSchema": {
                "type": "object",
                "properties": { "route": { "type": "string" }, "look": { "type": "string" } },
                "required": ["route"],
                "additionalProperties": false
            }
        }),
    ]
}

// --- In the process of the app ------------------------------------------------------------------

/// The app that this process was compiled with.
pub(super) struct Own {
    build: Box<dyn Fn(&mut Runtime)>,
    routers: Vec<RouterProbe>,
}

/// Runs the app `build` until standard input ends, and answers one JSON-RPC message a line. The generated program of
/// `scion mcp` calls it. Returns the exit code.
pub fn serve_app(build: impl Fn(&mut Runtime) + 'static) -> i32 {
    let mut server = McpServer::for_app(build);
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { return 1 };
        let Ok(request) = serde_json::from_str::<Value>(&line) else { continue };
        if let Some(answer) = server.handle_request(&request) {
            // The app may have printed something without ending the line. The lock is not kept: a thread of the app may print.
            let mut out = std::io::stdout().lock();
            if writeln!(out, "\n{answer}").and_then(|()| out.flush()).is_err() {
                return 1;
            }
        }
    }
    0
}

impl McpServer {
    /// A server for the app that `build` builds, which is started by its first [`OPEN`].
    pub fn for_app(build: impl Fn(&mut Runtime) + 'static) -> Self {
        let mut server = Self::with_builder(|_| {});
        server.own = Some(Own { build: Box::new(build), routers: Vec::new() });
        server.start(None);
        server
    }

    /// The calls that only an app of its own answers.
    pub(super) fn call_own(&mut self, name: &str, args: &Value) -> Option<Result<Value, String>> {
        self.own.as_ref()?;
        match name {
            OPEN => Some(self.open(args)),
            LEAVE => Some(Ok(self.leave())),
            AUDIT => Some(Ok(self.audit())),
            _ => None,
        }
    }

    /// Builds the app anew, with what was left on it.
    fn start(&mut self, left: Option<&StateSnapshot>) {
        let mut runtime = Runtime::with_viewport(self.runtime.viewport());
        if let Some(left) = left {
            runtime.restore_state(left);
        }
        self.build_into(&mut runtime);
        self.runtime = runtime;
        self.layout = LayoutEngine::new();
        self.settle();
    }

    fn build_into(&mut self, runtime: &mut Runtime) {
        if let Some(own) = &mut self.own {
            let ((), routers) = probe::record(|| (own.build)(runtime));
            own.routers = routers;
        }
    }

    /// Flushes until the app has come to rest, and builds it again where a host would: when it asks for that, and when the
    /// appearance or the text size has changed. Returns the number of changes.
    pub(super) fn settle(&mut self) -> usize {
        const FRAMES: usize = 6;
        let mut changes = 0;
        for _ in 0..FRAMES {
            self.runtime.drain_inbox();
            let flushed = self.runtime.flush_mutations().len();
            changes += flushed;
            let asked = take_rebuild_request();
            if asked || self.runtime.needs_restyle() {
                let mut next = self.runtime.successor();
                self.build_into(&mut next);
                if !next.adopt_mounted_from(&self.runtime) {
                    self.layout = LayoutEngine::new();
                }
                self.runtime = next;
            } else if flushed == 0 {
                break;
            }
        }
        changes + self.layout.compute(&mut self.runtime, &mut self.measurer).len()
    }

    /// What brings a new build back to where this one is. No secret is in it: the runtime leaves them out.
    fn leave(&self) -> Value {
        let left = self.runtime.snapshot_state(|_| None);
        let entries: serde_json::Map<String, Value> = left.entries().map(|(key, state)| (key.to_owned(), json!(state))).collect();
        json!({ "left": entries, "viewport": self.tool_get_viewport() })
    }

    fn open(&mut self, args: &Value) -> Result<Value, String> {
        if let Some(entries) = args["left"].as_object() {
            let mut left = StateSnapshot::new();
            for (key, state) in entries {
                left.insert(key, state.as_str().unwrap_or_default());
            }
            let _ = self.tool_set_viewport(&args["viewport"]);
            self.start(Some(&left));
        }
        let mut out = json!({});
        if let Some(route) = args["route"].as_str()
            && self.open_route(route)?
        {
            out["gate"] = json!("taken out of the way, as a sign-in would; a link leaves it closed");
        }
        let own = self.own.as_ref().ok_or("no app")?;
        let declared: Vec<String> = own.routers.iter().flat_map(|router| router.declared(&self.runtime)).map(|route| name_of(&route)).collect();
        if own.routers.is_empty() {
            out["routes"] = json!("the app makes no `Router`, so it has none");
        } else if declared.is_empty() {
            out["routes"] = json!("none is listed in `Route::every_route`; open one by its `route_id`");
        } else {
            out["routes"] = json!(declared);
        }
        out["shown"] = json!(verify::shown_routes(&self.runtime, &self.layout));
        out["node_count"] = json!(self.runtime.node_count());
        Ok(out)
    }

    /// Opens a declared route, one that the app knows by its id, or a link. Returns whether a closed gate was taken away for it.
    fn open_route(&mut self, route: &str) -> Result<bool, String> {
        let Some(own) = &self.own else { return Err("no app".into()) };
        let runtime = &mut self.runtime;
        let gated = own.routers.iter().any(|router| router.is_gated(runtime));
        let mut opened = false;
        for router in &own.routers {
            let declared = router.declared(runtime);
            if route.contains("://") {
                opened = router.follow(runtime, route);
            } else if let Some(at) = declared.iter().position(|known| name_of(known) == route) {
                if let Some(why) = &declared[at].unsupported {
                    return Err(format!("`{route}` cannot be shown without a device: {why}"));
                }
                router.open(runtime, at);
                opened = true;
            } else {
                opened = router.open_id(runtime, route);
            }
            if opened {
                break;
            }
        }
        if !opened {
            let known: Vec<String> = own.routers.iter().flat_map(|router| router.declared(runtime)).map(|known| name_of(&known)).collect();
            return Err(format!("the app knows no route `{route}`. It lists: {}", if known.is_empty() { "none".to_owned() } else { known.join(", ") }));
        }
        let open_now = !own.routers.iter().any(|router| router.is_gated(runtime));
        self.settle();
        Ok(gated && open_now)
    }

    fn audit(&mut self) -> Value {
        let found = verify::audit_now(&self.runtime, &self.layout, &mut self.measurer);
        let blocking = found.iter().filter(|violation| violation.blocks()).count();
        let found: Vec<Value> = found
            .iter()
            .map(|violation| {
                json!({
                    "kind": violation.kind,
                    "blocks": violation.blocks(),
                    "node_id": violation.node_id,
                    "message": violation.message,
                    "look_for": self.words_of(node_id_from_u64(violation.node_id)),
                })
            })
            .collect();
        json!({
            "passed": blocking == 0,
            "shown": verify::shown_routes(&self.runtime, &self.layout),
            "findings": found,
        })
    }

    /// Texts that stand in the source near what made this node: its own names first, then a word below it, then the names above.
    fn words_of(&self, id: NodeId) -> Vec<String> {
        let mut words: Vec<String> = Vec::new();
        let mut add = |word: Option<&str>| {
            let word = word.unwrap_or_default();
            let ours = word.starts_with(ROUTE_TAG) || word.starts_with(HOOK_TAG) || word.starts_with("scion:");
            if word.chars().count() > 1 && word != REDACTION_PLACEHOLDER && !ours && !words.iter().any(|known| known == word) {
                words.push(word.to_owned());
            }
        };
        let mut at = Some(id);
        for level in 0..5 {
            let Some(node) = at.and_then(|id| self.runtime.get_node(id)) else { break };
            add(node.tag.as_deref());
            add(node.test_id.as_deref());
            add(node.a11y_label.as_deref());
            if level == 0 {
                add(node.shown_text());
                for child in node.children.iter().filter_map(|child| self.runtime.get_node(*child)) {
                    add(child.shown_text());
                }
            }
            at = node.parent;
        }
        words
    }

    /// The texts of masked fields as they are, which no answer may have. The audit writes messages from what is in a node.
    pub(super) fn masked_texts(&self) -> Vec<String> {
        if self.own.is_none() {
            return Vec::new();
        }
        let masked = |node: &scion_core::UiNode| node.text.clone().filter(|text| text.chars().count() >= SHORTEST_TYPED && node.shown_text() != Some(text.as_str()));
        self.runtime.nodes().filter_map(|(_, node)| masked(node)).collect()
    }

    /// The nodes of the tree that somebody can see.
    pub(super) fn seen_tree(&self, mut tree: Value) -> Value {
        let viewport = self.runtime.viewport();
        let hidden = |node: &Value| node["node_id"].as_u64().is_some_and(|id| hidden_in_tree(&self.runtime, node_id_from_u64(id), &viewport));
        let Some(nodes) = tree["nodes"].as_array_mut() else { return tree };
        let all = nodes.len();
        nodes.retain(|node| !hidden(node));
        for node in nodes.iter_mut().filter_map(Value::as_object_mut) {
            // Every one that is left is.
            node.remove("hidden");
            if node.get("opacity").and_then(Value::as_f64) == Some(1.0) {
                node.remove("opacity");
            }
        }
        let left_out = all - nodes.len();
        if left_out > 0 {
            tree["hidden_nodes"] = json!(left_out);
        }
        tree
    }
}

// --- In the process of the server ---------------------------------------------------------------

/// What macOS runs a program with fewer rights with.
const SANDBOX: &str = "/usr/bin/sandbox-exec";
/// No connection and no packet to another computer, whatever library asks for it. A server on this one is reached.
///
/// Two programs of the system go out for others, so the app may not ask them: the one that looks names up, which shows a name to
/// whoever runs the name server, and the one that goes on with transfers after an app has ended.
const ONLY_THIS_COMPUTER: &str = r#"(version 1)(allow default)(deny network-outbound (remote ip))(allow network-outbound (remote ip "localhost:*"))
(deny network-outbound (literal "/private/var/run/mDNSResponder"))
(deny mach-lookup (global-name "com.apple.dnssd.service") (global-name "com.apple.mDNSResponder") (global-name "com.apple.nsurlsessiond"))"#;

/// How far the requests of the user's app go while an agent drives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reach {
    ThisComputer,
    /// The developer said so.
    Allowed,
    /// There is nothing here that would hold them.
    NotHeld,
}

impl Reach {
    fn of(allowed: bool) -> Self {
        let holds = || Command::new(SANDBOX).args(["-p", ONLY_THIS_COMPUTER, "/usr/bin/true"]).output().is_ok_and(|ran| ran.status.success());
        if allowed {
            Self::Allowed
        } else if holds() {
            Self::ThisComputer
        } else {
            Self::NotHeld
        }
    }

    fn says(self) -> &'static str {
        match self {
            Self::ThisComputer => "held: a request of the app reaches this computer and no other. The developer can let them out with `scion mcp --allow-network`",
            Self::Allowed => "OPEN: the server runs with --allow-network, so a tap can order, pay or delete at a real server",
            Self::NotHeld => "OPEN: this system holds no request back, so a tap can order, pay or delete at a real server. Point the app at a test server first",
        }
    }

    /// `app`, started so that it reaches no further.
    fn hold(self, app: Command) -> Command {
        if self != Self::ThisComputer {
            return app;
        }
        let mut held = Command::new(SANDBOX);
        held.args(["-p", ONLY_THIS_COMPUTER]).arg(app.get_program()).args(app.get_args());
        for (name, value) in app.get_envs() {
            match value {
                Some(value) => held.env(name, value),
                None => held.env_remove(name),
            };
        }
        // A proxy on this computer would carry them on.
        for proxy in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "http_proxy", "https_proxy", "all_proxy"] {
            held.env_remove(proxy);
        }
        if let Some(dir) = app.get_current_dir() {
            held.current_dir(dir);
        }
        held
    }
}

/// The app, running.
pub(super) struct Running {
    child: Child,
    ask: ChildStdin,
    answers: Receiver<String>,
    said: Arc<Mutex<VecDeque<String>>>,
    next: u64,
    /// The source that it was built from.
    source: Source,
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn keep(said: &Mutex<VecDeque<String>>, line: &str) {
    if line.trim().is_empty() {
        return;
    }
    let mut said = said.lock().unwrap_or_else(PoisonError::into_inner);
    if said.len() == LINES_KEPT {
        said.pop_front();
    }
    said.push_back(scion_core::secrets::mask_secrets(line));
}

/// Hands each line of `pipe` to `with`, until it ends.
fn each_line(pipe: impl Read + Send + 'static, mut with: impl FnMut(&str) + Send + 'static) {
    std::thread::spawn(move || {
        let mut pipe = BufReader::new(pipe);
        let mut line = Vec::new();
        while pipe.read_until(b'\n', &mut line).is_ok_and(|read| read > 0) {
            with(String::from_utf8_lossy(&line).trim_end());
            line.clear();
        }
    });
}

impl Running {
    fn start(mut command: Command, source: Source) -> Result<Self, String> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("the app cannot be started: {e}"))?;
        let (Some(ask), Some(out), Some(err)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else {
            return Err("the app has no pipes".into());
        };
        let said = Arc::new(Mutex::new(VecDeque::new()));
        let (send, answers) = channel();
        let of_out = Arc::clone(&said);
        each_line(out, move |line| {
            if line.starts_with("{\"") && line.contains("\"jsonrpc\"") {
                let _ = send.send(line.to_owned());
            } else {
                keep(&of_out, line);
            }
        });
        let of_err = Arc::clone(&said);
        each_line(err, move |line| keep(&of_err, line));
        Ok(Self { child, ask, answers, said, next: 0, source })
    }

    /// What the app printed since this was asked last.
    fn log(&self) -> Vec<String> {
        self.said.lock().unwrap_or_else(PoisonError::into_inner).drain(..).collect()
    }

    /// The answer of the app. `Err(None)` is that it ended or had to be ended.
    fn call(&mut self, name: &str, args: &Value) -> Result<Result<Value, String>, Option<String>> {
        self.next += 1;
        let id = self.next;
        let request = json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": name, "arguments": args } });
        if writeln!(self.ask, "{request}").and_then(|()| self.ask.flush()).is_err() {
            return Err(None);
        }
        let until = Instant::now() + PATIENCE;
        loop {
            match self.answers.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(line) => {
                    let Ok(mut answer) = serde_json::from_str::<Value>(&line) else { continue };
                    if answer["id"] != id {
                        continue;
                    }
                    let result = &mut answer["result"];
                    return Ok(if result["isError"] == true {
                        Err(result["content"][0]["text"].as_str().unwrap_or("the app gave no reason").to_owned())
                    } else {
                        Ok(result["structuredContent"].take())
                    });
                }
                Err(RecvTimeoutError::Disconnected) => return Err(None),
                Err(RecvTimeoutError::Timeout) => {
                    return Err(Some(format!("inconclusive: the app gave no answer to `{name}` in {} s, so it was ended. It may wait or loop for ever", PATIENCE.as_secs())));
                }
            }
        }
    }

    /// Why an app that gives no answer is no longer there.
    fn obituary(mut self, why: Option<String>) -> String {
        let why = why.unwrap_or_else(|| {
            // Its last words are still on their way.
            let status = self.child.wait().map_or_else(|e| e.to_string(), |status| status.to_string());
            std::thread::sleep(Duration::from_millis(100));
            format!("the app ended ({status})")
        });
        let log = self.log();
        let last = log[log.len().saturating_sub(12)..].join("\n");
        format!("{why}. `{OPEN}` starts it again.{}{last}", if last.is_empty() { "" } else { "\nIt said last:\n" })
    }
}

/// What an app is built from, and how it was then.
#[derive(Clone, Debug, Default)]
struct Source {
    places: Vec<PathBuf>,
    state: u64,
}

impl Source {
    /// The source of the app at `root`: its directory, and every crate beside it that it is built with, with the manifest and the
    /// lockfile of its workspace. A crate that two apps share is source of both.
    fn of(root: &Path) -> Self {
        let ask = |more: &[&str]| -> Value {
            let asked = crate::lockfile::cargo().args(["metadata", "--offline", "--format-version", "1"]).args(more).current_dir(root).output();
            asked.ok().and_then(|out| serde_json::from_slice(&out.stdout).ok()).unwrap_or_default()
        };
        let mut metadata = ask(&[]);
        // Cargo wants the crates of every platform for that, and one may never have been downloaded. Then every member counts.
        let all = metadata["resolve"].is_null();
        if all {
            metadata = ask(&["--no-deps"]);
        }
        let mut places = vec![root.canonicalize().unwrap_or_else(|_| root.to_path_buf())];
        // From the app on: another member of the workspace is not in it.
        let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
        let (nodes, mut built_with) = (list(&metadata["resolve"]["nodes"]), vec![metadata["resolve"]["root"].clone()]);
        let mut at = 0;
        while let Some(id) = built_with.get(at).cloned() {
            let needs = nodes.iter().find(|node| node["id"] == id).map(|node| list(&node["dependencies"])).unwrap_or_default();
            built_with.extend(needs.into_iter().filter(|need| !built_with.contains(need)).collect::<Vec<_>>());
            at += 1;
        }
        let packages = list(&metadata["packages"]);
        let beside = packages.iter().filter(|package| package["source"].is_null() && (all || built_with.contains(&package["id"])));
        let dirs = beside.flat_map(|package| {
            let needs = package["dependencies"].as_array().into_iter().flatten().filter_map(|need| need["path"].as_str().map(Path::new));
            needs.chain(package["manifest_path"].as_str().and_then(|manifest| Path::new(manifest).parent()))
        });
        for dir in dirs {
            if !places.iter().any(|place| dir.starts_with(place)) {
                places.push(dir.to_path_buf());
            }
        }
        places.extend(metadata["workspace_root"].as_str().into_iter().flat_map(|dir| ["Cargo.toml", "Cargo.lock"].map(|file| Path::new(dir).join(file))));
        Self { state: state_of(&places), places }
    }

    fn has_changed(&self) -> bool {
        self.state != state_of(&self.places)
    }
}

/// A number for the files in `places` as they are: names, sizes and times. What is built is no source.
fn state_of(places: &[PathBuf]) -> u64 {
    let (mut left, single): (Vec<PathBuf>, Vec<PathBuf>) = places.iter().cloned().partition(|place| place.is_dir());
    let about = |file: PathBuf| fs::metadata(&file).ok().map(|about| (file, about.len(), about.modified().ok()));
    let mut files: Vec<_> = single.into_iter().filter_map(about).collect();
    while let Some(dir) = left.pop() {
        for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            // `.scion` has the crates of generated plugins.
            if matches!(name.as_ref(), "target" | "dist" | "node_modules") || (name.starts_with('.') && name != ".scion" && name != ".cargo") {
                continue;
            }
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                left.push(entry.path());
            } else if let Ok(about) = entry.metadata() {
                files.push((entry.path(), about.len(), about.modified().ok()));
            }
        }
    }
    files.sort();
    let mut hasher = DefaultHasher::new();
    files.hash(&mut hasher);
    hasher.finish()
}

impl McpServer {
    /// Whether the UI tools are about the project of the workspace. In a checkout of Scion, and without a workspace, they are about
    /// the reference app.
    pub(super) fn has_project(&self) -> bool {
        self.own.is_none() && self.workspace.as_ref().is_some_and(|ws| !verify::is_framework_checkout(ws.root()))
    }

    /// Lets the requests of the user's app reach other computers while an agent drives it. Without this they are held on a Mac.
    #[must_use]
    pub fn allow_network(mut self, allowed: bool) -> Self {
        self.network_allowed = allowed;
        self
    }

    /// Whether the requests of the user's app can leave this computer, in words for the developer. `None` when this server runs no
    /// app of theirs.
    #[must_use]
    pub fn network(&self) -> Option<&'static str> {
        let runs_it = self.has_project() && self.workspace.as_ref().is_some_and(|ws| !ws.is_read_only());
        runs_it.then(|| Reach::of(self.network_allowed).says())
    }

    /// Answers a call about the user's app.
    pub(super) fn call_app(&mut self, name: &str, args: &Value) -> Result<Value, String> {
        let ws = self.workspace()?.clone();
        if ws.is_read_only() {
            return Err(format!("workspace is read-only: {name} runs the app"));
        }
        if name == PICTURE {
            return picture(&ws, args);
        }
        if name == OPEN {
            return self.open_app(&ws, args);
        }
        // Said with the first answer, whichever tool it is that starts the app.
        let network = if self.running.is_none() { self.open_app(&ws, &json!({}))?["network"].take() } else { Value::Null };
        let mut answer = self.ask_app(name, args)?;
        if !network.is_null() && answer.is_object() {
            answer["network"] = network;
        }
        if name == "type_text" && answer["text"] == REDACTION_PLACEHOLDER {
            // The app may print what it was given.
            self.secrets.extend(args["text"].as_str().filter(|text| text.chars().count() >= SHORTEST_TYPED).map(str::to_owned));
        }
        if name == AUDIT {
            point_at_source(&mut answer, &ws);
        }
        if self.running.as_ref().is_some_and(|running| running.source.has_changed()) {
            answer["stale"] = json!(format!("the source has changed since this build; `{OPEN}` builds it again and keeps the screen"));
        }
        Ok(answer)
    }

    fn ask_app(&mut self, name: &str, args: &Value) -> Result<Value, String> {
        let running = self.running.as_mut().ok_or("the app does not run")?;
        match running.call(name, args) {
            Ok(answer) => {
                let log = running.log();
                let mut answer = answer?;
                if !log.is_empty() && answer.is_object() {
                    answer["log"] = json!(log);
                }
                Ok(answer)
            }
            Err(why) => Err(self.running.take().map_or_else(String::new, |running| running.obituary(why))),
        }
    }

    fn open_app(&mut self, ws: &Workspace, args: &Value) -> Result<Value, String> {
        let fresh = args["fresh"].as_bool().unwrap_or(false);
        let route = &args["route"];
        if !fresh && self.running.as_ref().is_some_and(|running| !running.source.has_changed()) {
            return self.ask_app(OPEN, &json!({ "route": route }));
        }
        let began = Instant::now();
        // Before the build: what is changed while it runs is not in it.
        let source = Source::of(ws.root());
        // The one that runs goes on until there is another.
        let built = verify::build_app_to_serve(ws.root()).map_err(|why| {
            let note = if self.running.is_some() { "The app that ran goes on, from the source before.\n" } else { "" };
            format!("{note}{why}")
        })?;
        let mut left = Value::Null;
        if !fresh && let Some(running) = &mut self.running {
            left = running.call(LEAVE, &json!({})).ok().and_then(Result::ok).unwrap_or_default();
        }
        self.running = None;
        if fresh {
            self.app_data = None;
        }
        // Its data is its own: never what the app has saved when somebody ran it by hand.
        let data = match self.app_data.take() {
            Some(data) => data,
            None => TempDirGuard::new("mcp_app")?,
        };
        let reach = Reach::of(self.network_allowed);
        let command = reach.hold(built.serve(ws.root(), data.path()));
        self.app_data = Some(data);
        self.running = Some(Running::start(command, source)?);
        let kept = left["left"].is_object();
        let mut answer = self.ask_app(OPEN, &json!({ "route": route, "left": left["left"], "viewport": left["viewport"] }))?;
        answer["built_in_secs"] = json!(began.elapsed().as_secs());
        answer["state"] = json!(if kept { "kept" } else { "new" });
        answer["network"] = json!(reach.says());
        Ok(answer)
    }
}

/// Says of each finding where its words are written, and takes the words away.
fn point_at_source(answer: &mut Value, ws: &Workspace) {
    let mut known: std::collections::HashMap<String, Vec<String>> = std::collections::HashMap::new();
    for finding in answer["findings"].as_array_mut().into_iter().flatten() {
        let words = finding.as_object_mut().and_then(|finding| finding.remove("look_for")).unwrap_or_default();
        for word in words.as_array().into_iter().flatten().filter_map(Value::as_str) {
            let places = known.entry(word.to_owned()).or_insert_with(|| {
                let literal = format!("{word:?}");
                let hits = ws.search(&literal, None, Some(&["rs".to_owned()]), Some(20)).map(|found| found.hits).unwrap_or_default();
                let in_tests = |path: &str| path.starts_with("tests/") || path.contains("/tests/");
                hits.iter().filter(|hit| !in_tests(&hit.path)).map(|hit| format!("{}:{}", hit.path, hit.line)).collect()
            });
            // A word that is everywhere points nowhere.
            if (1..=3).contains(&places.len()) {
                finding["written_at"] = json!(places);
                finding["found_by"] = json!(word);
                break;
            }
        }
    }
}

fn picture(ws: &Workspace, args: &Value) -> Result<Value, String> {
    let route = args["route"].as_str().ok_or("native_picture requires a string `route`")?;
    let look = args["look"].as_str().unwrap_or(LOOKS[0].name);
    let options = NativeOptions { screen: Some(route.to_owned()), looks: vec![look.to_owned()], ..NativeOptions::default() };
    let report = verify_native(ws.root(), &options)?;
    let shown = report.scenarios.first().ok_or("no picture was taken")?;
    let mut answer = json!({
        "tier": report.tier,
        "outcome": shown.outcome,
        "reason": shown.reason,
        "picture": shown.picture,
        "findings": report.violations.iter().map(|v| json!({ "kind": v.kind, "blocks": v.blocks(), "message": v.message })).collect::<Vec<_>>(),
    });
    let small = fs::metadata(&shown.picture).is_ok_and(|about| about.len() <= LARGEST_PICTURE);
    if small && let Ok(bytes) = fs::read(&shown.picture) {
        answer[PNG] = json!(base64(&bytes));
    }
    Ok(compact::without_nulls(answer))
}

/// As MCP wants a picture: with `+`, `/` and padding.
fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let bits = three.iter().chain(&[0, 0]).take(3).fold(0_usize, |bits, byte| bits << 8 | usize::from(*byte));
        for at in 0..4 {
            text.push(if at <= three.len() { char::from(LETTERS[bits >> (18 - 6 * at) & 63]) } else { '=' });
        }
    }
    text
}

#[cfg(test)]
mod tests;
