//! Shared mobile coding-agent cockpit UI crate built in 100% Safe Scion Rust.
//!
//! Used by both `apps/scion-go` (inside its Agents tab) and `apps/scion-remote` (as a standalone
//! 100% AOT mobile app with zero `wasmi`).
//!
//! Unofficial client compatible with T3 Code and Paseo servers — original Scion branding only.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::cell::RefCell;
use std::rc::Rc;

use scion::prelude::*;
use scion_agent_protocol::{
    AgentBackend, AgentThread, ApprovalDecision, GitAction, HostConnection, MockAgentBackend,
    ThreadStatus, ToolCallStatus,
};
use scion_platform::qr::{QR_SCANNER_SLOT, drain_scanned_qr};
use scion_platform::speech;

/// Active screen within the agent cockpit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CockpitScreen {
    /// Multi-host management, QR / URL pairing, and protocol auto-detection.
    Hosts,
    /// Workspaces with git worktree badges and status-filterable parallel threads.
    #[default]
    Threads,
    /// Live thread timeline with streaming Markdown, tool calls, approvals, outline & checkpoints.
    Thread,
    /// Unified diff viewer with file jump list and 1-tap Commit / Push / PR actions.
    Diff,
}

/// Filter applied to the parallel threads list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThreadFilter {
    /// Show every thread across all statuses.
    #[default]
    All,
    /// Active running turns.
    Running,
    /// Threads paused waiting for approval.
    NeedsApproval,
    /// Completed threads with unread output.
    Ready,
    /// Idle threads.
    Idle,
}

impl ThreadFilter {
    /// All filter pills in UI order.
    pub const ALL: [Self; 5] = [
        Self::All,
        Self::Running,
        Self::NeedsApproval,
        Self::Ready,
        Self::Idle,
    ];

    /// Display label for the pill bar.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Running => "Running",
            Self::NeedsApproval => "Needs Approval",
            Self::Ready => "Ready",
            Self::Idle => "Idle",
        }
    }

    /// Returns true if `status` matches this filter.
    #[must_use]
    pub const fn matches(self, status: ThreadStatus) -> bool {
        match self {
            Self::All => true,
            Self::Running => matches!(status, ThreadStatus::Running),
            Self::NeedsApproval => matches!(status, ThreadStatus::NeedsApproval),
            Self::Ready => matches!(status, ThreadStatus::Ready),
            Self::Idle => matches!(status, ThreadStatus::Idle),
        }
    }
}

/// Interactive handles exposed by [`mount_cockpit`] for host apps and automated tests.
#[derive(Clone, Copy, Debug)]
pub struct CockpitHandles {
    /// Active cockpit sub-screen (`Hosts`, `Threads`, `Thread`, `Diff`).
    pub screen: Signal<CockpitScreen>,
    /// Active status filter on the Threads list.
    pub filter: Signal<ThreadFilter>,
    /// Currently open thread ID.
    pub active_thread_id: Signal<String>,
    /// Composer draft input.
    pub draft: Signal<String>,
    /// Active model pill index.
    pub active_model: Signal<usize>,
    /// True while voice dictation is active.
    pub voice_active: Signal<bool>,
    /// True when the Chat Outline bottom sheet is open.
    pub outline_open: Signal<bool>,
    /// Selected checkpoint ID pending "Edit from here" rollback confirmation.
    pub rollback_checkpoint: Signal<Option<String>>,
    /// True when the native QR scanner `PlatformView` is active on the Hosts screen.
    pub qr_scanner_open: Signal<bool>,
    /// Transient feedback banner text (pairing confirmation, commit result, permission notice).
    pub notice: Signal<String>,
    /// Revision counter incremented whenever backend state mutates.
    pub revision: Signal<u64>,
}

/// Shared cockpit state container holding paired hosts and the active [`AgentBackend`].
pub struct CockpitController {
    /// Paired remote hosts (persisted in OS secure storage when available).
    pub hosts: Vec<HostConnection>,
    /// Active backend powering workspaces, threads, approvals, checkpoints, and diffs.
    pub backend: Box<dyn AgentBackend>,
    /// Last selected file path in the Diff & Git Review screen.
    pub selected_diff_file: Option<String>,
}

impl CockpitController {
    /// Creates a new controller initialized with the deterministic offline [`MockAgentBackend`].
    #[must_use]
    pub fn with_mock() -> Self {
        let backend = MockAgentBackend::new();
        let hosts = vec![backend.host().clone()];
        Self {
            hosts,
            backend: Box::new(backend),
            selected_diff_file: None,
        }
    }

    /// Creates a new controller backed by any custom [`AgentBackend`].
    #[must_use]
    pub fn with_backend(backend: Box<dyn AgentBackend>) -> Self {
        let hosts = vec![backend.host().clone()];
        Self {
            hosts,
            backend,
            selected_diff_file: None,
        }
    }

    /// Parses and adds a paired host from a QR payload or pasted URL (`host:port`, `tcp://`,
    /// `http://`, `ws://`, `#offer=`, `scion://connect?...`), persisting the host list into
    /// `scion-platform` secure storage when installed.
    pub fn add_host_from_input(&mut self, input: &str) -> Result<HostConnection, String> {
        let conn = HostConnection::parse_pairing_input(input).map_err(|e| e.to_string())?;
        if let Some(existing) = self.hosts.iter_mut().find(|h| h.ws_url == conn.ws_url) {
            *existing = conn.clone();
        } else {
            self.hosts.push(conn.clone());
        }
        if let Ok(mut store) = scion_platform::secure::open()
            && let Ok(bytes) = serde_json::to_vec(&self.hosts)
        {
            let _ = store.set("scion_remote_hosts_v1", &bytes);
        }
        Ok(conn)
    }

    /// Polls any QR codes captured by the native `PlatformView` camera scanner and pairs them.
    pub fn ingest_scanned_qr(&mut self) -> Option<Result<HostConnection, String>> {
        let scanned = drain_scanned_qr();
        let last = scanned.into_iter().last()?;
        Some(self.add_host_from_input(&last.payload))
    }
}

/// The look of both apps: amber. On a light surface it is the same hue and darker, because words are written in it, also on its own soft
/// tint: the bright one is 2.15:1 on white and 1.85:1 on that tint.
#[must_use]
pub fn brand(dark_mode: bool) -> Theme {
    Preset::Shadcn.theme(dark_mode).with_accent(if dark_mode { 0xF59E_0BFF } else { 0x7F52_05FF })
}

/// Mounts the complete standalone Scion Remote cockpit screen inside `rt`.
pub fn build_cockpit_app(rt: &mut Runtime, title: &str) -> CockpitHandles {
    let controller = Rc::new(RefCell::new(CockpitController::with_mock()));
    let title_owned = title.to_string();
    let handles = create_handles(rt, &controller);
    rt.build(move |cx| {
        let theme = brand(cx.viewport().dark_mode);
        cx.screen(move |cx| {
            mount_cockpit(cx, &title_owned, Rc::clone(&controller), handles, theme);
        })
        .background(theme.surface)
        .avoid_keyboard(KeyboardBehavior::PadBottom);
    });
    handles
}

/// Allocates reactive [`CockpitHandles`] inside `rt` before calling [`mount_cockpit`].
pub fn create_handles(
    rt: &mut Runtime,
    controller: &Rc<RefCell<CockpitController>>,
) -> CockpitHandles {
    let default_thread = controller
        .borrow()
        .backend
        .threads()
        .first()
        .map_or_else(|| "th-markdown".into(), |t| t.id.clone());
    CockpitHandles {
        screen: rt.create_signal(CockpitScreen::Threads),
        filter: rt.create_signal(ThreadFilter::All),
        active_thread_id: rt.create_signal(default_thread),
        draft: rt.create_signal(String::new()),
        active_model: rt.create_signal(0usize),
        voice_active: rt.create_signal(false),
        outline_open: rt.create_signal(false),
        rollback_checkpoint: rt.create_signal(None),
        qr_scanner_open: rt.create_signal(false),
        notice: rt.create_signal(String::new()),
        revision: rt.create_signal(0u64),
    }
}

/// Mounts the complete 4-screen mobile agent cockpit inside an existing [`UiContext`].
///
/// Embedded directly inside `apps/scion-go`'s Agents tab and as the primary root of
/// `apps/scion-remote`.
pub fn mount_cockpit(
    cx: &mut UiContext<'_>,
    brand_title: &str,
    controller: Rc<RefCell<CockpitController>>,
    h: CockpitHandles,
    theme: Theme,
) {
    let pair_input = cx.use_state(String::new());
    let commit_msg = cx.use_state(String::from("feat: apply verified agent changes"));
    let active_diff_idx = cx.use_state(0usize);
    let is_streaming = cx.use_state(false);
    let brand = brand_title.to_string();

    cx.vstack(move |cx| {
        let ctrl_status = Rc::clone(&controller);
        // Top header bar + cockpit sub-navigation pills
        cx.vstack(move |cx| {
            cx.hstack(move |cx| {
                cx.vstack(move |cx| {
                    cx.text(brand)
                        .font_size(18.0)
                        .font_weight(700)
                        .text_color(theme.ink);
                    cx.text("Unofficial client compatible with T3 Code / Paseo servers")
                        .font_size(10.5)
                        .font_weight(500)
                        .text_color(theme.ink_muted);
                })
                .gap(2.0)
                .flex_grow(1.0);

                cx.reactive_text(move || {
                    let _rev = h.revision.get();
                    let status = ctrl_status.borrow().backend.host().status.short_label();
                    status.to_string()
                })
                .font_size(11.0)
                .font_weight(700)
                .text_color(theme.success)
                .background(theme.chip_bg)
                .corner_radius(999.0)
                .padding(Insets {
                    top: 4.0,
                    bottom: 4.0,
                    left: 10.0,
                    right: 10.0,
                });
            })
            .width_pct(100.0)
            .align_items(Align::Center)
            .gap(8.0);

            // Sub-screen switcher: Hosts | Threads | Live | Diff
            cx.hstack(move |cx| {
                let nav_items = [
                    (CockpitScreen::Hosts, "Hosts"),
                    (CockpitScreen::Threads, "Threads"),
                    (CockpitScreen::Thread, "Stream"),
                    (CockpitScreen::Diff, "Diff & Git"),
                ];
                for (target, label) in nav_items {
                    cx.button(label)
                        .tag(format!("cockpit_nav_{label}"))
                        .font_size(12.0)
                        .font_weight(600)
                        .corner_radius(8.0)
                        .flex_grow(1.0)
                        .min_height(34.0)
                        .reactive(move |patch| {
                            let active = h.screen.get() == target;
                            if active {
                                patch.set_background(BackgroundStyle {
                                    color_rgba: theme.accent,
                                    corner_radius: 8.0,
                                    border_width: 0.0,
                                    border_rgba: 0,
                                });
                                patch.set_text_color(theme.accent_ink);
                            } else {
                                patch.set_background(BackgroundStyle {
                                    color_rgba: theme.chip_bg,
                                    corner_radius: 8.0,
                                    border_width: 1.0,
                                    border_rgba: theme.hairline,
                                });
                                patch.set_text_color(theme.chip_ink);
                            }
                        })
                        .on_tap(move || h.screen.set(target));
                }
            })
            .width_pct(100.0)
            .gap(6.0);

            // Transient notice banner (pairing status, commit receipts, speech permission notices)
            cx.reactive_text(move || h.notice.get())
                .tag("cockpit_notice")
                .font_size(12.0)
                .font_weight(600)
                .text_color(theme.accent)
                .background(theme.accent_soft)
                .corner_radius(8.0)
                .padding(Insets::all(8.0))
                .width_pct(100.0)
                .reactive(move |patch| patch.set_hidden(h.notice.get().is_empty()));
        })
        .width_pct(100.0)
        .padding(Insets {
            top: 10.0,
            bottom: 8.0,
            left: 12.0,
            right: 12.0,
        })
        .gap(8.0)
        .background(theme.surface_elevated)
        .border(1.0, theme.hairline);

        // 1. Hosts & Pairing Screen
        let ctrl_hosts = Rc::clone(&controller);
        cx.scroll_view(ScrollAxis::Vertical, move |cx| {
            render_hosts_screen(cx, ctrl_hosts, pair_input, h, theme);
        })
        .width_pct(100.0)
        .flex_grow(1.0)
        .reactive(move |patch| patch.set_hidden(h.screen.get() != CockpitScreen::Hosts));

        // 2. Workspaces & Parallel Threads Screen
        let ctrl_threads = Rc::clone(&controller);
        cx.scroll_view(ScrollAxis::Vertical, move |cx| {
            render_threads_screen(cx, ctrl_threads, h, theme);
        })
        .width_pct(100.0)
        .flex_grow(1.0)
        .reactive(move |patch| patch.set_hidden(h.screen.get() != CockpitScreen::Threads));

        // 3. Live Thread Stream + Voice/Text Composer + Outline / Checkpoint Sheets
        let ctrl_stream = Rc::clone(&controller);
        cx.vstack(move |cx| {
            render_thread_stream_screen(cx, ctrl_stream, h, is_streaming, theme);
        })
        .width_pct(100.0)
        .flex_grow(1.0)
        .reactive(move |patch| patch.set_hidden(h.screen.get() != CockpitScreen::Thread));

        // 4. Diff & Git Review Screen
        let ctrl_diff = Rc::clone(&controller);
        cx.scroll_view(ScrollAxis::Vertical, move |cx| {
            render_diff_screen(cx, ctrl_diff, active_diff_idx, commit_msg, h, theme);
        })
        .width_pct(100.0)
        .flex_grow(1.0)
        .reactive(move |patch| patch.set_hidden(h.screen.get() != CockpitScreen::Diff));
    })
    .width_pct(100.0)
    .height_pct(100.0);
}

fn render_hosts_screen(
    cx: &mut UiContext<'_>,
    controller: Rc<RefCell<CockpitController>>,
    pair_input: Signal<String>,
    h: CockpitHandles,
    theme: Theme,
) {
    let hosts = controller.borrow().hosts.clone();
    cx.vstack(move |cx| {
        // Pairing card: paste direct host:port / Tailscale / pairing URL or scan QR
        cx.vstack(move |cx| {
            cx.text("Pair Host (LAN · Tailscale · QR)")
                .font_size(14.0)
                .font_weight(700)
                .text_color(theme.ink);
            cx.text("Auto-detects T3 Code (:3773 / ?token=) and Paseo (:6767 / tcp:// / #offer=).")
                .font_size(12.0)
                .text_color(theme.ink_muted);

            cx.text_input(pair_input)
                .tag("hosts_pair_input")
                .a11y_label("Host address or pairing URL")
                .placeholder("100.64.0.12:6767 or http://host:3773/?token=...")
                .font_size(13.0)
                .text_color(theme.ink)
                .background(theme.surface)
                .corner_radius(10.0)
                .border(1.0, theme.hairline)
                .width_pct(100.0)
                .min_height(42.0);

            let ctrl_pair = Rc::clone(&controller);
            cx.hstack(move |cx| {
                cx.button("Connect & Auto-Detect")
                    .tag("hosts_connect_btn")
                    .font_size(13.0)
                    .font_weight(700)
                    .text_color(theme.accent_ink)
                    .background(theme.accent)
                    .corner_radius(10.0)
                    .flex_grow(1.0)
                    .min_height(42.0)
                    .on_tap(move || {
                        let raw = pair_input.get();
                        match ctrl_pair.borrow_mut().add_host_from_input(&raw) {
                            Ok(conn) => {
                                pair_input.set(String::new());
                                h.notice.set(format!(
                                    "Paired {} ({})",
                                    conn.name,
                                    conn.protocol.label()
                                ));
                                h.revision.update(|r| *r += 1);
                            }
                            Err(err) => h.notice.set(format!("Pairing failed: {err}")),
                        }
                    });

                cx.button("Scan QR")
                    .tag("hosts_scan_qr_btn")
                    .font_size(13.0)
                    .font_weight(600)
                    .text_color(theme.ink)
                    .background(theme.chip_bg)
                    .corner_radius(10.0)
                    .border(1.0, theme.hairline)
                    .min_width(96.0)
                    .min_height(42.0)
                    .on_tap(move || h.qr_scanner_open.update(|v| *v = !*v));
            })
            .width_pct(100.0)
            .gap(8.0);

            // Zero-bloat native PlatformView QR scanner container
            cx.vstack(move |cx| {
                cx.text("Camera QR Scanner (AVCaptureSession / Camera2 + rqrr)")
                    .font_size(11.5)
                    .font_weight(600)
                    .text_color(theme.ink_muted);
                cx.platform_view(QR_SCANNER_SLOT)
                    .tag("hosts_qr_view")
                    .width_pct(100.0)
                    .height(Dimension::Px(180.0))
                    .corner_radius(10.0)
                    .background(0x090B_10FF);
            })
            .width_pct(100.0)
            .gap(6.0)
            .reactive(move |patch| patch.set_hidden(!h.qr_scanner_open.get()));
        })
        .width_pct(100.0)
        .padding(Insets::all(12.0))
        .gap(8.0)
        .background(theme.surface_elevated)
        .corner_radius(theme.radius_card)
        .border(1.0, theme.hairline);

        // Configured hosts list
        cx.text("Connected & Saved Machines")
            .font_size(13.0)
            .font_weight(700)
            .text_color(theme.ink_muted);

        for host in hosts {
            let tailscale_tag = if host.is_tailscale { " · Tailscale" } else { "" };
            cx.vstack(move |cx| {
                cx.hstack(move |cx| {
                    cx.text(host.name.clone())
                        .font_size(14.0)
                        .font_weight(700)
                        .text_color(theme.ink)
                        .flex_grow(1.0);
                    cx.text(host.status.short_label())
                        .font_size(11.0)
                        .font_weight(700)
                        .text_color(theme.success);
                })
                .width_pct(100.0);

                cx.text(format!("{}{tailscale_tag} · {}", host.protocol.label(), host.ws_url))
                    .font_size(11.5)
                    .font_family("monospace")
                    .text_color(theme.ink_muted);
            })
            .width_pct(100.0)
            .padding(Insets::all(12.0))
            .gap(4.0)
            .background(theme.surface_elevated)
            .corner_radius(theme.radius_card)
            .border(1.0, theme.hairline);
        }
    })
    .width_pct(100.0)
    .padding(Insets::all(12.0))
    .gap(10.0);
}

fn render_threads_screen(
    cx: &mut UiContext<'_>,
    controller: Rc<RefCell<CockpitController>>,
    h: CockpitHandles,
    theme: Theme,
) {
    let workspaces = controller.borrow().backend.workspaces();
    let threads = controller.borrow().backend.threads();

    cx.vstack(move |cx| {
        // Status filter chip rail
        cx.hstack(move |cx| {
            for filter in ThreadFilter::ALL {
                cx.button(filter.label())
                    .tag(format!("thread_filter_{}", filter.label()))
                    .font_size(11.5)
                    .font_weight(600)
                    .corner_radius(999.0)
                    .min_height(30.0)
                    .padding(Insets {
                        top: 4.0,
                        bottom: 4.0,
                        left: 10.0,
                        right: 10.0,
                    })
                    .reactive(move |patch| {
                        let on = h.filter.get() == filter;
                        if on {
                            patch.set_background(BackgroundStyle {
                                color_rgba: theme.accent,
                                corner_radius: 999.0,
                                border_width: 0.0,
                                border_rgba: 0,
                            });
                            patch.set_text_color(theme.accent_ink);
                        } else {
                            patch.set_background(BackgroundStyle {
                                color_rgba: theme.chip_bg,
                                corner_radius: 999.0,
                                border_width: 1.0,
                                border_rgba: theme.hairline,
                            });
                            patch.set_text_color(theme.chip_ink);
                        }
                    })
                    .on_tap(move || h.filter.set(filter));
            }
        })
        .width_pct(100.0)
        .gap(6.0);

        // Workspaces with git worktree badges
        for ws in &workspaces {
            let wt_badge = if ws.worktree.is_worktree {
                format!(
                    "worktree · {} · {} dirty · +{} ahead",
                    ws.worktree.branch, ws.worktree.dirty_files, ws.worktree.ahead
                )
            } else {
                format!("{} · {} dirty", ws.worktree.branch, ws.worktree.dirty_files)
            };
            let ws_name = ws.name.clone();
            let ws_path = ws.path.clone();

            cx.vstack(move |cx| {
                cx.hstack(move |cx| {
                    cx.text(ws_name)
                        .font_size(14.0)
                        .font_weight(700)
                        .text_color(theme.ink)
                        .flex_grow(1.0);
                    cx.text(wt_badge)
                        .font_size(10.5)
                        .font_weight(600)
                        .font_family("monospace")
                        .text_color(theme.accent);
                })
                .width_pct(100.0)
                .align_items(Align::Center);
                cx.text(ws_path)
                    .font_size(11.0)
                    .font_family("monospace")
                    .text_color(theme.ink_muted);
            })
            .width_pct(100.0)
            .padding(Insets::all(10.0))
            .gap(3.0)
            .background(theme.surface_elevated)
            .corner_radius(theme.radius_card)
            .border(1.0, theme.hairline);
        }

        // Parallel thread rows
        for thread in threads {
            let tid = thread.id.clone();
            let status = thread.status;
            let status_color = match status {
                ThreadStatus::NeedsApproval => theme.warning,
                ThreadStatus::Running => theme.accent,
                ThreadStatus::Ready => theme.success,
                ThreadStatus::Idle => theme.ink_muted,
            };
            let unread_text = if thread.unread_count > 0 {
                format!("{} new", thread.unread_count)
            } else {
                thread.updated_at.clone()
            };

            cx.vstack(move |cx| {
                cx.hstack(move |cx| {
                    cx.text(thread.title.clone())
                        .font_size(14.0)
                        .font_weight(700)
                        .text_color(theme.ink)
                        .flex_grow(1.0);
                    cx.text(status.label())
                        .font_size(11.0)
                        .font_weight(700)
                        .text_color(status_color);
                })
                .width_pct(100.0)
                .align_items(Align::Center);

                cx.hstack(move |cx| {
                    cx.text(format!(
                        "{} · {} turns",
                        thread.active_model.label,
                        thread.turns.len()
                    ))
                    .font_size(11.5)
                    .text_color(theme.ink_muted)
                    .flex_grow(1.0);
                    cx.text(unread_text)
                        .font_size(11.0)
                        .font_weight(600)
                        .text_color(theme.accent);
                })
                .width_pct(100.0);

                let tid_open = tid.clone();
                cx.button("Open Thread →")
                    .tag(format!("open_thread_{tid}"))
                    .font_size(12.0)
                    .font_weight(600)
                    .text_color(theme.accent)
                    .background(theme.accent_soft)
                    .corner_radius(8.0)
                    .min_height(34.0)
                    .padding(Insets {
                        top: 5.0,
                        bottom: 5.0,
                        left: 10.0,
                        right: 10.0,
                    })
                    .on_tap(move || {
                        h.active_thread_id.set(tid_open.clone());
                        h.screen.set(CockpitScreen::Thread);
                    });
            })
            .tag(format!("thread_card_{}", thread.id))
            .width_pct(100.0)
            .padding(Insets::all(12.0))
            .gap(6.0)
            .background(theme.surface_elevated)
            .corner_radius(theme.radius_card)
            .border(1.0, theme.hairline)
            .reactive(move |patch| patch.set_hidden(!h.filter.get().matches(status)));
        }
    })
    .width_pct(100.0)
    .padding(Insets::all(12.0))
    .gap(10.0);
}

fn render_thread_stream_screen(
    cx: &mut UiContext<'_>,
    controller: Rc<RefCell<CockpitController>>,
    h: CockpitHandles,
    is_streaming: Signal<bool>,
    theme: Theme,
) {
    let active_id = h.active_thread_id.get();
    let thread: Option<AgentThread> = controller
        .borrow()
        .backend
        .threads()
        .into_iter()
        .find(|t| t.id == active_id)
        .or_else(|| controller.borrow().backend.threads().into_iter().next());
    let models = controller.borrow().backend.models();
    let model_labels: Vec<String> = models.iter().map(|m| m.label.clone()).collect();

    // Thread toolbar: Chat Outline + Diff shortcut
    let thread_title = thread
        .as_ref()
        .map_or_else(|| "Live Thread".into(), |t| t.title.clone());
    cx.hstack(move |cx| {
        cx.text(thread_title)
        .font_size(14.0)
        .font_weight(700)
        .text_color(theme.ink)
        .flex_grow(1.0);

        cx.button("Outline")
            .tag("thread_outline_btn")
            .font_size(11.5)
            .font_weight(600)
            .text_color(theme.ink)
            .background(theme.chip_bg)
            .corner_radius(8.0)
            .padding(Insets {
                top: 5.0,
                bottom: 5.0,
                left: 10.0,
                right: 10.0,
            })
            .on_tap(move || h.outline_open.update(|v| *v = !*v));

        cx.button("Diff")
            .tag("thread_diff_btn")
            .font_size(11.5)
            .font_weight(600)
            .text_color(theme.accent)
            .background(theme.accent_soft)
            .corner_radius(8.0)
            .padding(Insets {
                top: 5.0,
                bottom: 5.0,
                left: 10.0,
                right: 10.0,
            })
            .on_tap(move || h.screen.set(CockpitScreen::Diff));
    })
    .width_pct(100.0)
    .padding(Insets {
        top: 8.0,
        bottom: 8.0,
        left: 12.0,
        right: 12.0,
    })
    .align_items(Align::Center)
    .gap(6.0);

    // Chat Outline jump-to-turn bottom sheet card (when toggled)
    let outline_turns = thread
        .as_ref()
        .map(|t| t.turns.clone())
        .unwrap_or_default();
    cx.vstack(move |cx| {
        cx.hstack(move |cx| {
            cx.text("Chat Outline · Jump to Turn")
                .font_size(13.0)
                .font_weight(700)
                .text_color(theme.ink)
                .flex_grow(1.0);
            cx.button("Close")
                .font_size(11.5)
                .text_color(theme.ink_muted)
                .background(theme.chip_bg)
                .corner_radius(6.0)
                .padding(Insets::all(5.0))
                .on_tap(move || h.outline_open.set(false));
        })
        .width_pct(100.0);

        for turn in &outline_turns {
            let ord = turn.ordinal;
            let preview: String = turn.user_prompt.chars().take(54).collect();
            cx.button(format!("#{ord} · {preview}"))
                .font_size(12.0)
                .text_color(theme.ink)
                .background(theme.surface)
                .corner_radius(8.0)
                .width_pct(100.0)
                .padding(Insets::all(8.0))
                .on_tap(move || {
                    h.notice.set(format!("Jumped to turn #{ord}"));
                    h.outline_open.set(false);
                });
        }
    })
    .tag("chat_outline_sheet")
    .width_pct(100.0)
    .padding(Insets::all(12.0))
    .gap(6.0)
    .background(theme.surface_elevated)
    .border(1.0, theme.accent)
    .reactive(move |patch| patch.set_hidden(!h.outline_open.get()));

    // "Edit from here" Checkpoint Rollback Confirmation Sheet
    let ctrl_rb = Rc::clone(&controller);
    cx.vstack(move |cx| {
        cx.reactive_text(move || {
            let cp = h.rollback_checkpoint.get().unwrap_or_default();
            format!("Edit from here? Roll back workspace & thread to checkpoint {cp}.")
        })
        .font_size(13.0)
        .font_weight(600)
        .text_color(theme.ink);

        cx.hstack(move |cx| {
            cx.button("Cancel")
                .font_size(12.0)
                .text_color(theme.ink)
                .background(theme.chip_bg)
                .corner_radius(8.0)
                .min_height(36.0)
                .flex_grow(1.0)
                .on_tap(move || h.rollback_checkpoint.set(None));

            cx.button("Rollback & Edit")
                .tag("confirm_rollback_btn")
                .font_size(12.0)
                .font_weight(700)
                .text_color(0xFFFF_FFFF)
                .background(theme.danger)
                .corner_radius(8.0)
                .min_height(36.0)
                .flex_grow(1.0)
                .on_tap(move || {
                    if let Some(cp_id) = h.rollback_checkpoint.get() {
                        let tid = h.active_thread_id.get();
                        match ctrl_rb.borrow_mut().backend.rollback_to_checkpoint(&tid, &cp_id) {
                            Ok(prompt) => {
                                h.draft.set(prompt);
                                h.notice.set(format!("Rolled back to checkpoint {cp_id}"));
                                h.revision.update(|r| *r += 1);
                            }
                            Err(err) => h.notice.set(format!("Rollback failed: {err}")),
                        }
                        h.rollback_checkpoint.set(None);
                    }
                });
        })
        .width_pct(100.0)
        .gap(8.0);
    })
    .tag("checkpoint_rollback_sheet")
    .width_pct(100.0)
    .padding(Insets::all(12.0))
    .gap(8.0)
    .background(theme.surface_elevated)
    .border(1.0, theme.danger)
    .reactive(move |patch| patch.set_hidden(h.rollback_checkpoint.get().is_none()));

    // Scrollable Turn Timeline
    let ctrl_turns = Rc::clone(&controller);
    cx.scroll_view(ScrollAxis::Vertical, move |cx| {
        cx.vstack(move |cx| {
            if let Some(th) = thread {
                for turn in th.turns {
                    // User prompt bubble + "Edit from here" checkpoint action
                    cx.vstack(move |cx| {
                        cx.hstack(move |cx| {
                            cx.text(format!("You · Turn #{}", turn.ordinal))
                                .font_size(11.0)
                                .font_weight(700)
                                .text_color(theme.accent)
                                .flex_grow(1.0);
                            if let Some(cp) = turn.checkpoint {
                                let cp_id = cp.id;
                                cx.button("Edit from here")
                                    .tag(format!("rollback_cp_{cp_id}"))
                                    .font_size(10.5)
                                    .font_weight(600)
                                    .text_color(theme.ink_muted)
                                    .background(theme.chip_bg)
                                    .corner_radius(6.0)
                                    .padding(Insets {
                                        top: 3.0,
                                        bottom: 3.0,
                                        left: 8.0,
                                        right: 8.0,
                                    })
                                    .on_tap(move || h.rollback_checkpoint.set(Some(cp_id.clone())));
                            }
                        })
                        .width_pct(100.0)
                        .align_items(Align::Center);

                        cx.text(turn.user_prompt)
                            .font_size(14.0)
                            .font_weight(500)
                            .text_color(theme.ink);
                    })
                    .width_pct(100.0)
                    .padding(Insets::all(10.0))
                    .gap(4.0)
                    .background(theme.surface_elevated)
                    .corner_radius(10.0)
                    .border(1.0, theme.hairline);

                    // Collapsible tool-call cards
                    for tool in turn.tool_calls {
                        let expanded = cx.use_state(false);
                        let badge = match tool.status {
                            ToolCallStatus::Running => "running",
                            ToolCallStatus::Succeeded => "ok",
                            ToolCallStatus::Failed => "failed",
                        };
                        let title = format!("[{}] {}: {}", badge, tool.name, tool.summary);
                        let detail = tool.detail;

                        cx.vstack(move |cx| {
                            cx.button(title)
                                .font_size(11.5)
                                .font_weight(600)
                                .font_family("monospace")
                                .text_color(theme.ink_muted)
                                .background(theme.chip_bg)
                                .corner_radius(8.0)
                                .width_pct(100.0)
                                .padding(Insets::all(8.0))
                                .on_tap(move || expanded.update(|v| *v = !*v));

                            cx.text(detail)
                                .font_size(11.0)
                                .font_family("monospace")
                                .text_color(theme.ink_muted)
                                .padding(Insets::all(8.0))
                                .reactive(move |patch| patch.set_hidden(!expanded.get()));
                        })
                        .width_pct(100.0)
                        .background(theme.surface)
                        .corner_radius(8.0)
                        .border(1.0, theme.hairline);
                    }

                    // Assistant streaming Markdown
                    if !turn.assistant_markdown.is_empty() {
                        cx.vstack(|cx| {
                            markdown_view(cx, &turn.assistant_markdown, theme, move |_| {
                                h.notice.set("Copied code block".into());
                            });
                        })
                        .width_pct(100.0)
                        .padding(Insets::all(10.0))
                        .background(theme.surface_elevated)
                        .corner_radius(10.0)
                        .border(1.0, theme.hairline);
                    }

                    // Inline Approve / Deny Permission Cards
                    for req in turn.approvals {
                        let resolved_sig = cx.use_state(req.resolved);
                        let ctrl_ap = Rc::clone(&ctrl_turns);
                        let req_id = req.id.clone();
                        let req_tid = req.thread_id.clone();

                        cx.vstack(move |cx| {
                            cx.text(format!("Approval Required · {}", req.tool_name))
                                .font_size(12.0)
                                .font_weight(700)
                                .text_color(theme.warning);
                            cx.text(req.description)
                                .font_size(13.0)
                                .font_weight(600)
                                .text_color(theme.ink);
                            cx.text(req.command_preview)
                                .font_size(11.5)
                                .font_family("monospace")
                                .text_color(theme.ink_muted)
                                .background(theme.surface)
                                .corner_radius(6.0)
                                .padding(Insets::all(8.0))
                                .width_pct(100.0);

                            cx.reactive_text(move || {
                                resolved_sig
                                    .get()
                                    .map_or_else(String::new, |d| format!("Decision: {}", d.label()))
                            })
                            .font_size(12.0)
                            .font_weight(700)
                            .text_color(theme.success)
                            .reactive(move |patch| patch.set_hidden(resolved_sig.get().is_none()));

                            let ctrl_once = Rc::clone(&ctrl_ap);
                            let id_once = req_id.clone();
                            let tid_once = req_tid.clone();
                            let ctrl_deny = Rc::clone(&ctrl_ap);
                            let id_deny = req_id.clone();
                            let tid_deny = req_tid.clone();

                            cx.hstack(move |cx| {
                                cx.button("Approve")
                                    .tag(format!("approve_{id_once}"))
                                    .font_size(12.5)
                                    .font_weight(700)
                                    .text_color(0xFFFF_FFFF)
                                    .background(theme.success)
                                    .corner_radius(8.0)
                                    .flex_grow(1.0)
                                    .min_height(38.0)
                                    .on_tap(move || {
                                        let _ = ctrl_once.borrow_mut().backend.decide_approval(
                                            &tid_once,
                                            &id_once,
                                            ApprovalDecision::ApproveOnce,
                                        );
                                        resolved_sig.set(Some(ApprovalDecision::ApproveOnce));
                                        h.notice.set("Approved tool execution".into());
                                        h.revision.update(|r| *r += 1);
                                    });

                                cx.button("Deny")
                                    .tag(format!("deny_{id_deny}"))
                                    .font_size(12.5)
                                    .font_weight(700)
                                    .text_color(0xFFFF_FFFF)
                                    .background(theme.danger)
                                    .corner_radius(8.0)
                                    .flex_grow(1.0)
                                    .min_height(38.0)
                                    .on_tap(move || {
                                        let _ = ctrl_deny.borrow_mut().backend.decide_approval(
                                            &tid_deny,
                                            &id_deny,
                                            ApprovalDecision::Deny,
                                        );
                                        resolved_sig.set(Some(ApprovalDecision::Deny));
                                        h.notice.set("Denied tool execution".into());
                                        h.revision.update(|r| *r += 1);
                                    });
                            })
                            .width_pct(100.0)
                            .gap(8.0)
                            .reactive(move |patch| patch.set_hidden(resolved_sig.get().is_some()));
                        })
                        .tag(format!("approval_card_{}", req.id))
                        .width_pct(100.0)
                        .padding(Insets::all(12.0))
                        .gap(6.0)
                        .background(theme.surface_elevated)
                        .corner_radius(10.0)
                        .border(1.0, theme.warning);
                    }
                }
            }
        })
        .width_pct(100.0)
        .padding(Insets::all(12.0))
        .gap(10.0);
    })
    .width_pct(100.0)
    .flex_grow(1.0);

    // Keyboard-aware Voice + Text Composer Dock
    let ctrl_send = Rc::clone(&controller);
    let models_send = models.clone();
    composer_dock(
        cx,
        ComposerConfig {
            draft: h.draft,
            models: model_labels,
            active_model: h.active_model,
            voice_active: h.voice_active,
            is_streaming,
            placeholder: "Steer agent or dictate a follow-up...".into(),
            on_send: Box::new(move |text| {
                let tid = h.active_thread_id.get();
                let mut ctrl = ctrl_send.borrow_mut();
                if let Some(model) = models_send.get(h.active_model.get()).cloned() {
                    let _ = ctrl.backend.switch_model(&tid, model);
                }
                match ctrl.backend.send_message(&tid, &text) {
                    Ok(turn_id) => {
                        h.notice.set(format!("Sent turn {turn_id}"));
                        h.revision.update(|r| *r += 1);
                    }
                    Err(err) => h.notice.set(format!("Send failed: {err}")),
                }
            }),
            on_stop: Box::new(move || {
                is_streaming.set(false);
                h.notice.set("Turn interrupted".into());
            }),
            on_voice_toggle: Box::new(move || {
                if h.voice_active.get() {
                    h.voice_active.set(false);
                    h.notice.set("Dictation stopped".into());
                } else {
                    let mut recognizer = speech::open();
                    match recognizer.start("en-US") {
                        Ok(()) => {
                            h.voice_active.set(true);
                            h.notice.set("Listening for voice dictation...".into());
                        }
                        Err(err) => {
                            h.voice_active.set(false);
                            h.notice.set(format!("Voice fallback: {err}"));
                        }
                    }
                }
            }),
        },
        theme,
    );
}

fn render_diff_screen(
    cx: &mut UiContext<'_>,
    controller: Rc<RefCell<CockpitController>>,
    active_diff_idx: Signal<usize>,
    commit_msg: Signal<String>,
    h: CockpitHandles,
    theme: Theme,
) {
    let tid = h.active_thread_id.get();
    let diffs = controller
        .borrow_mut()
        .backend
        .fetch_diff(&tid, None)
        .unwrap_or_default();
    let workspace_id = controller
        .borrow()
        .backend
        .workspaces()
        .first()
        .map_or_else(|| "ws-scion".into(), |w| w.id.clone());

    cx.vstack(move |cx| {
        // Git 1-tap Commit / Push / PR bar
        cx.vstack(move |cx| {
            cx.text("Working Tree & Turn Diff")
                .font_size(14.0)
                .font_weight(700)
                .text_color(theme.ink);
            cx.text_input(commit_msg)
                .tag("diff_commit_msg")
                .a11y_label("Commit message")
                .placeholder("Commit message...")
                .font_size(12.5)
                .text_color(theme.ink)
                .background(theme.surface)
                .corner_radius(8.0)
                .border(1.0, theme.hairline)
                .width_pct(100.0)
                .min_height(38.0);

            let actions = [
                (GitAction::Commit, "Commit"),
                (GitAction::Push, "Push"),
                (GitAction::CommitPushPr, "Commit + Push + PR"),
            ];
            cx.hstack(move |cx| {
                for (action, label) in actions {
                    let ctrl_git = Rc::clone(&controller);
                    let ws_id = workspace_id.clone();
                    cx.button(label)
                        .tag(format!("git_action_{}", action.wire_name()))
                        .font_size(11.5)
                        .font_weight(700)
                        .text_color(if action == GitAction::CommitPushPr {
                            theme.accent_ink
                        } else {
                            theme.ink
                        })
                        .background(if action == GitAction::CommitPushPr {
                            theme.accent
                        } else {
                            theme.chip_bg
                        })
                        .corner_radius(8.0)
                        .min_height(36.0)
                        .padding(Insets {
                            top: 6.0,
                            bottom: 6.0,
                            left: 10.0,
                            right: 10.0,
                        })
                        .on_tap(move || {
                            let msg = commit_msg.get();
                            match ctrl_git.borrow_mut().backend.run_git_action(
                                &ws_id,
                                action,
                                Some(msg.as_str()),
                            ) {
                                Ok(res) => {
                                    h.notice.set(res.summary);
                                    h.revision.update(|r| *r += 1);
                                }
                                Err(err) => h.notice.set(format!("Git action failed: {err}")),
                            }
                        });
                }
            })
            .width_pct(100.0)
            .gap(6.0);
        })
        .width_pct(100.0)
        .padding(Insets::all(12.0))
        .gap(8.0)
        .background(theme.surface_elevated)
        .corner_radius(theme.radius_card)
        .border(1.0, theme.hairline);

        // File jump list
        let file_pills: Vec<String> = diffs
            .iter()
            .map(|file| {
                let short_name = file.path.rsplit('/').next().unwrap_or(&file.path);
                format!("{short_name} (+{} -{})", file.additions, file.deletions)
            })
            .collect();
        cx.hstack(move |cx| {
            for (idx, label) in file_pills.into_iter().enumerate() {
                cx.button(label)
                    .tag(format!("diff_file_pill_{idx}"))
                    .font_size(11.0)
                    .font_weight(600)
                    .font_family("monospace")
                    .corner_radius(999.0)
                    .padding(Insets {
                        top: 5.0,
                        bottom: 5.0,
                        left: 10.0,
                        right: 10.0,
                    })
                    .reactive(move |patch| {
                        let on = active_diff_idx.get() == idx;
                        patch.set_background(BackgroundStyle {
                            color_rgba: if on { theme.accent } else { theme.chip_bg },
                            corner_radius: 999.0,
                            border_width: 1.0,
                            border_rgba: theme.hairline,
                        });
                        patch.set_text_color(if on { theme.accent_ink } else { theme.ink });
                    })
                    .on_tap(move || active_diff_idx.set(idx));
            }
        })
        .width_pct(100.0)
        .gap(6.0);

        // Collapsible unified diff cards
        for (idx, file) in diffs.into_iter().enumerate() {
            let ui_hunks: Vec<UnifiedDiffHunk> = file
                .hunks
                .into_iter()
                .map(|hunk| UnifiedDiffHunk {
                    header: hunk.header,
                    lines: hunk
                        .lines
                        .into_iter()
                        .map(|line| UnifiedDiffLine {
                            kind: match line.kind {
                                scion_agent_protocol::DiffLineKind::Context => {
                                    UnifiedDiffLineKind::Context
                                }
                                scion_agent_protocol::DiffLineKind::Added => {
                                    UnifiedDiffLineKind::Added
                                }
                                scion_agent_protocol::DiffLineKind::Removed => {
                                    UnifiedDiffLineKind::Removed
                                }
                            },
                            text: line.text,
                        })
                        .collect(),
                })
                .collect();

            cx.vstack(|cx| {
                diff_view(cx, &file.path, &ui_hunks, theme);
            })
            .width_pct(100.0)
            .reactive(move |patch| patch.set_hidden(active_diff_idx.get() != idx));
        }
    })
    .width_pct(100.0)
    .padding(Insets::all(12.0))
    .gap(10.0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use scion_layout::{LayoutEngine, MockTextMeasurer};

    /// `scion verify` does not count a half-transparent tint, and most of these words stand on one. So it is counted here.
    #[test]
    fn what_is_written_in_the_accent_or_on_it_can_be_read() {
        for dark_mode in [false, true] {
            let theme = brand(dark_mode);
            let chip = Theme::blend_over(theme.chip_bg, theme.surface);
            for under in [theme.surface, theme.surface_elevated, chip] {
                for behind in [under, Theme::blend_over(theme.accent_soft, under)] {
                    let ratio = contrast_ratio(theme.accent, behind);
                    assert!(ratio >= 4.5, "dark {dark_mode}: {ratio:.2} on #{behind:08X}");
                }
            }
            let on_it = contrast_ratio(theme.accent_ink, theme.accent);
            assert!(on_it >= 4.5, "dark {dark_mode}: {on_it:.2} on the accent");
        }
    }

    #[test]
    fn cockpit_mounts_across_phone_and_tablet_and_drives_core_flows() {
        for (w, h) in [(375.0, 812.0), (834.0, 1194.0)] {
            let mut rt = Runtime::with_viewport(Viewport {
                width: w,
                height: h,
                scale_factor: 3.0,
                font_scale: 1.0,
                dark_mode: true,
                safe_insets: Insets { top: 47.0, bottom: 34.0, left: 0.0, right: 0.0 },
                keyboard_height: 0.0,
                ..Viewport::default()
            });
            let handles = build_cockpit_app(&mut rt, "Scion Remote");
            let ops = rt.flush_mutations();
            let mut layout = LayoutEngine::new();
            let mut measurer = MockTextMeasurer::new();
            let frames = layout.compute(&mut rt, &mut measurer);
            assert!(!ops.is_empty());
            assert!(!frames.is_empty());

            // Switch through all 4 screens + outline + rollback sheets cleanly
            handles.screen.set(CockpitScreen::Hosts);
            handles.qr_scanner_open.set(true);
            handles.screen.set(CockpitScreen::Thread);
            handles.outline_open.set(true);
            handles.rollback_checkpoint.set(Some("cp-1".into()));
            handles.screen.set(CockpitScreen::Diff);
            let diff_ops = rt.flush_mutations();
            assert!(!diff_ops.is_empty());
        }
    }
}
