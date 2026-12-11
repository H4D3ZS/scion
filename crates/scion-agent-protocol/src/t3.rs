//! Unofficial clean-room client adapter compatible with T3 Code WebSocket/HTTP servers.
//!
//! Speaks the T3-compatible JSON-RPC envelope over `/ws` (`orchestration.subscribeShell`,
//! `orchestration.subscribeThread`, `orchestration.dispatchCommand`, `orchestration.getTurnDiff`,
//! `orchestration.getFullThreadDiff`, `git.runStackedAction`, `server.probe`) with Bearer token
//! or short-lived `wsTicket` authentication.

use std::collections::VecDeque;

use scion_net::ws::{self, Message, WebSocket};
use serde_json::{Value, json};

use crate::{
    AgentBackend, AgentThread, ApprovalDecision, ApprovalRequest, Checkpoint, ConnectionStatus,
    FileDiff, GitAction, GitActionResult, HostConnection, ModelOption, ProtocolError, ProtocolKind,
    ThreadStatus, ToolCallInfo, ToolCallStatus, Turn, TurnEvent, Workspace, WorktreeInfo,
    parse_unified_diff, reconnect_backoff_ms,
};

/// Default T3-compatible local server port.
pub const DEFAULT_T3_PORT: u16 = 3773;

/// Orchestration protocol version header expected by T3-compatible HTTP endpoints.
pub const ORCHESTRATION_PROTOCOL_HEADER: &str = "x-t3-orchestration-protocol";

/// Clean-room RPC method constants matching T3-compatible servers.
pub mod methods {
    /// Server liveness & capability probe.
    pub const SERVER_PROBE: &str = "server.probe";
    /// Subscribe to workspace & thread shell snapshot updates.
    pub const SUBSCRIBE_SHELL: &str = "orchestration.subscribeShell";
    /// Subscribe to live events for a single thread.
    pub const SUBSCRIBE_THREAD: &str = "orchestration.subscribeThread";
    /// Dispatch a thread command (send message, approve/deny, rollback checkpoint, interrupt).
    pub const DISPATCH_COMMAND: &str = "orchestration.dispatchCommand";
    /// Fetch unified diff for a specific turn.
    pub const GET_TURN_DIFF: &str = "orchestration.getTurnDiff";
    /// Fetch full thread unified diff.
    pub const GET_FULL_THREAD_DIFF: &str = "orchestration.getFullThreadDiff";
    /// Execute a stacked git workflow (`commit`, `push`, `create_pr`, `commit_push`, `commit_push_pr`).
    pub const GIT_RUN_STACKED_ACTION: &str = "git.runStackedAction";
}

/// Outbound JSON-RPC frame helper for T3-compatible WebSocket connections.
#[must_use]
pub fn encode_rpc_request(request_id: &str, method: &str, payload: Value) -> String {
    json!({
        "id": request_id,
        "method": method,
        "payload": payload,
    })
    .to_string()
}

/// Unofficial client adapter compatible with T3 Code servers.
pub struct T3ServerAdapter {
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

impl T3ServerAdapter {
    /// Creates a new adapter targeting `host` (call [`Self::connect`] to open the live socket).
    #[must_use]
    pub fn new(mut host: HostConnection) -> Self {
        host.protocol = ProtocolKind::T3Server;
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

    /// Opens the WebSocket connection via `scion-net` and queues initial `server.probe` and
    /// `orchestration.subscribeShell` requests.
    pub fn connect(&mut self) -> Result<(), ProtocolError> {
        self.host.status = ConnectionStatus::Connecting;
        let url = self.authenticated_ws_url();
        match ws::connect(&url) {
            Ok(sock) => {
                self.socket = Some(sock);
                self.reconnect_attempt = 0;
                self.host.status = ConnectionStatus::Connected;
                self.send_rpc(methods::SERVER_PROBE, json!({}))?;
                self.send_rpc(methods::SUBSCRIBE_SHELL, json!({}))?;
                Ok(())
            }
            Err(err) => {
                self.schedule_reconnect(&err.to_string());
                Err(ProtocolError::Transport(err.to_string()))
            }
        }
    }

    /// Records a transient disconnect and advances the exponential backoff state.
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

    /// Closes any active WebSocket cleanly.
    pub fn disconnect(&mut self) {
        self.socket = None;
        self.host.status = ConnectionStatus::Disconnected;
    }

    /// Returns the WebSocket URL with `ticket` or `token` query parameter if present.
    #[must_use]
    pub fn authenticated_ws_url(&self) -> String {
        match &self.host.auth {
            crate::AuthKind::BearerToken(tok) if !self.host.ws_url.contains("token=") => {
                let sep = if self.host.ws_url.contains('?') { '&' } else { '?' };
                format!("{}{sep}token={tok}", self.host.ws_url)
            }
            _ => self.host.ws_url.clone(),
        }
    }

    /// Subscribes to live turn events for `thread_id`.
    pub fn subscribe_thread(&mut self, thread_id: &str) -> Result<String, ProtocolError> {
        self.send_rpc(methods::SUBSCRIBE_THREAD, json!({ "threadId": thread_id }))
    }

    /// Returns recorded outbound wire frames (useful for diagnostics and protocol tests).
    #[must_use]
    pub fn outbound_frames(&self) -> &[String] {
        &self.outbound_log
    }

    /// Returns a mutable reference to the underlying live [`WebSocket`], if connected.
    pub fn socket_mut(&mut self) -> Option<&mut WebSocket> {
        self.socket.as_mut()
    }

    /// Decodes a single inbound JSON text frame from a T3-compatible server, updating local state
    /// and queueing normalized [`TurnEvent`]s.
    pub fn ingest_wire_frame(&mut self, raw_json: &str) -> Result<Vec<TurnEvent>, ProtocolError> {
        let val: Value = serde_json::from_str(raw_json)
            .map_err(|e| ProtocolError::MalformedFrame(e.to_string()))?;

        // Auth failure envelope
        if val.get("code").and_then(Value::as_str) == Some("unauthorized")
            || val.get("reason").and_then(Value::as_str) == Some("invalid_credential")
        {
            let msg = val
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("server rejected credentials")
                .to_string();
            self.host.status = ConnectionStatus::Error(msg.clone());
            return Err(ProtocolError::Unauthorized(msg));
        }

        let mut emitted = Vec::new();
        let kind = val
            .get("event")
            .or_else(|| val.get("type"))
            .or_else(|| val.get("method"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let payload = val.get("payload").or_else(|| val.get("result")).unwrap_or(&val);

        match kind {
            "shell.snapshot" | "orchestration.shellSnapshot" => {
                if let Some(ws_arr) = payload.get("workspaces").and_then(Value::as_array) {
                    self.workspaces = ws_arr
                        .iter()
                        .filter_map(|w| parse_workspace(w, &self.host.id))
                        .collect();
                }
                if let Some(th_arr) = payload.get("threads").and_then(Value::as_array) {
                    self.threads = th_arr
                        .iter()
                        .filter_map(|t| parse_thread(t, &self.host.id, &self.models[0]))
                        .collect();
                }
            }
            "turn.delta" | "assistant.delta" => {
                let thread_id = str_field(payload, &["threadId", "thread_id"]);
                let turn_id = str_field(payload, &["turnId", "turn_id"]);
                let delta = str_field(payload, &["delta", "text"]);
                if !thread_id.is_empty() {
                    self.append_delta(&thread_id, &turn_id, &delta);
                    emitted.push(TurnEvent::AssistantDelta {
                        thread_id,
                        turn_id,
                        delta,
                    });
                }
            }
            "turn.toolCall" | "tool.call" => {
                let thread_id = str_field(payload, &["threadId", "thread_id"]);
                let turn_id = str_field(payload, &["turnId", "turn_id"]);
                let tool = ToolCallInfo {
                    id: str_field(payload, &["callId", "id"]),
                    name: str_field(payload, &["tool", "name"]),
                    summary: str_field(payload, &["summary", "title"]),
                    detail: str_field(payload, &["detail", "output"]),
                    status: match payload.get("status").and_then(Value::as_str) {
                        Some("running") => ToolCallStatus::Running,
                        Some("failed") | Some("error") => ToolCallStatus::Failed,
                        _ => ToolCallStatus::Succeeded,
                    },
                };
                if !thread_id.is_empty() {
                    self.record_tool_call(&thread_id, &turn_id, tool.clone());
                    emitted.push(TurnEvent::ToolCall {
                        thread_id,
                        turn_id,
                        tool,
                    });
                }
            }
            "approval.requested" | "permission.requested" => {
                let req = ApprovalRequest {
                    id: str_field(payload, &["approvalId", "requestId", "id"]),
                    thread_id: str_field(payload, &["threadId", "thread_id"]),
                    tool_name: str_field(payload, &["tool", "toolName"]),
                    description: str_field(payload, &["description", "title"]),
                    command_preview: str_field(payload, &["command", "preview"]),
                    resolved: None,
                };
                if !req.thread_id.is_empty() {
                    self.set_thread_status(&req.thread_id, ThreadStatus::NeedsApproval);
                    self.attach_approval(req.clone());
                    emitted.push(TurnEvent::ApprovalRequested(req));
                }
            }
            "approval.resolved" | "permission.resolved" => {
                let thread_id = str_field(payload, &["threadId", "thread_id"]);
                let approval_id = str_field(payload, &["approvalId", "requestId", "id"]);
                let decision = parse_decision(payload.get("decision").and_then(Value::as_str));
                self.mark_approval_resolved(&thread_id, &approval_id, decision);
                emitted.push(TurnEvent::ApprovalResolved {
                    thread_id,
                    approval_id,
                    decision,
                });
            }
            "checkpoint.created" => {
                let thread_id = str_field(payload, &["threadId", "thread_id"]);
                let checkpoint = Checkpoint {
                    id: str_field(payload, &["checkpointId", "id"]),
                    turn_index: payload
                        .get("turnIndex")
                        .and_then(Value::as_u64)
                        .unwrap_or(1) as usize,
                    prompt_preview: str_field(payload, &["promptPreview", "prompt"]),
                    git_ref: payload.get("gitRef").and_then(Value::as_str).map(String::from),
                    files_changed: payload
                        .get("filesChanged")
                        .and_then(Value::as_u64)
                        .unwrap_or(0) as usize,
                };
                emitted.push(TurnEvent::CheckpointCreated {
                    thread_id,
                    checkpoint,
                });
            }
            "turn.completed" => {
                let thread_id = str_field(payload, &["threadId", "thread_id"]);
                let turn_id = str_field(payload, &["turnId", "turn_id"]);
                self.set_thread_status(&thread_id, ThreadStatus::Ready);
                if let Some(turn) = self.find_turn_mut(&thread_id, &turn_id) {
                    turn.streaming = false;
                }
                emitted.push(TurnEvent::TurnCompleted { thread_id, turn_id });
            }
            "diff.result" | "orchestration.diff" => {
                if let Some(unified) = payload.get("unifiedDiff").or_else(|| payload.get("diff")).and_then(Value::as_str) {
                    self.diffs = parse_unified_diff(unified);
                }
            }
            _ => {
                // Also handle generic RPC responses that carry a `unifiedDiff` directly.
                if let Some(unified) = payload.get("unifiedDiff").and_then(Value::as_str) {
                    self.diffs = parse_unified_diff(unified);
                }
            }
        }

        self.events.extend(emitted.iter().cloned());
        Ok(emitted)
    }

    fn send_rpc(&mut self, method: &str, payload: Value) -> Result<String, ProtocolError> {
        let req_id = format!("t3-req-{}", self.next_req_id);
        self.next_req_id += 1;
        let frame = encode_rpc_request(&req_id, method, payload);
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
            title: format!("Thread {thread_id}"),
            status: ThreadStatus::Running,
            unread_count: 0,
            active_model: self.models[0].clone(),
            turns: Vec::new(),
            updated_at: "now".into(),
        });
        let last = self.threads.len() - 1;
        &mut self.threads[last]
    }

    fn find_turn_mut(&mut self, thread_id: &str, turn_id: &str) -> Option<&mut Turn> {
        let thread = self.threads.iter_mut().find(|t| t.id == thread_id)?;
        thread.turns.iter_mut().find(|turn| turn.id == turn_id)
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
            if let Some(existing) = turn.tool_calls.iter_mut().find(|c| c.id == tool.id) {
                *existing = tool;
            } else {
                turn.tool_calls.push(tool);
            }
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

    fn set_thread_status(&mut self, thread_id: &str, status: ThreadStatus) {
        if let Some(thread) = self.threads.iter_mut().find(|t| t.id == thread_id) {
            thread.status = status;
        }
    }
}

impl AgentBackend for T3ServerAdapter {
    fn protocol(&self) -> ProtocolKind {
        ProtocolKind::T3Server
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
        let model = self
            .threads
            .iter()
            .find(|t| t.id == thread_id)
            .map(|t| t.active_model.clone())
            .unwrap_or_else(|| self.models[0].clone());
        let turn_id = self.send_rpc(
            methods::DISPATCH_COMMAND,
            json!({
                "type": "sendMessage",
                "threadId": thread_id,
                "text": text,
                "provider": model.provider,
                "model": model.model_id,
            }),
        )?;
        let thread = self.ensure_thread_mut(thread_id);
        let ordinal = thread.turns.len() + 1;
        thread.status = ThreadStatus::Running;
        thread.turns.push(Turn {
            id: turn_id.clone(),
            ordinal,
            user_prompt: text.to_string(),
            assistant_markdown: String::new(),
            tool_calls: Vec::new(),
            approvals: Vec::new(),
            checkpoint: Some(Checkpoint {
                id: format!("cp-{ordinal}"),
                turn_index: ordinal,
                prompt_preview: text.chars().take(60).collect(),
                git_ref: None,
                files_changed: 0,
            }),
            streaming: true,
        });
        Ok(turn_id)
    }

    fn decide_approval(
        &mut self,
        thread_id: &str,
        approval_id: &str,
        decision: ApprovalDecision,
    ) -> Result<(), ProtocolError> {
        let decision_str = match decision {
            ApprovalDecision::ApproveOnce => "approve_once",
            ApprovalDecision::ApproveSession => "approve_session",
            ApprovalDecision::Deny => "deny",
        };
        self.send_rpc(
            methods::DISPATCH_COMMAND,
            json!({
                "type": "respondApproval",
                "threadId": thread_id,
                "approvalId": approval_id,
                "decision": decision_str,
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
        self.send_rpc(
            methods::DISPATCH_COMMAND,
            json!({
                "type": "revertToCheckpoint",
                "threadId": thread_id,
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
        self.send_rpc(
            methods::DISPATCH_COMMAND,
            json!({
                "type": "setModel",
                "threadId": thread_id,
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
        match turn_id {
            Some(tid) => {
                self.send_rpc(
                    methods::GET_TURN_DIFF,
                    json!({ "threadId": thread_id, "turnId": tid }),
                )?;
            }
            None => {
                self.send_rpc(
                    methods::GET_FULL_THREAD_DIFF,
                    json!({ "threadId": thread_id }),
                )?;
            }
        }
        Ok(self.diffs.clone())
    }

    fn run_git_action(
        &mut self,
        workspace_id: &str,
        action: GitAction,
        commit_message: Option<&str>,
    ) -> Result<GitActionResult, ProtocolError> {
        let cwd = self
            .workspaces
            .iter()
            .find(|w| w.id == workspace_id)
            .map_or_else(|| workspace_id.to_string(), |w| w.path.clone());
        let action_id = self.send_rpc(
            methods::GIT_RUN_STACKED_ACTION,
            json!({
                "cwd": cwd,
                "action": action.wire_name(),
                "commitMessage": commit_message,
            }),
        )?;
        Ok(GitActionResult {
            action,
            summary: format!("Dispatched {} ({action_id})", action.wire_name()),
            pr_url: None,
        })
    }

    fn drain_events(&mut self) -> Vec<TurnEvent> {
        self.events.drain(..).collect()
    }
}

/// Processes a single incoming [`Message`] from a live socket through [`T3ServerAdapter::ingest_wire_frame`].
pub fn handle_socket_message(
    adapter: &mut T3ServerAdapter,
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
            provider: "anthropic".into(),
            model_id: "claude-sonnet-4".into(),
            label: "Claude Sonnet".into(),
        },
        ModelOption {
            provider: "openai".into(),
            model_id: "gpt-5-codex".into(),
            label: "GPT-5 Codex".into(),
        },
        ModelOption {
            provider: "google".into(),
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

fn parse_decision(raw: Option<&str>) -> ApprovalDecision {
    match raw {
        Some("approve_session") | Some("allow_always") => ApprovalDecision::ApproveSession,
        Some("deny") | Some("reject") => ApprovalDecision::Deny,
        _ => ApprovalDecision::ApproveOnce,
    }
}

fn parse_workspace(val: &Value, host_id: &str) -> Option<Workspace> {
    let id = str_field(val, &["id", "workspaceId"]);
    if id.is_empty() {
        return None;
    }
    Some(Workspace {
        id,
        host_id: host_id.to_string(),
        name: str_field(val, &["name", "title"]),
        path: str_field(val, &["cwd", "path"]),
        worktree: WorktreeInfo {
            branch: {
                let b = str_field(val, &["branch", "refName"]);
                if b.is_empty() { "main".into() } else { b }
            },
            is_worktree: val.get("isWorktree").and_then(Value::as_bool).unwrap_or(false),
            dirty_files: val.get("dirtyFiles").and_then(Value::as_u64).unwrap_or(0) as usize,
            ahead: val.get("ahead").and_then(Value::as_u64).unwrap_or(0) as usize,
            behind: val.get("behind").and_then(Value::as_u64).unwrap_or(0) as usize,
        },
    })
}

fn parse_thread(val: &Value, host_id: &str, default_model: &ModelOption) -> Option<AgentThread> {
    let id = str_field(val, &["id", "threadId"]);
    if id.is_empty() {
        return None;
    }
    let status = match val.get("status").and_then(Value::as_str) {
        Some("running") => ThreadStatus::Running,
        Some("needs_approval") | Some("waiting_permission") => ThreadStatus::NeedsApproval,
        Some("ready") | Some("completed") => ThreadStatus::Ready,
        _ => ThreadStatus::Idle,
    };
    Some(AgentThread {
        id,
        workspace_id: str_field(val, &["workspaceId", "projectId"]),
        host_id: host_id.to_string(),
        title: {
            let t = str_field(val, &["title", "name"]);
            if t.is_empty() { "Untitled thread".into() } else { t }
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
