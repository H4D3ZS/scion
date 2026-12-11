//! Unofficial clean-room client adapter compatible with Paseo daemons (`:6767` `/ws`).
//!
//! Supports direct `tcp://<host>:6767[?ssl=true&password=...]` endpoints, Tailscale addresses,
//! `relay://<endpoint>/<serverId>?key=<pubkey>` URIs, and `#offer=<base64url>` v2 pairing offers.
//! Normalizes Paseo's workspace, agent, timeline, and permission wire frames into [`crate::AgentBackend`].

use std::collections::VecDeque;

use scion_net::ws::{self, Message, WebSocket};
use serde_json::{Value, json};

use crate::{
    AgentBackend, AgentThread, ApprovalDecision, ApprovalRequest, AuthKind, Checkpoint,
    ConnectionStatus, FileDiff, GitAction, GitActionResult, HostConnection, ModelOption,
    ProtocolError, ProtocolKind, ThreadStatus, ToolCallInfo, ToolCallStatus, Turn, TurnEvent,
    Workspace, WorktreeInfo, decode_base64_url, get_param, is_tailscale_host, parse_query_params,
    parse_unified_diff, percent_decode, reconnect_backoff_ms, sanitize_id, split_host_port,
};

/// Default Paseo-compatible daemon TCP/WebSocket port.
pub const DEFAULT_DAEMON_PORT: u16 = 6767;

/// Clean-room wire message type constants compatible with Paseo daemons.
pub mod wire {
    /// Fetch workspaces list.
    pub const FETCH_WORKSPACES_REQUEST: &str = "fetch_workspaces_request";
    /// Fetch active agents/threads list.
    pub const FETCH_AGENTS_REQUEST: &str = "fetch_agents_request";
    /// Fetch turn history for an agent.
    pub const FETCH_AGENT_HISTORY_REQUEST: &str = "fetch_agent_history_request";
    /// Send a user message to an agent.
    pub const SEND_AGENT_MESSAGE_REQUEST: &str = "send_agent_message_request";
    /// Respond to a permission request.
    pub const RESPOND_PERMISSION_REQUEST: &str = "respond_permission_request";
    /// Revert an agent to a prior checkpoint/turn.
    pub const REVERT_AGENT_REQUEST: &str = "revert_agent_request";
    /// Switch agent model/provider.
    pub const UPDATE_AGENT_REQUEST: &str = "update_agent_request";
    /// Request git diff for a workspace/agent.
    pub const GIT_DIFF_REQUEST: &str = "git_diff_request";
    /// Run a git commit/push/PR operation.
    pub const GIT_ACTION_REQUEST: &str = "git_action_request";
}

/// Parses a Paseo-compatible `tcp://host:port[?ssl=true&password=...]` URI.
pub fn parse_tcp_uri(input: &str) -> Result<HostConnection, ProtocolError> {
    let rest = input
        .strip_prefix("tcp://")
        .ok_or_else(|| ProtocolError::InvalidEndpoint("expected tcp:// scheme".into()))?;
    let (authority, query) = match rest.split_once('?') {
        Some((a, q)) => (a.trim_end_matches('/'), Some(q)),
        None => (rest.trim_end_matches('/'), None),
    };
    let (host, port_opt) = split_host_port(authority)?;
    if host.is_empty() {
        return Err(ProtocolError::InvalidEndpoint("missing daemon host".into()));
    }
    let port = port_opt.unwrap_or(DEFAULT_DAEMON_PORT);
    let params = parse_query_params(query.unwrap_or(""));
    let use_tls = get_param(&params, "ssl").is_some_and(|v| v.eq_ignore_ascii_case("true"));
    let password = get_param(&params, "password").map(percent_decode);

    let ws_scheme = if use_tls { "wss" } else { "ws" };
    let host_fmt = if host.contains(':') { format!("[{host}]") } else { host.clone() };
    let ws_url = format!("{ws_scheme}://{host_fmt}:{port}/ws");

    Ok(HostConnection {
        id: format!("paseo-{}", sanitize_id(&host)),
        name: format!("{host}:{port}"),
        protocol: ProtocolKind::PaseoDaemon,
        ws_url,
        http_url: None,
        auth: match password {
            Some(pw) if !pw.is_empty() => AuthKind::Password(pw),
            _ => AuthKind::None,
        },
        is_tailscale: is_tailscale_host(&host),
        status: ConnectionStatus::Disconnected,
    })
}

/// Parses a Paseo-compatible `relay://<endpoint>/<serverId>?key=<pubkey>[&ssl=true&password=...]` URI.
pub fn parse_relay_uri(input: &str) -> Result<HostConnection, ProtocolError> {
    let rest = input
        .strip_prefix("relay://")
        .ok_or_else(|| ProtocolError::InvalidEndpoint("expected relay:// scheme".into()))?;
    let (before_query, query) = match rest.split_once('?') {
        Some((a, q)) => (a, q),
        None => {
            return Err(ProtocolError::InvalidEndpoint(
                "relay URI missing ?key= query parameter".into(),
            ));
        }
    };
    let (endpoint, server_id_raw) = before_query.split_once('/').ok_or_else(|| {
        ProtocolError::InvalidEndpoint("relay URI missing /<serverId> path".into())
    })?;
    let server_id = percent_decode(server_id_raw);
    if endpoint.is_empty() || server_id.is_empty() || server_id.contains('/') {
        return Err(ProtocolError::InvalidEndpoint(
            "relay URI requires valid endpoint and serverId".into(),
        ));
    }
    let (host, port_opt) = split_host_port(endpoint)?;
    let port = port_opt.unwrap_or(443);
    let params = parse_query_params(query);
    let key = get_param(&params, "key")
        .map(percent_decode)
        .filter(|k| !k.is_empty())
        .ok_or_else(|| ProtocolError::InvalidEndpoint("relay URI missing key".into()))?;
    let use_tls = get_param(&params, "ssl").is_some_and(|v| v.eq_ignore_ascii_case("true"))
        || port == 443;
    let password = get_param(&params, "password").map(percent_decode);

    let ws_scheme = if use_tls { "wss" } else { "ws" };
    let host_fmt = if host.contains(':') { format!("[{host}]") } else { host.clone() };
    let ws_url = format!(
        "{ws_scheme}://{host_fmt}:{port}/ws?serverId={server_id}&role=client&v=2"
    );

    Ok(HostConnection {
        id: format!("paseo-{}", sanitize_id(&server_id)),
        name: format!("{server_id} ({host})"),
        protocol: ProtocolKind::PaseoDaemon,
        ws_url,
        http_url: None,
        auth: AuthKind::RelayOffer {
            server_id,
            daemon_public_key_b64: key,
            password,
        },
        is_tailscale: is_tailscale_host(&host),
        status: ConnectionStatus::Disconnected,
    })
}

/// Parses a Paseo-compatible `#offer=<base64url>` JSON v2 pairing fragment.
pub fn parse_offer_fragment(base64url: &str) -> Result<HostConnection, ProtocolError> {
    let bytes = decode_base64_url(base64url)?;
    let val: Value = serde_json::from_slice(&bytes)
        .map_err(|e| ProtocolError::InvalidEndpoint(format!("invalid offer JSON: {e}")))?;
    if val.get("v").and_then(Value::as_u64) != Some(2) {
        return Err(ProtocolError::InvalidEndpoint(
            "unsupported pairing offer version (expected v=2)".into(),
        ));
    }
    let server_id = val
        .get("serverId")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ProtocolError::InvalidEndpoint("offer missing serverId".into()))?
        .to_string();
    let key = val
        .get("daemonPublicKeyB64")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            ProtocolError::InvalidEndpoint("offer missing daemonPublicKeyB64".into())
        })?
        .to_string();
    let relay = val
        .get("relay")
        .and_then(Value::as_object)
        .ok_or_else(|| ProtocolError::InvalidEndpoint("offer missing relay object".into()))?;
    let endpoint = relay
        .get("endpoint")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ProtocolError::InvalidEndpoint("offer missing relay.endpoint".into()))?;
    let (host, port_opt) = split_host_port(endpoint)?;
    let port = port_opt.unwrap_or(443);
    let use_tls = relay
        .get("useTls")
        .and_then(Value::as_bool)
        .unwrap_or(port == 443);

    let ws_scheme = if use_tls { "wss" } else { "ws" };
    let host_fmt = if host.contains(':') { format!("[{host}]") } else { host.clone() };
    let ws_url = format!(
        "{ws_scheme}://{host_fmt}:{port}/ws?serverId={server_id}&role=client&v=2"
    );

    Ok(HostConnection {
        id: format!("paseo-{}", sanitize_id(&server_id)),
        name: format!("{server_id} ({host})"),
        protocol: ProtocolKind::PaseoDaemon,
        ws_url,
        http_url: None,
        auth: AuthKind::RelayOffer {
            server_id,
            daemon_public_key_b64: key,
            password: None,
        },
        is_tailscale: is_tailscale_host(&host),
        status: ConnectionStatus::Disconnected,
    })
}

/// Unofficial client adapter compatible with Paseo daemons (`:6767`).
pub struct PaseoDaemonAdapter {
    host: HostConnection,
    socket: Option<WebSocket>,
    next_req_id: u64,
    reconnect_attempt: u32,
    workspaces: Vec<Workspace>,
    threads: Vec<AgentThread>,
    models: Vec<ModelOption>,
    diffs: Vec<FileDiff>,
    outbound_log: Vec<String>,
    events: VecDeque<TurnEvent>,
}

impl PaseoDaemonAdapter {
    /// Creates a new Paseo-compatible daemon adapter targeting `host`.
    #[must_use]
    pub fn new(mut host: HostConnection) -> Self {
        host.protocol = ProtocolKind::PaseoDaemon;
        Self {
            host,
            socket: None,
            next_req_id: 1,
            reconnect_attempt: 0,
            workspaces: Vec::new(),
            threads: Vec::new(),
            models: default_models(),
            diffs: Vec::new(),
            outbound_log: Vec::new(),
            events: VecDeque::new(),
        }
    }

    /// Connects to the daemon WebSocket (`/ws`) and requests initial workspaces & agents.
    pub fn connect(&mut self) -> Result<(), ProtocolError> {
        self.host.status = ConnectionStatus::Connecting;
        match ws::connect(&self.host.ws_url) {
            Ok(sock) => {
                self.socket = Some(sock);
                self.reconnect_attempt = 0;
                self.host.status = ConnectionStatus::Connected;
                if let AuthKind::Password(pw) = self.host.auth.clone() {
                    self.send_typed("authenticate_request", json!({ "password": pw }))?;
                }
                self.send_typed(wire::FETCH_WORKSPACES_REQUEST, json!({}))?;
                self.send_typed(wire::FETCH_AGENTS_REQUEST, json!({}))?;
                Ok(())
            }
            Err(err) => {
                self.schedule_reconnect(&err.to_string());
                Err(ProtocolError::Transport(err.to_string()))
            }
        }
    }

    /// Marks the daemon disconnected and advances exponential backoff state.
    pub fn schedule_reconnect(&mut self, _reason: &str) -> u64 {
        self.socket = None;
        self.reconnect_attempt = self.reconnect_attempt.saturating_add(1);
        let backoff_ms = reconnect_backoff_ms(self.reconnect_attempt);
        self.host.status = ConnectionStatus::Reconnecting {
            attempt: self.reconnect_attempt,
            backoff_ms,
        };
        backoff_ms
    }

    /// Closes the live socket cleanly.
    pub fn disconnect(&mut self) {
        self.socket = None;
        self.host.status = ConnectionStatus::Disconnected;
    }

    /// Returns recorded outbound JSON wire frames.
    #[must_use]
    pub fn outbound_frames(&self) -> &[String] {
        &self.outbound_log
    }

    /// Mutable access to the open [`WebSocket`], if connected.
    pub fn socket_mut(&mut self) -> Option<&mut WebSocket> {
        self.socket.as_mut()
    }

    /// Decodes an inbound Paseo-compatible daemon JSON frame and queues normalized [`TurnEvent`]s.
    pub fn ingest_wire_frame(&mut self, raw_json: &str) -> Result<Vec<TurnEvent>, ProtocolError> {
        let val: Value = serde_json::from_str(raw_json)
            .map_err(|e| ProtocolError::MalformedFrame(e.to_string()))?;

        let msg_type = val.get("type").and_then(Value::as_str).unwrap_or("");
        let payload = val.get("payload").unwrap_or(&val);
        let mut emitted = Vec::new();

        match msg_type {
            "fetch_workspaces_response" => {
                if let Some(arr) = payload.get("workspaces").and_then(Value::as_array) {
                    self.workspaces = arr
                        .iter()
                        .filter_map(|w| parse_workspace(w, &self.host.id))
                        .collect();
                }
            }
            "fetch_agents_response" => {
                if let Some(arr) = payload.get("agents").and_then(Value::as_array) {
                    self.threads = arr
                        .iter()
                        .filter_map(|a| parse_agent(a, &self.host.id, &self.models[0]))
                        .collect();
                }
            }
            "timeline" => {
                let thread_id = str_field(payload, &["agentId", "threadId"]);
                let turn_id = {
                    let t = str_field(payload, &["turnId"]);
                    if t.is_empty() { "turn-live".into() } else { t }
                };
                let item = payload.get("item").unwrap_or(payload);
                let item_type = item.get("type").and_then(Value::as_str).unwrap_or("");
                match item_type {
                    "assistant_message" => {
                        let text = str_field(item, &["text", "delta", "content"]);
                        self.append_delta(&thread_id, &turn_id, &text);
                        emitted.push(TurnEvent::AssistantDelta {
                            thread_id,
                            turn_id,
                            delta: text,
                        });
                    }
                    "tool_call" => {
                        let tool = ToolCallInfo {
                            id: str_field(item, &["callId", "id"]),
                            name: str_field(item, &["name", "tool"]),
                            summary: str_field(item, &["summary", "title"]),
                            detail: str_field(item, &["detail", "output"]),
                            status: match item.get("status").and_then(Value::as_str) {
                                Some("running") => ToolCallStatus::Running,
                                Some("failed") | Some("error") => ToolCallStatus::Failed,
                                _ => ToolCallStatus::Succeeded,
                            },
                        };
                        self.record_tool_call(&thread_id, &turn_id, tool.clone());
                        emitted.push(TurnEvent::ToolCall {
                            thread_id,
                            turn_id,
                            tool,
                        });
                    }
                    _ => {}
                }
            }
            "permission_requested" => {
                let req = ApprovalRequest {
                    id: str_field(payload, &["permissionId", "requestId", "id"]),
                    thread_id: str_field(payload, &["agentId", "threadId"]),
                    tool_name: str_field(payload, &["toolName", "tool"]),
                    description: str_field(payload, &["description", "title"]),
                    command_preview: str_field(payload, &["command", "input"]),
                    resolved: None,
                };
                if !req.thread_id.is_empty() {
                    self.attach_approval(req.clone());
                    emitted.push(TurnEvent::ApprovalRequested(req));
                }
            }
            "permission_resolved" => {
                let thread_id = str_field(payload, &["agentId", "threadId"]);
                let approval_id = str_field(payload, &["permissionId", "requestId", "id"]);
                let decision = match payload.get("decision").and_then(Value::as_str) {
                    Some("allow_session") | Some("approve_session") => {
                        ApprovalDecision::ApproveSession
                    }
                    Some("deny") | Some("reject") => ApprovalDecision::Deny,
                    _ => ApprovalDecision::ApproveOnce,
                };
                self.mark_approval_resolved(&thread_id, &approval_id, decision);
                emitted.push(TurnEvent::ApprovalResolved {
                    thread_id,
                    approval_id,
                    decision,
                });
            }
            "turn_completed" => {
                let thread_id = str_field(payload, &["agentId", "threadId"]);
                let turn_id = str_field(payload, &["turnId"]);
                if let Some(t) = self.threads.iter_mut().find(|t| t.id == thread_id) {
                    t.status = ThreadStatus::Ready;
                    if let Some(last) = t.turns.last_mut() {
                        last.streaming = false;
                    }
                }
                emitted.push(TurnEvent::TurnCompleted { thread_id, turn_id });
            }
            "turn_failed" => {
                let thread_id = str_field(payload, &["agentId", "threadId"]);
                let turn_id = str_field(payload, &["turnId"]);
                let error = str_field(payload, &["error", "message"]);
                emitted.push(TurnEvent::TurnFailed {
                    thread_id,
                    turn_id,
                    error,
                });
            }
            "git_diff_response" => {
                if let Some(diff_text) = payload.get("diff").and_then(Value::as_str) {
                    self.diffs = parse_unified_diff(diff_text);
                }
            }
            "auth_error" => {
                let msg = str_field(payload, &["error", "message"]);
                self.host.status = ConnectionStatus::Error(msg.clone());
                return Err(ProtocolError::Unauthorized(msg));
            }
            _ => {}
        }

        self.events.extend(emitted.iter().cloned());
        Ok(emitted)
    }

    fn send_typed(&mut self, msg_type: &str, mut body: Value) -> Result<String, ProtocolError> {
        let req_id = format!("paseo-req-{}", self.next_req_id);
        self.next_req_id += 1;
        if let Some(obj) = body.as_object_mut() {
            obj.insert("type".into(), Value::String(msg_type.into()));
            obj.insert("requestId".into(), Value::String(req_id.clone()));
        }
        let frame = body.to_string();
        self.outbound_log.push(frame.clone());
        if let Some(sock) = &self.socket {
            sock.send_text(frame);
        }
        Ok(req_id)
    }

    fn ensure_thread_mut(&mut self, thread_id: &str) -> &mut AgentThread {
        if let Some(idx) = self.threads.iter().position(|t| t.id == thread_id) {
            return &mut self.threads[idx];
        }
        self.threads.push(AgentThread {
            id: thread_id.to_string(),
            workspace_id: self
                .workspaces
                .first()
                .map_or_else(|| "default".into(), |w| w.id.clone()),
            host_id: self.host.id.clone(),
            title: format!("Agent {thread_id}"),
            status: ThreadStatus::Running,
            unread_count: 0,
            active_model: self.models[0].clone(),
            turns: Vec::new(),
            updated_at: "now".into(),
        });
        let last = self.threads.len() - 1;
        &mut self.threads[last]
    }

    fn append_delta(&mut self, thread_id: &str, turn_id: &str, delta: &str) {
        let thread = self.ensure_thread_mut(thread_id);
        thread.status = ThreadStatus::Running;
        thread.unread_count = thread.unread_count.saturating_add(1);
        if let Some(turn) = thread.turns.iter_mut().find(|t| t.id == turn_id) {
            turn.assistant_markdown.push_str(delta);
            turn.streaming = true;
        } else {
            let ordinal = thread.turns.len() + 1;
            thread.turns.push(Turn {
                id: turn_id.to_string(),
                ordinal,
                user_prompt: String::new(),
                assistant_markdown: delta.to_string(),
                tool_calls: Vec::new(),
                approvals: Vec::new(),
                checkpoint: None,
                streaming: true,
            });
        }
    }

    fn record_tool_call(&mut self, thread_id: &str, turn_id: &str, tool: ToolCallInfo) {
        let thread = self.ensure_thread_mut(thread_id);
        if let Some(turn) = thread.turns.iter_mut().find(|t| t.id == turn_id) {
            turn.tool_calls.push(tool);
        } else {
            let ordinal = thread.turns.len() + 1;
            thread.turns.push(Turn {
                id: turn_id.to_string(),
                ordinal,
                user_prompt: String::new(),
                assistant_markdown: String::new(),
                tool_calls: vec![tool],
                approvals: Vec::new(),
                checkpoint: None,
                streaming: true,
            });
        }
    }

    fn attach_approval(&mut self, req: ApprovalRequest) {
        let thread = self.ensure_thread_mut(&req.thread_id);
        thread.status = ThreadStatus::NeedsApproval;
        if let Some(last) = thread.turns.last_mut() {
            last.approvals.push(req);
        } else {
            thread.turns.push(Turn {
                id: "turn-1".into(),
                ordinal: 1,
                user_prompt: String::new(),
                assistant_markdown: String::new(),
                tool_calls: Vec::new(),
                approvals: vec![req],
                checkpoint: None,
                streaming: true,
            });
        }
    }

    fn mark_approval_resolved(
        &mut self,
        thread_id: &str,
        approval_id: &str,
        decision: ApprovalDecision,
    ) {
        if let Some(thread) = self.threads.iter_mut().find(|t| t.id == thread_id) {
            for turn in &mut thread.turns {
                for req in &mut turn.approvals {
                    if req.id == approval_id {
                        req.resolved = Some(decision);
                    }
                }
            }
            thread.status = ThreadStatus::Running;
        }
    }
}

impl AgentBackend for PaseoDaemonAdapter {
    fn protocol(&self) -> ProtocolKind {
        ProtocolKind::PaseoDaemon
    }

    fn host(&self) -> &HostConnection {
        &self.host
    }

    fn workspaces(&self) -> Vec<Workspace> {
        self.workspaces.clone()
    }

    fn threads(&self) -> Vec<AgentThread> {
        self.threads.clone()
    }

    fn models(&self) -> Vec<ModelOption> {
        self.models.clone()
    }

    fn send_message(&mut self, thread_id: &str, text: &str) -> Result<String, ProtocolError> {
        let req_id = self.send_typed(
            wire::SEND_AGENT_MESSAGE_REQUEST,
            json!({ "agentId": thread_id, "text": text }),
        )?;
        let thread = self.ensure_thread_mut(thread_id);
        let ordinal = thread.turns.len() + 1;
        thread.status = ThreadStatus::Running;
        thread.turns.push(Turn {
            id: req_id.clone(),
            ordinal,
            user_prompt: text.to_string(),
            assistant_markdown: String::new(),
            tool_calls: Vec::new(),
            approvals: Vec::new(),
            checkpoint: Some(Checkpoint {
                id: format!("paseo-cp-{ordinal}"),
                turn_index: ordinal,
                prompt_preview: text.chars().take(60).collect(),
                git_ref: None,
                files_changed: 0,
            }),
            streaming: true,
        });
        Ok(req_id)
    }

    fn decide_approval(
        &mut self,
        thread_id: &str,
        approval_id: &str,
        decision: ApprovalDecision,
    ) -> Result<(), ProtocolError> {
        let decision_wire = match decision {
            ApprovalDecision::ApproveOnce => "allow",
            ApprovalDecision::ApproveSession => "allow_session",
            ApprovalDecision::Deny => "deny",
        };
        self.send_typed(
            wire::RESPOND_PERMISSION_REQUEST,
            json!({
                "agentId": thread_id,
                "permissionId": approval_id,
                "decision": decision_wire,
            }),
        )?;
        self.mark_approval_resolved(thread_id, approval_id, decision);
        Ok(())
    }

    fn rollback_to_checkpoint(
        &mut self,
        thread_id: &str,
        checkpoint_id: &str,
    ) -> Result<String, ProtocolError> {
        self.send_typed(
            wire::REVERT_AGENT_REQUEST,
            json!({
                "agentId": thread_id,
                "checkpointId": checkpoint_id,
            }),
        )?;
        if let Some(thread) = self.threads.iter_mut().find(|t| t.id == thread_id)
            && let Some(pos) = thread.turns.iter().position(|turn| {
                turn.checkpoint
                    .as_ref()
                    .is_some_and(|cp| cp.id == checkpoint_id)
            })
        {
            let prompt = thread.turns[pos].user_prompt.clone();
            thread.turns.truncate(pos);
            thread.status = ThreadStatus::Idle;
            return Ok(prompt);
        }
        Ok(String::new())
    }

    fn switch_model(&mut self, thread_id: &str, model: ModelOption) -> Result<(), ProtocolError> {
        self.send_typed(
            wire::UPDATE_AGENT_REQUEST,
            json!({
                "agentId": thread_id,
                "provider": model.provider,
                "model": model.model_id,
            }),
        )?;
        if let Some(thread) = self.threads.iter_mut().find(|t| t.id == thread_id) {
            thread.active_model = model;
        }
        Ok(())
    }

    fn fetch_diff(
        &mut self,
        thread_id: &str,
        turn_id: Option<&str>,
    ) -> Result<Vec<FileDiff>, ProtocolError> {
        self.send_typed(
            wire::GIT_DIFF_REQUEST,
            json!({ "agentId": thread_id, "turnId": turn_id }),
        )?;
        Ok(self.diffs.clone())
    }

    fn run_git_action(
        &mut self,
        workspace_id: &str,
        action: GitAction,
        commit_message: Option<&str>,
    ) -> Result<GitActionResult, ProtocolError> {
        let req_id = self.send_typed(
            wire::GIT_ACTION_REQUEST,
            json!({
                "workspaceId": workspace_id,
                "action": action.wire_name(),
                "message": commit_message,
            }),
        )?;
        Ok(GitActionResult {
            action,
            summary: format!("Daemon dispatched {} ({req_id})", action.wire_name()),
            pr_url: None,
        })
    }

    fn drain_events(&mut self) -> Vec<TurnEvent> {
        self.events.drain(..).collect()
    }
}

/// Processes a single incoming [`Message`] from a live socket through [`PaseoDaemonAdapter::ingest_wire_frame`].
pub fn handle_socket_message(
    adapter: &mut PaseoDaemonAdapter,
    msg: Message,
) -> Result<Vec<TurnEvent>, ProtocolError> {
    match msg {
        Message::Text(text) => adapter.ingest_wire_frame(&text),
        Message::Binary(bytes) => {
            let text = String::from_utf8(bytes)
                .map_err(|e| ProtocolError::MalformedFrame(e.to_string()))?;
            adapter.ingest_wire_frame(&text)
        }
    }
}

fn default_models() -> Vec<ModelOption> {
    vec![
        ModelOption {
            provider: "claude".into(),
            model_id: "claude-sonnet-4".into(),
            label: "Claude Sonnet".into(),
        },
        ModelOption {
            provider: "codex".into(),
            model_id: "gpt-5-codex".into(),
            label: "Codex".into(),
        },
        ModelOption {
            provider: "gemini".into(),
            model_id: "gemini-2.5-pro".into(),
            label: "Gemini Pro".into(),
        },
    ]
}

fn str_field(val: &Value, keys: &[&str]) -> String {
    for key in keys {
        if let Some(s) = val.get(*key).and_then(Value::as_str) {
            return s.to_string();
        }
    }
    String::new()
}

fn parse_workspace(val: &Value, host_id: &str) -> Option<Workspace> {
    let id = str_field(val, &["id", "workspaceId"]);
    if id.is_empty() {
        return None;
    }
    Some(Workspace {
        id,
        host_id: host_id.to_string(),
        name: str_field(val, &["title", "name"]),
        path: str_field(val, &["cwd", "path"]),
        worktree: WorktreeInfo {
            branch: {
                let b = str_field(val, &["branch", "gitBranch"]);
                if b.is_empty() { "main".into() } else { b }
            },
            is_worktree: val.get("isWorktree").and_then(Value::as_bool).unwrap_or(true),
            dirty_files: val.get("dirtyFiles").and_then(Value::as_u64).unwrap_or(0) as usize,
            ahead: val.get("ahead").and_then(Value::as_u64).unwrap_or(0) as usize,
            behind: val.get("behind").and_then(Value::as_u64).unwrap_or(0) as usize,
        },
    })
}

fn parse_agent(val: &Value, host_id: &str, default_model: &ModelOption) -> Option<AgentThread> {
    let id = str_field(val, &["id", "agentId"]);
    if id.is_empty() {
        return None;
    }
    let status = match val.get("status").and_then(Value::as_str) {
        Some("running") | Some("working") => ThreadStatus::Running,
        Some("permission_required") | Some("needs_approval") => ThreadStatus::NeedsApproval,
        Some("ready") | Some("completed") => ThreadStatus::Ready,
        _ => ThreadStatus::Idle,
    };
    Some(AgentThread {
        id,
        workspace_id: str_field(val, &["workspaceId"]),
        host_id: host_id.to_string(),
        title: {
            let t = str_field(val, &["title", "name"]);
            if t.is_empty() { "Agent session".into() } else { t }
        },
        status,
        unread_count: val.get("unreadCount").and_then(Value::as_u64).unwrap_or(0) as u32,
        active_model: default_model.clone(),
        turns: Vec::new(),
        updated_at: {
            let u = str_field(val, &["updatedAt"]);
            if u.is_empty() { "just now".into() } else { u }
        },
    })
}
