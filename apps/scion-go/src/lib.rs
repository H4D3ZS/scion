//! Scion Go — live `.wasm` QR preview client + embedded Agent Cockpit.
//!
//! Unites two bottom-navigation destinations:
//! - **Preview:** Camera QR scanner (`scion.qr_scanner`), direct URL bar (`scion://preview?url=...`),
//!   recent LAN sessions, built-in AOT showcase cards, hardened `wasmi` RedBox trap overlay, and
//!   a host-owned floating Dev Pill.
//! - **Agents:** Full [`scion_agent_cockpit`] so developers can steer coding agents and jump
//!   straight back into live `.wasm` previews.

#![deny(unsafe_code)]
#![warn(missing_docs)]

pub mod motion_lab;
pub mod preview_host;
pub mod sdk_lab;

use std::cell::RefCell;
use std::rc::Rc;

use scion::prelude::*;
use scion_agent_cockpit::{CockpitController, create_handles, mount_cockpit};
use scion_platform::qr::QR_SCANNER_SLOT;

use crate::motion_lab::{MotionLabHandles, build_motion_lab};
use crate::preview_host::{RedBoxTrap, parse_preview_link};
use crate::sdk_lab::{LabHandles, build_sdk_lab, new_bus};

/// Top-level bottom navigation tab inside Scion Go.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScionGoTab {
    /// QR scanner, URL bar, recents, built-in AOT showcase, and hardened Wasm preview host.
    #[default]
    Preview,
    /// Embedded coding-agent cockpit (`scion-agent-cockpit`).
    Agents,
    /// Interactive SDK & Hardware Lab exercising every Wave 1 `scion::sdk::*` capability.
    SdkLab,
    /// Interactive Motion & Responsive Lab (`scion::responsive` + `scion::motion`).
    MotionLab,
}

/// Interactive handles exposed by [`build_scion_go`] for tests and automation.
#[derive(Clone, Copy, Debug)]
pub struct ScionGoHandles {
    /// Active bottom navigation tab.
    pub tab: Signal<ScionGoTab>,
    /// URL bar input (`scion://preview?url=...` or `http://<lan>:8787/manifest.json`).
    pub preview_url: Signal<String>,
    /// True while the camera QR scanner `PlatformView` is expanded.
    pub scanner_open: Signal<bool>,
    /// Active RedBox trap overlay (shown if a guest `.wasm` exhausts fuel or fails SHA-256).
    pub redbox: Signal<Option<RedBoxTrap>>,
    /// Status banner message for the host-owned Dev Pill.
    pub dev_pill_status: Signal<String>,
}

/// Constructs the Scion Go UI tree inside `rt`.
pub fn build_scion_go(rt: &mut Runtime) -> ScionGoHandles {
    let controller = Rc::new(RefCell::new(CockpitController::with_mock()));
    let cockpit_handles = create_handles(rt, &controller);
    let lab = LabHandles::new(rt);
    let lab_bus = new_bus();
    let motion_lab = MotionLabHandles::new(rt);
    let handles = ScionGoHandles {
        tab: rt.create_signal(ScionGoTab::Preview),
        preview_url: rt.create_signal(String::new()),
        scanner_open: rt.create_signal(false),
        redbox: rt.create_signal(None),
        dev_pill_status: rt.create_signal(String::from("Scion Go · Sandbox Ready (64 MB / Fuel)")),
    };

    rt.build(move |cx| {
        let theme = Preset::Shadcn.resolve(cx).with_accent(0xF59E_0BFF);
        let recents = vec![
            ("hello-lippie-wasm", "http://192.168.1.24:8787/manifest.json"),
            ("scion-commerce-wasm", "http://100.64.0.12:8787/manifest.json"),
        ];

        cx.zstack(move |cx| {
            cx.screen(move |cx| {
                // Main content area (Preview tab or Agents tab)
                cx.scroll_view(ScrollAxis::Vertical, move |cx| {
                    cx.vstack(move |cx| {
                        // Brand header
                        cx.vstack(move |cx| {
                            cx.text("SCION GO · LIVE PREVIEW")
                                .font_size(11.0)
                                .font_weight(700)
                                .text_color(theme.accent);
                            cx.text("Scan QR or Open LAN Preview")
                                .font_size(20.0)
                                .font_weight(700)
                                .text_color(theme.ink);
                            cx.text("Hardened wasmi sandbox: 64 MB RAM cap · 16 MB .wasm limit · SHA-256 verified · per-frame fuel.")
                                .font_size(12.0)
                                .text_color(theme.ink_muted);
                        })
                        .gap(4.0)
                        .width_pct(100.0);

                        // URL bar + Launch + QR Scanner toggle
                        cx.vstack(move |cx| {
                            cx.text_input(handles.preview_url)
                                .tag("scion_go_url_input")
                                .a11y_label("Preview manifest URL")
                                .placeholder("scion://preview?url=http://192.168.1.x:8787/manifest.json")
                                .font_size(13.0)
                                .text_color(theme.ink)
                                .background(theme.surface)
                                .corner_radius(10.0)
                                .border(1.0, theme.hairline)
                                .width_pct(100.0)
                                .min_height(42.0);

                            cx.hstack(move |cx| {
                                cx.button("Open Preview")
                                    .tag("scion_go_open_btn")
                                    .font_size(13.0)
                                    .font_weight(700)
                                    .text_color(theme.accent_ink)
                                    .background(theme.accent)
                                    .corner_radius(10.0)
                                    .flex_grow(1.0)
                                    .min_height(42.0)
                                    .on_tap(move || {
                                        let raw = handles.preview_url.get();
                                        match parse_preview_link(&raw) {
                                            Some(url) => {
                                                handles.redbox.set(None);
                                                handles.dev_pill_status.set(format!("Previewing {url}"));
                                            }
                                            None => {
                                                handles.redbox.set(Some(RedBoxTrap {
                                                    title: "Invalid Preview URL".into(),
                                                    message: "Enter scion://preview?url=http://<lan>:8787/manifest.json or scan a `scion dev --qr` code.".into(),
                                                    sha256_prefix: "none".into(),
                                                    fuel_exhausted: false,
                                                }));
                                            }
                                        }
                                    });

                                cx.button("Scan QR")
                                    .tag("scion_go_qr_btn")
                                    .font_size(13.0)
                                    .font_weight(600)
                                    .text_color(theme.ink)
                                    .background(theme.chip_bg)
                                    .corner_radius(10.0)
                                    .border(1.0, theme.hairline)
                                    .min_width(96.0)
                                    .min_height(42.0)
                                    .on_tap(move || handles.scanner_open.update(|v| *v = !*v));
                            })
                            .width_pct(100.0)
                            .gap(8.0);

                            cx.vstack(move |cx| {
                                cx.text("Camera QR Scanner (scion dev --qr)")
                                    .font_size(11.5)
                                    .font_weight(600)
                                    .text_color(theme.ink_muted);
                                cx.platform_view(QR_SCANNER_SLOT)
                                    .tag("scion_go_qr_view")
                                    .width_pct(100.0)
                                    .height(Dimension::Px(190.0))
                                    .corner_radius(10.0)
                                    .background(0x090B_10FF);
                            })
                            .width_pct(100.0)
                            .gap(6.0)
                            .reactive(move |patch| patch.set_hidden(!handles.scanner_open.get()));
                        })
                        .width_pct(100.0)
                        .padding(Insets::all(12.0))
                        .gap(8.0)
                        .background(theme.surface_elevated)
                        .corner_radius(theme.radius_card)
                        .border(1.0, theme.hairline);

                        // Recent LAN sessions
                        cx.text("Recent Dev Sessions")
                            .font_size(13.0)
                            .font_weight(700)
                            .text_color(theme.ink_muted);

                        for (name, url) in recents {
                            let url_str = url.to_string();
                            cx.hstack(move |cx| {
                                cx.vstack(move |cx| {
                                    cx.text(name)
                                        .font_size(14.0)
                                        .font_weight(700)
                                        .text_color(theme.ink);
                                    cx.text(url)
                                        .font_size(11.0)
                                        .font_family("monospace")
                                        .text_color(theme.ink_muted);
                                })
                                .gap(2.0)
                                .flex_grow(1.0);

                                cx.button("Load")
                                    .font_size(12.0)
                                    .font_weight(600)
                                    .text_color(theme.accent)
                                    .background(theme.accent_soft)
                                    .corner_radius(8.0)
                                    .padding(Insets {
                                        top: 6.0,
                                        bottom: 6.0,
                                        left: 12.0,
                                        right: 12.0,
                                    })
                                    .on_tap(move || {
                                        handles.preview_url.set(url_str.clone());
                                        handles
                                            .dev_pill_status
                                            .set(format!("Loaded {name} ({url_str})"));
                                    });
                            })
                            .width_pct(100.0)
                            .padding(Insets::all(12.0))
                            .align_items(Align::Center)
                            .background(theme.surface_elevated)
                            .corner_radius(theme.radius_card)
                            .border(1.0, theme.hairline);
                        }

                        // Built-in AOT Showcase cards
                        cx.text("Built-In AOT Showcase")
                            .font_size(13.0)
                            .font_weight(700)
                            .text_color(theme.ink_muted);

                        cx.hstack(move |cx| {
                            cx.button("Open Agent Cockpit →")
                                .tag("scion_go_jump_agents")
                                .font_size(12.5)
                                .font_weight(700)
                                .text_color(theme.accent_ink)
                                .background(theme.accent)
                                .corner_radius(10.0)
                                .flex_grow(1.0)
                                .min_height(42.0)
                                .on_tap(move || handles.tab.set(ScionGoTab::Agents));
                        })
                        .width_pct(100.0);

                        // Host-owned Floating Dev Pill
                        cx.hstack(move |cx| {
                            cx.reactive_text(move || handles.dev_pill_status.get())
                                .tag("scion_go_dev_pill")
                                .font_size(11.5)
                                .font_weight(600)
                                .font_family("monospace")
                                .text_color(theme.ink)
                                .flex_grow(1.0);
                            cx.button("Reload")
                                .font_size(11.0)
                                .font_weight(700)
                                .text_color(theme.accent)
                                .background(theme.accent_soft)
                                .corner_radius(999.0)
                                .padding(Insets {
                                    top: 4.0,
                                    bottom: 4.0,
                                    left: 10.0,
                                    right: 10.0,
                                })
                                .on_tap(move || {
                                    handles.redbox.set(None);
                                    handles.dev_pill_status.set("Reloaded preview sandbox".into());
                                });
                        })
                        .width_pct(100.0)
                        .padding(Insets {
                            top: 8.0,
                            bottom: 8.0,
                            left: 12.0,
                            right: 12.0,
                        })
                        .align_items(Align::Center)
                        .gap(8.0)
                        .background(theme.surface_elevated)
                        .corner_radius(999.0)
                        .border(1.0, theme.accent);
                    })
                    .width_pct(100.0)
                    .padding(Insets::all(14.0))
                    .gap(12.0);
                })
                .width_pct(100.0)
                .flex_grow(1.0)
                .reactive(move |patch| patch.set_hidden(handles.tab.get() != ScionGoTab::Preview));

                // Agents Tab (embeds shared scion-agent-cockpit)
                cx.vstack(move |cx| {
                    mount_cockpit(cx, "Scion Go · Agents", Rc::clone(&controller), cockpit_handles, theme);
                })
                .width_pct(100.0)
                .flex_grow(1.0)
                .reactive(move |patch| patch.set_hidden(handles.tab.get() != ScionGoTab::Agents));

                // SDK & Hardware Lab tab
                cx.vstack(move |cx| {
                    build_sdk_lab(cx, theme, lab, &lab_bus);
                })
                .width_pct(100.0)
                .flex_grow(1.0)
                .reactive(move |patch| patch.set_hidden(handles.tab.get() != ScionGoTab::SdkLab));

                // Motion & Responsive Lab tab
                cx.vstack(move |cx| {
                    build_motion_lab(cx, theme, motion_lab);
                })
                .width_pct(100.0)
                .flex_grow(1.0)
                .reactive(move |patch| patch.set_hidden(handles.tab.get() != ScionGoTab::MotionLab));

                // Bottom Navigation Dock (Preview | Agents | SDK Lab | Motion)
                cx.hstack(move |cx| {
                    for (tab_target, label) in [
                        (ScionGoTab::Preview, "Preview"),
                        (ScionGoTab::Agents, "Agents"),
                        (ScionGoTab::SdkLab, "SDK Lab"),
                        (ScionGoTab::MotionLab, "Motion"),
                    ] {
                        cx.button(label)
                            .tag(format!("scion_go_tab_{label}"))
                            .font_size(13.0)
                            .font_weight(700)
                            .corner_radius(10.0)
                            .flex_grow(1.0)
                            .min_height(44.0)
                            .reactive(move |patch| {
                                let active = handles.tab.get() == tab_target;
                                patch.set_background(BackgroundStyle {
                                    color_rgba: if active { theme.accent } else { theme.chip_bg },
                                    corner_radius: 10.0,
                                    border_width: 0.0,
                                    border_rgba: 0,
                                });
                                patch.set_text_color(if active {
                                    theme.accent_ink
                                } else {
                                    theme.chip_ink
                                });
                            })
                            .on_tap(move || handles.tab.set(tab_target));
                    }
                })
                .width_pct(100.0)
                .padding(Insets {
                    top: 8.0,
                    bottom: 10.0,
                    left: 12.0,
                    right: 12.0,
                })
                .gap(8.0)
                .background(theme.surface_elevated)
                .border(1.0, theme.hairline);
            })
            .background(theme.surface)
            .avoid_keyboard(KeyboardBehavior::PadBottom)
            .width_pct(100.0)
            .height_pct(100.0);

            // RedBox Trap Overlay (host-owned, dismissible)
            cx.vstack(move |cx| {
                cx.reactive_text(move || {
                    handles
                        .redbox
                        .get()
                        .map_or_else(String::new, |t| format!("REDBOX · {}", t.title))
                })
                .font_size(14.0)
                .font_weight(700)
                .text_color(0xFFFF_FFFF);

                cx.reactive_text(move || {
                    handles
                        .redbox
                        .get()
                        .map_or_else(String::new, |t| t.message)
                })
                .font_size(12.5)
                .font_family("monospace")
                .text_color(0xFFE4_E6FF);

                cx.button("Dismiss RedBox")
                    .tag("scion_go_redbox_dismiss")
                    .font_size(12.5)
                    .font_weight(700)
                    .text_color(0xFFFF_FFFF)
                    .background(0x1118_27FF)
                    .corner_radius(8.0)
                    .min_height(38.0)
                    .on_tap(move || handles.redbox.set(None));
            })
            .tag("scion_go_redbox_overlay")
            .width_pct(100.0)
            .padding(Insets::all(16.0))
            .gap(10.0)
            .background(0x991B_1BFF)
            .corner_radius(12.0)
            .reactive(move |patch| patch.set_hidden(handles.redbox.get().is_none()));
        })
        .width_pct(100.0)
        .height_pct(100.0);
    });

    handles
}

/// The app under the name every Scion app is built by, and by which `scion verify` opens it. [`build_scion_go`] gives its handles as well.
pub fn build_app(rt: &mut Runtime) {
    let _ = build_scion_go(rt);
}

scion::android_entry!(build_app);

#[cfg(test)]
mod tests {
    use super::*;
    use scion_layout::{LayoutEngine, MockTextMeasurer};

    #[test]
    fn scion_go_mounts_preview_agents_and_redbox_overlay() {
        let mut rt = Runtime::new();
        let h = build_scion_go(&mut rt);
        let ops = rt.flush_mutations();
        let mut layout = LayoutEngine::new();
        let mut measurer = MockTextMeasurer::new();
        let frames = layout.compute(&mut rt, &mut measurer);
        assert!(!ops.is_empty());
        assert!(!frames.is_empty());

        h.tab.set(ScionGoTab::Agents);
        h.redbox.set(Some(RedBoxTrap {
            title: "Per-Frame Fuel Exhausted".into(),
            message: "Guest exceeded 5M fuel".into(),
            sha256_prefix: "deadbeef1234".into(),
            fuel_exhausted: true,
        }));
        assert!(!rt.flush_mutations().is_empty());
    }
}
