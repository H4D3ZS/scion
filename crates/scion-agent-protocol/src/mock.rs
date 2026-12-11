//! Deterministic offline replay backend ([`MockAgentBackend`]) for unit tests, `scion verify`,
//! and the built-in showcase mode of Scion Go & Scion Remote.

use std::collections::VecDeque;

use crate::{
    AgentBackend, AgentThread, ApprovalDecision, ApprovalRequest, AuthKind, Checkpoint,
    ConnectionStatus, FileDiff, GitAction, GitActionResult, HostConnection, ModelOption,
    ProtocolError, ProtocolKind, ThreadStatus, ToolCallInfo, ToolCallStatus, Turn, TurnEvent,
    Workspace, WorktreeInfo, parse_unified_diff,
};

const SAMPLE_DIFF: &str = r#"diff --git a/crates/scion-ui/src/markdown.rs b/crates/scion-ui/src/markdown.rs
index 10ab34c..9f82d11 100644
--- a/crates/scion-ui/src/markdown.rs
+++ b/crates/scion-ui/src/markdown.rs
@@ -18,6 +18,9 @@ pub fn parse_markdown(input: &str) -> MarkdownDoc {
     let mut opts = Options::empty();
     opts.insert(Options::ENABLE_TABLES);
-    opts.insert(Options::ENABLE_STRIKETHROUGH);
+    // Strict double-tilde strikethrough only so single `~` prose ("~15 MB") never breaks.
+    let sanitized = escape_single_tildes(input);
+    opts.insert(Options::ENABLE_STRIKETHROUGH);
     MarkdownDoc::from_parser(Parser::new_ext(&sanitized, opts))
 }
diff --git a/crates/scion-net/src/reconnect.rs b/crates/scion-net/src/reconnect.rs
index 0000000..4bc1e21
--- /dev/null
+++ b/crates/scion-net/src/reconnect.rs
@@ -1,4 +1,6 @@
+pub struct ReconnectPolicy {
+    pub initial_ms: u64,
+    pub max_ms: u64,
+    pub max_attempts: Option<u32>,
+}
"#;

/// Deterministic in-memory coding-agent backend with realistic multi-workspace threads,
/// streaming Markdown, tool calls, inline approvals, checkpoints, and unified git diffs.
pub struct MockAgentBackend {
    host: HostConnection,
    workspaces: Vec<Workspace>,
    threads: Vec<AgentThread>,
    models: Vec<ModelOption>,
    diffs: Vec<FileDiff>,
    events: VecDeque<TurnEvent>,
    next_turn_seq: u32,
}

impl Default for MockAgentBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl MockAgentBackend {
    /// Constructs a pre-seeded deterministic replay backend.
    #[must_use]
    pub fn new() -> Self {
        let host = HostConnection {
            id: "mock-studio".into(),
            name: "MacBook-Air (Offline Demo)".into(),
            protocol: ProtocolKind::Mock,
            ws_url: "mock://local".into(),
            http_url: None,
            auth: AuthKind::None,
            is_tailscale: false,
            status: ConnectionStatus::Connected,
        };

        let models = vec![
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
        ];

        let workspaces = vec![
            Workspace {
                id: "ws-scion".into(),
                host_id: host.id.clone(),
                name: "scion".into(),
                path: "/Users/dev/scion".into(),
                worktree: WorktreeInfo {
                    branch: "feat/scion-go-cockpit".into(),
                    is_worktree: true,
                    dirty_files: 2,
                    ahead: 3,
                    behind: 0,
                },
            },
            Workspace {
                id: "ws-api".into(),
                host_id: host.id.clone(),
                name: "edge-gateway".into(),
                path: "/Users/dev/edge-gateway".into(),
                worktree: WorktreeInfo {
                    branch: "main".into(),
                    is_worktree: false,
                    dirty_files: 0,
                    ahead: 0,
                    behind: 1,
                },
            },
        ];

        let threads = vec![
            AgentThread {
                id: "th-markdown".into(),
                workspace_id: "ws-scion".into(),
                host_id: host.id.clone(),
                title: "Streaming Markdown & Diff Hunks".into(),
                status: ThreadStatus::NeedsApproval,
                unread_count: 2,
                active_model: models[0].clone(),
                updated_at: "1m ago".into(),
                turns: vec![
                    Turn {
                        id: "turn-1".into(),
                        ordinal: 1,
                        user_prompt: "Add strict double-tilde strikethrough so ~15 MB prose stays intact.".into(),
                        assistant_markdown: "Implemented `escape_single_tildes` before running `pulldown-cmark`.\n\n| Case | Input | Rendered |\n| --- | --- | --- |\n| Approx | `~15 MB` | ~15 MB |\n| Strike | `~~old~~` | ~~old~~ |\n\n```rust\nlet doc = parse_markdown(\"Uses ~15 MB RAM, ~~95 MB~~\");\n```".into(),
                        tool_calls: vec![
                            ToolCallInfo {
                                id: "tc-1".into(),
                                name: "edit".into(),
                                summary: "crates/scion-ui/src/markdown.rs (+12 -2)".into(),
                                detail: "Added strict double-tilde pass and GFM table emitter.".into(),
                                status: ToolCallStatus::Succeeded,
                            },
                            ToolCallInfo {
                                id: "tc-2".into(),
                                name: "shell".into(),
                                summary: "cargo test -p scion-ui markdown".into(),
                                detail: "running 6 tests ... test result: ok. 6 passed; 0 failed".into(),
                                status: ToolCallStatus::Succeeded,
                            },
                        ],
                        approvals: Vec::new(),
                        checkpoint: Some(Checkpoint {
                            id: "cp-1".into(),
                            turn_index: 1,
                            prompt_preview: "Add strict double-tilde strikethrough...".into(),
                            git_ref: Some("a1b2c3d".into()),
                            files_changed: 1,
                        }),
                        streaming: false,
                    },
                    Turn {
                        id: "turn-2".into(),
                        ordinal: 2,
                        user_prompt: "Run the full release audit and push the branch.".into(),
                        assistant_markdown: "All local unit tests are green (~12 ms total). Ready to run `scion check --strict` before pushing:".into(),
                        tool_calls: Vec::new(),
                        approvals: vec![ApprovalRequest {
                            id: "apr-1".into(),
                            thread_id: "th-markdown".into(),
                            tool_name: "shell".into(),
                            description: "Run strict 2.5.2 release binary audit".into(),
                            command_preview: "scion check --strict && git status -sb".into(),
                            resolved: None,
                        }],
                        checkpoint: Some(Checkpoint {
                            id: "cp-2".into(),
                            turn_index: 2,
                            prompt_preview: "Run the full release audit and push...".into(),
                            git_ref: Some("d4e5f6a".into()),
                            files_changed: 2,
                        }),
                        streaming: false,
                    },
                ],
            },
            AgentThread {
                id: "th-qr-dev".into(),
                workspace_id: "ws-scion".into(),
                host_id: host.id.clone(),
                title: "scion dev --qr LAN Server".into(),
                status: ThreadStatus::Running,
                unread_count: 1,
                active_model: models[1].clone(),
                updated_at: "now".into(),
                turns: vec![Turn {
                    id: "turn-1".into(),
                    ordinal: 1,
                    user_prompt: "Serve /manifest.json and /app.wasm with SHA-256 verification.".into(),
                    assistant_markdown: "Serving `scion://preview?url=http://192.168.1.24:8787/manifest.json` with live SSE reload notifications...".into(),
                    tool_calls: vec![ToolCallInfo {
                        id: "tc-qr-1".into(),
                        name: "shell".into(),
                        summary: "cargo build --release --target wasm32-unknown-unknown".into(),
                        detail: "Compiling hello-lippie-wasm -> 215.6 KiB gzip".into(),
                        status: ToolCallStatus::Running,
                    }],
                    approvals: Vec::new(),
                    checkpoint: Some(Checkpoint {
                        id: "cp-qr-1".into(),
                        turn_index: 1,
                        prompt_preview: "Serve /manifest.json and /app.wasm...".into(),
                        git_ref: Some("9f8e7d6".into()),
                        files_changed: 1,
                    }),
                    streaming: true,
                }],
            },
            AgentThread {
                id: "th-net".into(),
                workspace_id: "ws-scion".into(),
                host_id: host.id.clone(),
                title: "WebSocket Exponential Backoff".into(),
                status: ThreadStatus::Ready,
                unread_count: 1,
                active_model: models[2].clone(),
                updated_at: "14m ago".into(),
                turns: vec![Turn {
                    id: "turn-1".into(),
                    ordinal: 1,
                    user_prompt: "Add lifecycle pause/resume to ReconnectingWebSocket.".into(),
                    assistant_markdown: "Done! Backgrounding pauses retries and foregrounding resets backoff to `500ms`.".into(),
                    tool_calls: Vec::new(),
                    approvals: Vec::new(),
                    checkpoint: Some(Checkpoint {
                        id: "cp-net-1".into(),
                        turn_index: 1,
                        prompt_preview: "Add lifecycle pause/resume...".into(),
                        git_ref: Some("4c3d2e1".into()),
                        files_changed: 1,
                    }),
                    streaming: false,
                }],
            },
            AgentThread {
                id: "th-idle".into(),
                workspace_id: "ws-api".into(),
                host_id: host.id.clone(),
                title: "Verify TLS 1.3 ALPN Config".into(),
                status: ThreadStatus::Idle,
                unread_count: 0,
                active_model: models[0].clone(),
                updated_at: "2h ago".into(),
                turns: Vec::new(),
            },
        ];

        Self {
            host,
            workspaces,
            threads,
            models,
            diffs: parse_unified_diff(SAMPLE_DIFF),
            events: VecDeque::new(),
            next_turn_seq: 10,
        }
    }
}

impl AgentBackend for MockAgentBackend {
    fn protocol(&self) -> ProtocolKind {
        ProtocolKind::Mock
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
        let Some(thread) = self.threads.iter_mut().find(|t| t.id == thread_id) else {
            return Err(ProtocolError::NotFound(format!("thread '{thread_id}'")));
        };
        let turn_id = format!("turn-{}", self.next_turn_seq);
        self.next_turn_seq += 1;
        let ordinal = thread.turns.len() + 1;
        let reply = format!(
            "Acknowledged on **{}**: `{}`.\n\nAll checks remain green (~11 ms delta).",
            thread.active_model.label,
            text.trim()
        );
        let cp = Checkpoint {
            id: format!("cp-{thread_id}-{ordinal}"),
            turn_index: ordinal,
            prompt_preview: text.chars().take(60).collect(),
            git_ref: Some(format!("rev{ordinal:04x}")),
            files_changed: 1,
        };
        thread.turns.push(Turn {
            id: turn_id.clone(),
            ordinal,
            user_prompt: text.to_string(),
            assistant_markdown: reply.clone(),
            tool_calls: Vec::new(),
            approvals: Vec::new(),
            checkpoint: Some(cp.clone()),
            streaming: false,
        });
        thread.status = ThreadStatus::Ready;
        thread.unread_count = 0;
        thread.updated_at = "just now".into();

        self.events.push_back(TurnEvent::UserMessage {
            thread_id: thread_id.to_string(),
            turn_id: turn_id.clone(),
            text: text.to_string(),
        });
        self.events.push_back(TurnEvent::AssistantMessage {
            thread_id: thread_id.to_string(),
            turn_id: turn_id.clone(),
            markdown: reply,
        });
        self.events.push_back(TurnEvent::CheckpointCreated {
            thread_id: thread_id.to_string(),
            checkpoint: cp,
        });
        self.events.push_back(TurnEvent::TurnCompleted {
            thread_id: thread_id.to_string(),
            turn_id: turn_id.clone(),
        });
        Ok(turn_id)
    }

    fn decide_approval(
        &mut self,
        thread_id: &str,
        approval_id: &str,
        decision: ApprovalDecision,
    ) -> Result<(), ProtocolError> {
        let Some(thread) = self.threads.iter_mut().find(|t| t.id == thread_id) else {
            return Err(ProtocolError::NotFound(format!("thread '{thread_id}'")));
        };
        let mut found = false;
        for turn in &mut thread.turns {
            for req in &mut turn.approvals {
                if req.id == approval_id {
                    req.resolved = Some(decision);
                    found = true;
                }
            }
        }
        if !found {
            return Err(ProtocolError::NotFound(format!("approval '{approval_id}'")));
        }
        thread.status = match decision {
            ApprovalDecision::Deny => ThreadStatus::Idle,
            ApprovalDecision::ApproveOnce | ApprovalDecision::ApproveSession => ThreadStatus::Ready,
        };
        self.events.push_back(TurnEvent::ApprovalResolved {
            thread_id: thread_id.to_string(),
            approval_id: approval_id.to_string(),
            decision,
        });
        Ok(())
    }

    fn rollback_to_checkpoint(
        &mut self,
        thread_id: &str,
        checkpoint_id: &str,
    ) -> Result<String, ProtocolError> {
        let Some(thread) = self.threads.iter_mut().find(|t| t.id == thread_id) else {
            return Err(ProtocolError::NotFound(format!("thread '{thread_id}'")));
        };
        let Some(pos) = thread.turns.iter().position(|turn| {
            turn.checkpoint
                .as_ref()
                .is_some_and(|cp| cp.id == checkpoint_id)
        }) else {
            return Err(ProtocolError::NotFound(format!(
                "checkpoint '{checkpoint_id}'"
            )));
        };
        let prompt = thread.turns[pos].user_prompt.clone();
        thread.turns.truncate(pos);
        thread.status = ThreadStatus::Idle;
        Ok(prompt)
    }

    fn switch_model(&mut self, thread_id: &str, model: ModelOption) -> Result<(), ProtocolError> {
        let Some(thread) = self.threads.iter_mut().find(|t| t.id == thread_id) else {
            return Err(ProtocolError::NotFound(format!("thread '{thread_id}'")));
        };
        thread.active_model = model;
        Ok(())
    }

    fn fetch_diff(
        &mut self,
        _thread_id: &str,
        _turn_id: Option<&str>,
    ) -> Result<Vec<FileDiff>, ProtocolError> {
        Ok(self.diffs.clone())
    }

    fn run_git_action(
        &mut self,
        workspace_id: &str,
        action: GitAction,
        commit_message: Option<&str>,
    ) -> Result<GitActionResult, ProtocolError> {
        let ws = self
            .workspaces
            .iter_mut()
            .find(|w| w.id == workspace_id)
            .ok_or_else(|| ProtocolError::NotFound(format!("workspace '{workspace_id}'")))?;
        match action {
            GitAction::Commit | GitAction::CommitPush | GitAction::CommitPushPr => {
                ws.worktree.dirty_files = 0;
                ws.worktree.ahead += 1;
            }
            GitAction::Push | GitAction::CreatePr => {
                ws.worktree.ahead = 0;
            }
        }
        let msg = commit_message.unwrap_or("chore: checkpoint update");
        let pr_url = matches!(action, GitAction::CreatePr | GitAction::CommitPushPr)
            .then(|| format!("https://github.com/example/{}/pull/42", ws.name));
        Ok(GitActionResult {
            action,
            summary: format!("{} succeeded on {} ({msg})", action.wire_name(), ws.worktree.branch),
            pr_url,
        })
    }

    fn drain_events(&mut self) -> Vec<TurnEvent> {
        self.events.drain(..).collect()
    }
}
