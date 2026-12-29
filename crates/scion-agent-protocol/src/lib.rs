//! Unified clean-room Rust client protocol for remote coding-agent servers.
//!
//! Provides a normalized [`AgentBackend`] abstraction with three adapters:
//! - [`t3::T3ServerAdapter`] — unofficial client compatible with T3 Code WebSocket/HTTP servers.
//! - [`paseo::PaseoDaemonAdapter`] — unofficial client compatible with Paseo `:6767` daemons.
//! - [`mock::MockAgentBackend`] — deterministic offline replay server for tests and showcase mode.
//!
//! 100% Safe Rust (`#![forbid(unsafe_code)]`), compatible with iOS, Android, desktop, and `wasm32`.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod mock;
pub mod paseo;
pub mod t3;

use std::fmt;

use serde::{Deserialize, Serialize};

pub use mock::MockAgentBackend;
pub use paseo::PaseoDaemonAdapter;
pub use t3::T3ServerAdapter;

/// Supported remote coding-agent wire protocols.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProtocolKind {
    /// Unofficial client protocol compatible with T3 Code servers.
    T3Server,
    /// Unofficial client protocol compatible with Paseo daemons (`:6767`).
    PaseoDaemon,
    /// Deterministic local replay backend (no network required).
    Mock,
}

impl ProtocolKind {
    /// Short human-readable label for UI badges.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::T3Server => "T3-Compatible",
            Self::PaseoDaemon => "Paseo-Compatible",
            Self::Mock => "Offline Demo",
        }
    }
}

/// Authentication mechanism attached to a [`HostConnection`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AuthKind {
    /// No authentication (loopback / local dev server).
    None,
    /// Bearer access or pairing token (`Authorization: Bearer <token>`).
    BearerToken(String),
    /// Short-lived WebSocket ticket (`?ticket=<ticket>`).
    WsTicket(String),
    /// Daemon pairing password / shared secret.
    Password(String),
    /// Relay offer credentials (`server_id`, `daemon_public_key_b64`, optional `password`).
    RelayOffer {
        /// Stable daemon server identifier.
        server_id: String,
        /// Base64-encoded daemon public key from `#offer=` or `relay://`.
        daemon_public_key_b64: String,
        /// Optional endpoint password.
        password: Option<String>,
    },
}

/// Which kind it is, and nothing a log could be used with: a connection is printed whenever one fails.
impl std::fmt::Debug for AuthKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        const HIDDEN: &str = "[REDACTED]";
        match self {
            Self::None => f.write_str("None"),
            Self::BearerToken(_) => f.debug_tuple("BearerToken").field(&HIDDEN).finish(),
            Self::WsTicket(_) => f.debug_tuple("WsTicket").field(&HIDDEN).finish(),
            Self::Password(_) => f.debug_tuple("Password").field(&HIDDEN).finish(),
            Self::RelayOffer { server_id, daemon_public_key_b64, password } => f
                .debug_struct("RelayOffer")
                .field("server_id", server_id)
                .field("daemon_public_key_b64", daemon_public_key_b64)
                .field("password", &password.as_ref().map(|_| HIDDEN))
                .finish(),
        }
    }
}

/// Live connection state of a configured remote host.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConnectionStatus {
    /// Not currently connected.
    Disconnected,
    /// Establishing TCP/TLS/WebSocket handshake.
    Connecting,
    /// Connected and streaming live updates.
    Connected,
    /// Waiting to reconnect after a transient failure.
    Reconnecting {
        /// Reconnect attempt counter (1-based).
        attempt: u32,
        /// Backoff delay before the next attempt, in milliseconds.
        backoff_ms: u64,
    },
    /// Terminal or auth failure with human-readable cause.
    Error(String),
}

impl ConnectionStatus {
    /// Short status label suitable for compact pills.
    #[must_use]
    pub fn short_label(&self) -> &'static str {
        match self {
            Self::Disconnected => "Offline",
            Self::Connecting => "Connecting",
            Self::Connected => "Online",
            Self::Reconnecting { .. } => "Reconnecting",
            Self::Error(_) => "Error",
        }
    }
}

/// Configured remote coding-agent host endpoint.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostConnection {
    /// Stable local identifier (e.g. `"mac-studio"`, `"vps-east"`).
    pub id: String,
    /// Display name shown in the Hosts & Pairing list.
    pub name: String,
    /// Detected or selected wire protocol.
    pub protocol: ProtocolKind,
    /// Normalized WebSocket URL (`ws://...` or `wss://...`).
    pub ws_url: String,
    /// Normalized HTTP base URL (`http://...` or `https://...`), if applicable.
    pub http_url: Option<String>,
    /// Authentication payload (stored in OS Keychain / Keystore, never plaintext logs).
    pub auth: AuthKind,
    /// Whether this endpoint appears to be a Tailscale / private mesh host.
    pub is_tailscale: bool,
    /// Current connection status.
    pub status: ConnectionStatus,
}

/// Error returned by protocol parsing or adapter operations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProtocolError {
    /// Input pairing URL or host:port could not be parsed.
    InvalidEndpoint(String),
    /// Wire payload failed JSON or schema decoding.
    MalformedFrame(String),
    /// Network transport or WebSocket handshake failed.
    Transport(String),
    /// Remote server rejected authentication or authorization.
    Unauthorized(String),
    /// Requested resource (workspace, thread, checkpoint, approval) was not found.
    NotFound(String),
    /// Operation is not supported by this backend.
    Unsupported(String),
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidEndpoint(msg) => write!(f, "invalid endpoint: {msg}"),
            Self::MalformedFrame(msg) => write!(f, "malformed wire frame: {msg}"),
            Self::Transport(msg) => write!(f, "transport error: {msg}"),
            Self::Unauthorized(msg) => write!(f, "unauthorized: {msg}"),
            Self::NotFound(msg) => write!(f, "not found: {msg}"),
            Self::Unsupported(msg) => write!(f, "unsupported: {msg}"),
        }
    }
}

impl std::error::Error for ProtocolError {}

impl HostConnection {
    /// Parses a scanned QR payload, pasted pairing URL, or direct `host:port` string and
    /// auto-detects the protocol (`T3Server`, `PaseoDaemon`, or `Mock`).
    ///
    /// Accepted inputs include:
    /// - `mock://demo` — deterministic offline replay backend
    /// - `tcp://100.64.0.12:6767?ssl=true&password=secret` — Paseo-compatible direct daemon URI
    /// - `relay://relay.example.com:443/srv-1?key=<pubkey>&ssl=true` — Paseo-compatible relay URI
    /// - `https://host/#offer=<base64url-json>` — Paseo-compatible v2 pairing offer
    /// - `http://192.168.1.20:3773/?token=tok_abc` or `ws://100.64.0.5:3773/ws?ticket=t1` — T3-compatible
    /// - `scion://connect?protocol=t3&url=ws://...&token=...` — Scion Remote deep-link pairing
    /// - `100.64.0.12:6767` or `192.168.1.10:3773` — raw `host:port` (port `6767` -> Paseo, else T3)
    pub fn parse_pairing_input(raw: &str) -> Result<Self, ProtocolError> {
        let input = raw.trim();
        if input.is_empty() {
            return Err(ProtocolError::InvalidEndpoint("empty host input".into()));
        }

        if input.starts_with("mock://") || input.eq_ignore_ascii_case("mock") {
            return Ok(Self {
                id: "mock-local".into(),
                name: "Local Replay Demo".into(),
                protocol: ProtocolKind::Mock,
                ws_url: "mock://local".into(),
                http_url: None,
                auth: AuthKind::None,
                is_tailscale: false,
                status: ConnectionStatus::Connected,
            });
        }

        // Scion Remote universal deep link: scion://connect?protocol=t3|paseo&url=...&token=...
        if let Some(rest) = input.strip_prefix("scion://connect") {
            let query = rest.strip_prefix('?').unwrap_or("");
            let params = parse_query_params(query);
            let url = get_param(&params, "url")
                .ok_or_else(|| ProtocolError::InvalidEndpoint("missing url parameter".into()))?;
            let mut conn = Self::parse_pairing_input(&percent_decode(url))?;
            if let Some(proto) = get_param(&params, "protocol") {
                conn.protocol = match proto.to_ascii_lowercase().as_str() {
                    "paseo" | "daemon" => ProtocolKind::PaseoDaemon,
                    "t3" | "t3code" => ProtocolKind::T3Server,
                    "mock" => ProtocolKind::Mock,
                    _ => conn.protocol,
                };
            }
            if let Some(tok) = get_param(&params, "token") {
                conn.auth = AuthKind::BearerToken(percent_decode(tok));
            }
            if let Some(name) = get_param(&params, "name") {
                let decoded = percent_decode(name);
                if !decoded.is_empty() {
                    conn.name = decoded;
                }
            }
            return Ok(conn);
        }

        // Paseo-compatible `#offer=<base64url>` pairing URL
        if let Some(idx) = input.find("#offer=") {
            let encoded = input[idx + "#offer=".len()..].trim();
            return paseo::parse_offer_fragment(encoded);
        }

        // Paseo-compatible `#connect=<uri>` wrapper
        if let Some(idx) = input.find("#connect=") {
            let inner = percent_decode(input[idx + "#connect=".len()..].trim());
            return Self::parse_pairing_input(&inner);
        }

        // Paseo-compatible `relay://endpoint/serverId?key=...`
        if input.starts_with("relay://") {
            return paseo::parse_relay_uri(input);
        }

        // Paseo-compatible `tcp://host:port[?ssl=true&password=...]`
        if input.starts_with("tcp://") {
            return paseo::parse_tcp_uri(input);
        }

        // Standard `ws://`, `wss://`, `http://`, `https://`, or bare `host:port`
        let (scheme, remainder) = if let Some((s, r)) = input.split_once("://") {
            (s.to_ascii_lowercase(), r)
        } else {
            ("http".to_string(), input)
        };

        let (before_frag, frag) = match remainder.split_once('#') {
            Some((a, b)) => (a, Some(b)),
            None => (remainder, None),
        };
        let (before_query, query) = match before_frag.split_once('?') {
            Some((a, b)) => (a, Some(b)),
            None => (before_frag, None),
        };
        let (authority, path_part) = match before_query.split_once('/') {
            Some((a, p)) => (a, format!("/{p}")),
            None => (before_query, String::new()),
        };

        if authority.is_empty() {
            return Err(ProtocolError::InvalidEndpoint("missing hostname".into()));
        }

        let (host, port_opt) = split_host_port(authority)?;
        let use_tls = matches!(scheme.as_str(), "https" | "wss");
        let query_params = parse_query_params(query.unwrap_or(""));
        let frag_params = parse_query_params(frag.unwrap_or(""));

        let password = get_param(&query_params, "password")
            .or_else(|| get_param(&frag_params, "password"))
            .map(percent_decode);
        let token = get_param(&query_params, "token")
            .or_else(|| get_param(&frag_params, "token"))
            .map(percent_decode);
        let ticket = get_param(&query_params, "ticket")
            .or_else(|| get_param(&query_params, "wsTicket"))
            .map(percent_decode);

        let is_paseo_port = port_opt == Some(paseo::DEFAULT_DAEMON_PORT);
        let protocol = if is_paseo_port || (password.is_some() && token.is_none()) {
            ProtocolKind::PaseoDaemon
        } else {
            ProtocolKind::T3Server
        };

        let port_suffix = match port_opt {
            Some(p) => format!(":{p}"),
            None => String::new(),
        };
        let host_fmt = if host.contains(':') && !host.starts_with('[') {
            format!("[{host}]")
        } else {
            host.clone()
        };

        let ws_scheme = if use_tls { "wss" } else { "ws" };
        let http_scheme = if use_tls { "https" } else { "http" };
        let ws_path = if path_part.is_empty() || path_part == "/" {
            "/ws".to_string()
        } else if path_part.ends_with("/ws") {
            path_part
        } else {
            format!("{}/ws", path_part.trim_end_matches('/'))
        };

        let mut ws_url = format!("{ws_scheme}://{host_fmt}{port_suffix}{ws_path}");
        if let Some(ref t) = ticket {
            ws_url.push_str(&format!("?ticket={t}"));
        }
        let http_url = Some(format!("{http_scheme}://{host_fmt}{port_suffix}"));

        let auth = if let Some(t) = ticket {
            AuthKind::WsTicket(t)
        } else if let Some(tok) = token {
            AuthKind::BearerToken(tok)
        } else if let Some(pw) = password {
            AuthKind::Password(pw)
        } else {
            AuthKind::None
        };

        let is_tailscale = is_tailscale_host(&host);
        let id = format!(
            "{}-{}",
            match protocol {
                ProtocolKind::T3Server => "t3",
                ProtocolKind::PaseoDaemon => "paseo",
                ProtocolKind::Mock => "mock",
            },
            sanitize_id(&host)
        );
        let name = if let Some(p) = port_opt {
            format!("{host}:{p}")
        } else {
            host
        };

        Ok(Self {
            id,
            name,
            protocol,
            ws_url,
            http_url,
            auth,
            is_tailscale,
            status: ConnectionStatus::Disconnected,
        })
    }

    /// Returns the HTTP `Authorization` header value if this connection uses a bearer token.
    #[must_use]
    pub fn authorization_header(&self) -> Option<String> {
        match &self.auth {
            AuthKind::BearerToken(tok) if !tok.is_empty() => Some(format!("Bearer {tok}")),
            _ => None,
        }
    }
}

/// Git worktree metadata attached to a [`Workspace`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeInfo {
    /// Current git branch or ref name (e.g. `"feat/scion-go-cockpit"`).
    pub branch: String,
    /// True when this workspace is an isolated git worktree rather than the primary checkout.
    pub is_worktree: bool,
    /// Count of modified/untracked files in the working tree.
    pub dirty_files: usize,
    /// Commits ahead of upstream.
    pub ahead: usize,
    /// Commits behind upstream.
    pub behind: usize,
}

/// A remote project workspace managed by an agent server.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workspace {
    /// Server-assigned workspace identifier.
    pub id: String,
    /// Owning [`HostConnection::id`].
    pub host_id: String,
    /// Display name (typically repository or folder name).
    pub name: String,
    /// Remote filesystem path on the host machine.
    pub path: String,
    /// Git branch / worktree metadata.
    pub worktree: WorktreeInfo,
}

/// High-level execution state of an [`AgentThread`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ThreadStatus {
    /// Agent is actively generating tokens or running tools.
    Running,
    /// Agent is paused waiting for an inline Approve / Deny permission decision.
    NeedsApproval,
    /// Agent completed its latest turn and has unread results.
    Ready,
    /// Thread is quiet with no pending work.
    Idle,
}

impl ThreadStatus {
    /// Human-readable filter label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Running => "Running",
            Self::NeedsApproval => "Needs Approval",
            Self::Ready => "Ready",
            Self::Idle => "Idle",
        }
    }
}

/// Available model / provider choice for mid-thread switching.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelOption {
    /// Provider slug (e.g. `"anthropic"`, `"openai"`, `"google"`).
    pub provider: String,
    /// Model identifier (e.g. `"claude-sonnet-4"`, `"gpt-5-codex"`, `"gemini-2.5-pro"`).
    pub model_id: String,
    /// Concise display label shown in the composer pill.
    pub label: String,
}

/// Status of an individual tool invocation inside a turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToolCallStatus {
    /// Tool is still running.
    Running,
    /// Tool succeeded.
    Succeeded,
    /// Tool returned an error.
    Failed,
}

/// Collapsible tool-call entry rendered inside a thread timeline.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCallInfo {
    /// Stable call ID.
    pub id: String,
    /// Tool name (e.g. `"shell"`, `"edit"`, `"read"`, `"search"`).
    pub name: String,
    /// Short one-line summary (e.g. `"cargo test -p scion-core"`).
    pub summary: String,
    /// Detailed arguments or output shown when expanded.
    pub detail: String,
    /// Execution status.
    pub status: ToolCallStatus,
}

/// Inline permission request requiring user approval before a sensitive action executes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalRequest {
    /// Server-assigned approval request ID.
    pub id: String,
    /// Owning thread ID.
    pub thread_id: String,
    /// Tool or capability requesting permission (e.g. `"shell"`, `"git_push"`, `"file_write"`).
    pub tool_name: String,
    /// Human-readable description of what will execute.
    pub description: String,
    /// Exact command or target path to inspect before approving.
    pub command_preview: String,
    /// Whether this request has already been decided.
    pub resolved: Option<ApprovalDecision>,
}

/// User decision for an [`ApprovalRequest`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ApprovalDecision {
    /// Approve this single invocation.
    ApproveOnce,
    /// Approve this tool for the rest of the session.
    ApproveSession,
    /// Deny the request.
    Deny,
}

impl ApprovalDecision {
    /// Short label for badges and audit logs.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::ApproveOnce => "Approved",
            Self::ApproveSession => "Approved (Session)",
            Self::Deny => "Denied",
        }
    }
}

/// Saved checkpoint before a turn, enabling "Edit from here" rollback.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checkpoint {
    /// Checkpoint identifier.
    pub id: String,
    /// Turn ordinal (1-based).
    pub turn_index: usize,
    /// Short preview of the user prompt that started this turn.
    pub prompt_preview: String,
    /// Optional git tree/commit ref captured at this checkpoint.
    pub git_ref: Option<String>,
    /// Files modified after this checkpoint.
    pub files_changed: usize,
}

/// One user + assistant exchange in an [`AgentThread`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Turn {
    /// Turn identifier.
    pub id: String,
    /// 1-based ordinal in the thread.
    pub ordinal: usize,
    /// User prompt text.
    pub user_prompt: String,
    /// Assistant Markdown response (updated incrementally while streaming).
    pub assistant_markdown: String,
    /// Tool calls invoked during this turn.
    pub tool_calls: Vec<ToolCallInfo>,
    /// Inline approval requests emitted during this turn.
    pub approvals: Vec<ApprovalRequest>,
    /// Optional checkpoint allowing "Edit from here" rollback to this turn.
    pub checkpoint: Option<Checkpoint>,
    /// True while assistant output is still streaming.
    pub streaming: bool,
}

/// Normalized coding-agent conversation thread.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentThread {
    /// Thread / agent session identifier.
    pub id: String,
    /// Owning [`Workspace::id`].
    pub workspace_id: String,
    /// Owning [`HostConnection::id`].
    pub host_id: String,
    /// Short thread title.
    pub title: String,
    /// Current status (`Running`, `NeedsApproval`, `Ready`, `Idle`).
    pub status: ThreadStatus,
    /// Unread delta/update count shown as a badge.
    pub unread_count: u32,
    /// Currently selected model for this thread.
    pub active_model: ModelOption,
    /// Ordered conversation turns.
    pub turns: Vec<Turn>,
    /// Last updated ISO-8601 timestamp or relative label.
    pub updated_at: String,
}

/// Incremental event emitted by an [`AgentBackend`] stream.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TurnEvent {
    /// A new user turn started.
    UserMessage {
        /// Owning thread ID.
        thread_id: String,
        /// Turn ID.
        turn_id: String,
        /// Prompt text.
        text: String,
    },
    /// Streaming Markdown text delta appended to the active assistant turn.
    AssistantDelta {
        /// Owning thread ID.
        thread_id: String,
        /// Turn ID.
        turn_id: String,
        /// Incremental UTF-8 Markdown chunk.
        delta: String,
    },
    /// Complete assistant message replacing or finalizing a turn's text.
    AssistantMessage {
        /// Owning thread ID.
        thread_id: String,
        /// Turn ID.
        turn_id: String,
        /// Full Markdown text.
        markdown: String,
    },
    /// Tool call started or updated.
    ToolCall {
        /// Owning thread ID.
        thread_id: String,
        /// Turn ID.
        turn_id: String,
        /// Tool call details.
        tool: ToolCallInfo,
    },
    /// Agent paused requesting user approval.
    ApprovalRequested(ApprovalRequest),
    /// Approval decision acknowledged by server.
    ApprovalResolved {
        /// Thread ID.
        thread_id: String,
        /// Approval ID.
        approval_id: String,
        /// Recorded decision.
        decision: ApprovalDecision,
    },
    /// Checkpoint recorded for rollback.
    CheckpointCreated {
        /// Thread ID.
        thread_id: String,
        /// Checkpoint details.
        checkpoint: Checkpoint,
    },
    /// Active turn completed cleanly.
    TurnCompleted {
        /// Thread ID.
        thread_id: String,
        /// Turn ID.
        turn_id: String,
    },
    /// Active turn failed with an error.
    TurnFailed {
        /// Thread ID.
        thread_id: String,
        /// Turn ID.
        turn_id: String,
        /// Error message.
        error: String,
    },
    /// Thread execution status changed.
    StatusChanged {
        /// Thread ID.
        thread_id: String,
        /// New status.
        status: ThreadStatus,
    },
}

/// Classification of a single line inside a unified diff hunk.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiffLineKind {
    /// Unchanged context line (`' '`).
    Context,
    /// Added line (`'+'`).
    Added,
    /// Removed line (`'-'`).
    Removed,
}

/// One line inside a [`DiffHunk`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffLine {
    /// Line classification.
    pub kind: DiffLineKind,
    /// Old file line number, if present.
    pub old_line: Option<u32>,
    /// New file line number, if present.
    pub new_line: Option<u32>,
    /// Text content without the leading `' '`/`'+'`/`'-'` marker.
    pub text: String,
}

/// One contiguous hunk (`@@ -a,b +c,d @@`) inside a [`FileDiff`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffHunk {
    /// Raw hunk header (`@@ -12,6 +12,9 @@ fn ...`).
    pub header: String,
    /// Starting line in the old file.
    pub old_start: u32,
    /// Starting line in the new file.
    pub new_start: u32,
    /// Lines inside this hunk.
    pub lines: Vec<DiffLine>,
}

/// Unified diff for a single file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileDiff {
    /// Relative repository path.
    pub path: String,
    /// Optional previous path for renames.
    pub old_path: Option<String>,
    /// Total added lines.
    pub additions: usize,
    /// Total removed lines.
    pub deletions: usize,
    /// Ordered hunks.
    pub hunks: Vec<DiffHunk>,
}

/// Git action triggered from the Diff & Git Review screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GitAction {
    /// Stage and commit changes.
    Commit,
    /// Push the current branch.
    Push,
    /// Open or update a pull request.
    CreatePr,
    /// Commit and push in one stacked action.
    CommitPush,
    /// Commit, push, and create a PR in one stacked action.
    CommitPushPr,
}

impl GitAction {
    /// Wire name compatible with `git.runStackedAction`.
    #[must_use]
    pub const fn wire_name(self) -> &'static str {
        match self {
            Self::Commit => "commit",
            Self::Push => "push",
            Self::CreatePr => "create_pr",
            Self::CommitPush => "commit_push",
            Self::CommitPushPr => "commit_push_pr",
        }
    }
}

/// Result of a [`GitAction`] RPC.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitActionResult {
    /// Action executed.
    pub action: GitAction,
    /// Short summary message (e.g. commit hash or PR URL).
    pub summary: String,
    /// Optional pull request URL when a PR was opened.
    pub pr_url: Option<String>,
}

/// Unified trait implemented by [`T3ServerAdapter`], [`PaseoDaemonAdapter`], and [`MockAgentBackend`].
pub trait AgentBackend: Send {
    /// Protocol implemented by this backend.
    fn protocol(&self) -> ProtocolKind;

    /// Returns the host connection descriptor and live status.
    fn host(&self) -> &HostConnection;

    /// Lists available workspaces on this host.
    fn workspaces(&self) -> Vec<Workspace>;

    /// Lists known threads across workspaces.
    fn threads(&self) -> Vec<AgentThread>;

    /// Lists selectable models/providers for mid-thread switching.
    fn models(&self) -> Vec<ModelOption>;

    /// Sends a new user message into `thread_id` (optionally switching model first).
    fn send_message(&mut self, thread_id: &str, text: &str) -> Result<String, ProtocolError>;

    /// Submits an Approve / Deny decision for a pending [`ApprovalRequest`].
    fn decide_approval(
        &mut self,
        thread_id: &str,
        approval_id: &str,
        decision: ApprovalDecision,
    ) -> Result<(), ProtocolError>;

    /// Rolls back `thread_id` to `checkpoint_id` ("Edit from here"), returning the restored prompt.
    fn rollback_to_checkpoint(
        &mut self,
        thread_id: &str,
        checkpoint_id: &str,
    ) -> Result<String, ProtocolError>;

    /// Switches the active model/provider on `thread_id` mid-thread.
    fn switch_model(&mut self, thread_id: &str, model: ModelOption) -> Result<(), ProtocolError>;

    /// Returns the unified diffs for `thread_id` (or working tree when `turn_id` is `None`).
    fn fetch_diff(
        &mut self,
        thread_id: &str,
        turn_id: Option<&str>,
    ) -> Result<Vec<FileDiff>, ProtocolError>;

    /// Runs a stacked git action (Commit / Push / PR) in `workspace_id`.
    fn run_git_action(
        &mut self,
        workspace_id: &str,
        action: GitAction,
        commit_message: Option<&str>,
    ) -> Result<GitActionResult, ProtocolError>;

    /// Drains any newly arrived streaming [`TurnEvent`]s without blocking the UI thread.
    fn drain_events(&mut self) -> Vec<TurnEvent>;
}

/// Computes deterministic capped exponential backoff delay in milliseconds (500ms -> 30s).
#[must_use]
pub const fn reconnect_backoff_ms(attempt: u32) -> u64 {
    let shift = if attempt == 0 {
        0
    } else if attempt > 6 {
        6
    } else {
        attempt - 1
    };
    let raw = 500u64 << shift;
    if raw > 30_000 { 30_000 } else { raw }
}

/// Parses a standard unified diff (`git diff` output) into structured [`FileDiff`] entries.
#[must_use]
pub fn parse_unified_diff(raw: &str) -> Vec<FileDiff> {
    let mut files: Vec<FileDiff> = Vec::new();
    let mut current_file: Option<FileDiff> = None;
    let mut current_hunk: Option<DiffHunk> = None;
    let mut old_ln: u32 = 0;
    let mut new_ln: u32 = 0;

    let flush_hunk = |file: &mut Option<FileDiff>, hunk: &mut Option<DiffHunk>| {
        if let (Some(f), Some(h)) = (file.as_mut(), hunk.take()) {
            f.hunks.push(h);
        }
    };
    let flush_file =
        |files: &mut Vec<FileDiff>, file: &mut Option<FileDiff>, hunk: &mut Option<DiffHunk>| {
            flush_hunk(file, hunk);
            if let Some(f) = file.take() {
                files.push(f);
            }
        };

    for line in raw.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            flush_file(&mut files, &mut current_file, &mut current_hunk);
            let mut parts = rest.split_whitespace();
            let a = parts.next().unwrap_or("").trim_start_matches("a/");
            let b = parts.next().unwrap_or(a).trim_start_matches("b/");
            current_file = Some(FileDiff {
                path: b.to_string(),
                old_path: (a != b && !a.is_empty()).then(|| a.to_string()),
                additions: 0,
                deletions: 0,
                hunks: Vec::new(),
            });
            continue;
        }

        if let Some(rest) = line.strip_prefix("+++ ") {
            let trimmed = rest.trim();
            if trimmed != "/dev/null" {
                let clean = trimmed.strip_prefix("b/").unwrap_or(trimmed);
                if let Some(f) = current_file.as_mut() {
                    if f.path.is_empty() {
                        f.path = clean.to_string();
                    }
                } else {
                    current_file = Some(FileDiff {
                        path: clean.to_string(),
                        old_path: None,
                        additions: 0,
                        deletions: 0,
                        hunks: Vec::new(),
                    });
                }
            }
            continue;
        }

        if line.starts_with("--- ") || line.starts_with("index ") || line.starts_with("new file") || line.starts_with("deleted file") {
            continue;
        }

        if line.starts_with("@@ ") {
            flush_hunk(&mut current_file, &mut current_hunk);
            let (os, ns) = parse_hunk_starts(line);
            old_ln = os;
            new_ln = ns;
            current_hunk = Some(DiffHunk {
                header: line.to_string(),
                old_start: os,
                new_start: ns,
                lines: Vec::new(),
            });
            continue;
        }

        if let (Some(f), Some(h)) = (current_file.as_mut(), current_hunk.as_mut()) {
            if let Some(text) = line.strip_prefix('+') {
                f.additions += 1;
                h.lines.push(DiffLine {
                    kind: DiffLineKind::Added,
                    old_line: None,
                    new_line: Some(new_ln),
                    text: text.to_string(),
                });
                new_ln = new_ln.saturating_add(1);
            } else if let Some(text) = line.strip_prefix('-') {
                f.deletions += 1;
                h.lines.push(DiffLine {
                    kind: DiffLineKind::Removed,
                    old_line: Some(old_ln),
                    new_line: None,
                    text: text.to_string(),
                });
                old_ln = old_ln.saturating_add(1);
            } else if let Some(text) = line.strip_prefix(' ') {
                h.lines.push(DiffLine {
                    kind: DiffLineKind::Context,
                    old_line: Some(old_ln),
                    new_line: Some(new_ln),
                    text: text.to_string(),
                });
                old_ln = old_ln.saturating_add(1);
                new_ln = new_ln.saturating_add(1);
            }
        }
    }

    flush_file(&mut files, &mut current_file, &mut current_hunk);
    files
}

fn parse_hunk_starts(header: &str) -> (u32, u32) {
    // Format: @@ -12,6 +14,9 @@ optional context
    let mut old_start = 1u32;
    let mut new_start = 1u32;
    for part in header.split_whitespace() {
        if let Some(rest) = part.strip_prefix('-') {
            let num = rest.split(',').next().unwrap_or("1");
            if let Ok(v) = num.parse::<u32>() {
                old_start = v;
            }
        } else if let Some(rest) = part.strip_prefix('+') {
            let num = rest.split(',').next().unwrap_or("1");
            if let Ok(v) = num.parse::<u32>() {
                new_start = v;
            }
        }
    }
    (old_start, new_start)
}

pub(crate) fn split_host_port(authority: &str) -> Result<(String, Option<u16>), ProtocolError> {
    if let Some(rest) = authority.strip_prefix('[') {
        let Some((host, after)) = rest.split_once(']') else {
            return Err(ProtocolError::InvalidEndpoint("unclosed IPv6 bracket".into()));
        };
        if after.is_empty() {
            return Ok((host.to_string(), None));
        }
        let Some(port_str) = after.strip_prefix(':') else {
            return Err(ProtocolError::InvalidEndpoint("invalid IPv6 port suffix".into()));
        };
        let port = port_str
            .parse::<u16>()
            .map_err(|_| ProtocolError::InvalidEndpoint(format!("invalid port '{port_str}'")))?;
        return Ok((host.to_string(), Some(port)));
    }
    if let Some((host, port_str)) = authority.rsplit_once(':')
        && !host.contains(':')
    {
        let port = port_str
            .parse::<u16>()
            .map_err(|_| ProtocolError::InvalidEndpoint(format!("invalid port '{port_str}'")))?;
        return Ok((host.to_string(), Some(port)));
    }
    Ok((authority.to_string(), None))
}

pub(crate) fn parse_query_params(query: &str) -> Vec<(String, String)> {
    query
        .split('&')
        .filter(|s| !s.is_empty())
        .map(|pair| match pair.split_once('=') {
            Some((k, v)) => (k.to_string(), v.to_string()),
            None => (pair.to_string(), String::new()),
        })
        .collect()
}

pub(crate) fn get_param<'a>(params: &'a [(String, String)], key: &str) -> Option<&'a str> {
    params
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v.as_str())
}

pub(crate) fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        if bytes[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

pub(crate) fn is_tailscale_host(host: &str) -> bool {
    let lower = host.to_ascii_lowercase();
    if lower.ends_with(".ts.net") {
        return true;
    }
    // Tailscale CGNAT range 100.64.0.0/10 (100.64..=100.127)
    let mut octets = lower.split('.');
    if let (Some("100"), Some(second), Some(_), Some(_), None) =
        (octets.next(), octets.next(), octets.next(), octets.next(), octets.next())
        && let Ok(v) = second.parse::<u8>()
    {
        return (64..=127).contains(&v);
    }
    false
}

pub(crate) fn sanitize_id(host: &str) -> String {
    host.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
        .collect()
}

/// Decodes a base64 or base64url string (with or without `=` padding) into raw bytes.
pub(crate) fn decode_base64_url(input: &str) -> Result<Vec<u8>, ProtocolError> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf: u32 = 0;
    let mut bits: u8 = 0;
    for b in input.bytes() {
        if b == b'=' || b.is_ascii_whitespace() {
            continue;
        }
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => {
                return Err(ProtocolError::InvalidEndpoint(
                    "invalid base64url character in pairing offer".into(),
                ));
            }
        };
        buf = (buf << 6) | u32::from(val);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1u32 << bits) - 1;
        }
    }
    Ok(out)
}
