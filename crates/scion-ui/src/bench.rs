//! Deterministic stress scenarios for `scion bench`.
//!
//! An app opts in by calling [`mount_from_env`] at the top of its `build_app`: when the
//! `SCION_BENCH` environment variable names a scenario, the scenario replaces the app's UI and
//! drives itself from the virtual clock, so every run does the same work. `scion bench` then
//! reads frame telemetry over `DevTools` (device) or times frames in-process (`--platform host`).
//!
//! | Scenario | Work per frame |
//! |---|---|
//! | `virtual_list_1000` | 1,000-row recycled list scrolled through its native scroll view at 2,000pt/s, every frame |
//! | `theme_rebuild` | full rebuild of a product page in the next of the seven presets every 400ms |
//! | `hero_morph` | lightbox hero flight open / close every 700ms |
//! | `glass_shader_scroll` | recycled list of glass + live-shader cards, scrolled like `virtual_list_1000` |

use std::cell::Cell;
use std::rc::Rc;

use scion_core::{Align, Dimension, NodeId, Runtime};

use crate::blocks::social::{Lightbox, MediaTile, media_collage_with_lightbox, media_lightbox};
use crate::chrome::{GlassBlur, NativeChrome};
use crate::components::{ButtonVariant, button, card};
use crate::ergonomics::VirtualList;
use crate::motion::scroll_to;
use crate::perf::ScionPerfOverlay;
use crate::presets::Preset;
use crate::responsive::{PageScaffold, ResponsiveGrid};
use crate::shader::{Shaded, Shader};
use crate::theme::Theme;
use crate::typography::{TextStyle, Typography};

/// Environment variable naming the scenario to run.
pub const BENCH_ENV: &str = "SCION_BENCH";
/// Scroll speed of the scroll scenarios, in points per second. Position is a function of each
/// frame's presentation time, so the work per frame scales with the refresh rate (more, smaller
/// steps at 240Hz than at 60Hz) instead of assuming one.
pub const SCROLL_SPEED_PT_S: f32 = 2_000.0;

/// A benchmark scenario.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scenario {
    /// 1,000-row recycled list under continuous scrolling.
    VirtualList1000,
    /// Full rebuilds cycling through every preset.
    ThemeRebuild,
    /// Repeated lightbox hero flights.
    HeroMorph,
    /// Glass and live-shader cards under continuous scrolling.
    GlassShaderScroll,
}

thread_local! {
    /// Preset index for `theme_rebuild`, surviving the rebuilds it triggers.
    // Already `const`: clippy reports `missing_const_for_thread_local` here on Android only.
    #[allow(clippy::missing_const_for_thread_local)]
    static THEME_STEP: Cell<usize> = const { Cell::new(0) };
}

impl Scenario {
    /// Every scenario.
    pub const ALL: [Self; 4] = [Self::VirtualList1000, Self::ThemeRebuild, Self::HeroMorph, Self::GlassShaderScroll];

    /// CLI / environment name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::VirtualList1000 => "virtual_list_1000",
            Self::ThemeRebuild => "theme_rebuild",
            Self::HeroMorph => "hero_morph",
            Self::GlassShaderScroll => "glass_shader_scroll",
        }
    }

    /// Parses a scenario name.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == name.trim())
    }

    /// The scenario named by `SCION_BENCH`, if any. Always `None` in release builds without the
    /// `devtools` feature, so shipped apps never read it and the scenarios are linked out.
    #[must_use]
    pub fn from_env() -> Option<Self> {
        #[cfg(any(debug_assertions, feature = "devtools"))]
        return std::env::var(BENCH_ENV).ok().as_deref().and_then(Self::parse);
        #[cfg(not(any(debug_assertions, feature = "devtools")))]
        None
    }

    /// Builds the scenario into `rt` and schedules its driver; returns the scrolled node for the
    /// scroll scenarios.
    pub fn mount(self, rt: &mut Runtime) -> Option<NodeId> {
        ScionPerfOverlay::set_route(self.name());
        #[cfg(any(debug_assertions, feature = "devtools"))]
        report::schedule(self);
        match self {
            Self::VirtualList1000 => mount_scroll(rt, 1_000, false),
            Self::GlassShaderScroll => mount_scroll(rt, 400, true),
            Self::ThemeRebuild => {
                mount_theme_rebuild(rt);
                None
            }
            Self::HeroMorph => {
                mount_hero(rt);
                None
            }
        }
    }
}

/// Mounts the `SCION_BENCH` scenario instead of the app when one is requested. Call it first
/// in `build_app` and return when it reports `true`.
pub fn mount_from_env(rt: &mut Runtime) -> bool {
    match Scenario::from_env() {
        Some(scenario) => {
            scenario.mount(rt);
            true
        }
        None => false,
    }
}

const ROW: f32 = 64.0;
const GAP: f32 = 1.0;

fn mount_scroll(rt: &mut Runtime, rows: usize, glass: bool) -> Option<NodeId> {
    let vp = rt.viewport();
    let theme = Theme::preset(Preset::Midnight, vp.dark_mode);
    let height = vp.height;
    let list = rt.build(|cx| {
        let mut list = None;
        cx.screen(|cx| {
            list = Some(
                VirtualList::builder(move || rows, ROW)
                    .gap(GAP)
                    .viewport_height(height)
                    .build(cx, move |cx, index| {
                        let row = cx.hstack(move |cx| {
                            cx.view(|_| {})
                                .width(Dimension::Px(40.0))
                                .height(Dimension::Px(40.0))
                                .corner_radius(20.0)
                                .background(theme.accent);
                            cx.reactive_text(move || format!("Row {}", index.get() + 1))
                                .text_style(TextStyle::body(theme))
                                .flex_grow(1.0);
                            cx.reactive_text(move || format!("${}.00", (index.get() * 37) % 500))
                                .text_style(TextStyle::label(theme).tabular());
                        })
                        .align_items(Align::Center)
                        .gap(theme.m)
                        .padding(Theme::inset(theme.s))
                        .height(Dimension::Px(ROW))
                        .width(Dimension::Percent(100.0));
                        if glass {
                            row.corner_radius(18.0).glass_blur(GlassBlur::Regular).shader(Shader::aurora_from(&theme));
                        }
                    })
                    .id(),
            );
        })
        .background(theme.surface);
        list
    })?;
    let max = (rows as f32 * (ROW + GAP) - height).max(1.0);
    let start = Rc::new(Cell::new(None::<u64>));
    rt.schedule_frame(move |now_ms| {
        let t0 = *start.get().get_or_insert(now_ms);
        start.set(Some(t0));
        let travelled = SCROLL_SPEED_PT_S * (now_ms - t0) as f32 / 1000.0;
        // Ping-pong between top and bottom.
        let lap = travelled % (2.0 * max);
        let y = if lap <= max { lap } else { 2.0 * max - lap };
        scroll_to(list, y, false);
    });
    Some(list)
}

fn mount_theme_rebuild(rt: &mut Runtime) {
    let step = THEME_STEP.with(Cell::get);
    let preset = Preset::ALL[step % Preset::ALL.len()];
    // Light, like the Flutter and React Native twins.
    let theme = Theme::preset(preset, false);
    rt.build(|cx| {
        PageScaffold::new(theme).mount(cx, move |cx| {
            cx.text(preset.name()).text_style(TextStyle::display(theme));
            ResponsiveGrid::with_min_width(150.0).mount(cx, move |cx| {
                for i in 0..24 {
                    card(cx, theme, move |cx| {
                        cx.text(format!("Product {i}")).text_style(TextStyle::title(theme));
                        cx.text(format!("${}.00", 20 + i * 7)).text_style(TextStyle::body(theme).tabular());
                        button(cx, "Add", ButtonVariant::Primary, theme);
                    });
                }
            });
        });
    });
    rt.schedule_after(400, move || {
        THEME_STEP.with(|s| s.set(step + 1));
        scion_layout::lifecycle::request_rebuild();
    });
}

fn mount_hero(rt: &mut Runtime) {
    let theme = Theme::preset(Preset::Social, rt.viewport().dark_mode);
    let tiles: Vec<MediaTile> = (0..4)
        .map(|i| MediaTile::new([0x1E3A_8AFF, 0x7C3A_EDFF, 0x0F76_6EFF, 0xB45F_06FF][i], "photo", format!("Photo {}", i + 1)))
        .collect();
    let lightbox = rt.build(|cx| {
        let lightbox = Lightbox::new(cx, tiles.len());
        let for_page = tiles.clone();
        PageScaffold::new(theme).mount(cx, move |cx| {
            cx.text("Hero morph").text_style(TextStyle::display(theme));
            media_collage_with_lightbox(cx, &for_page, lightbox, 0, theme);
        });
        media_lightbox(cx, lightbox, &tiles, theme);
        lightbox
    });
    let open = Rc::new(Cell::new(false));
    let photo = Rc::new(Cell::new(0usize));
    rt.schedule_interval(700, move || {
        if open.get() {
            lightbox.close();
        } else {
            photo.set((photo.get() + 1) % 4);
            lightbox.show(photo.get());
        }
        open.set(!open.get());
    });
}

/// Self-report for cross-framework comparisons (`benchmarks/compare`): with
/// `SCION_BENCH_REPORT_SECONDS=<n>`, after a 2s warm-up the app summarizes the next `n` seconds of
/// its own frame telemetry and prints one `SCION_COMPARE {json}` line to stdout, the same line the
/// Flutter twin prints, so a device run needs nothing but the app's console.
#[cfg(any(debug_assertions, feature = "devtools"))]
mod report {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use scion_core::devtools::{FRAMES, FrameSample, FrameStats, percentile};

    use super::Scenario;

    /// Environment variable with the measured seconds.
    pub const REPORT_ENV: &str = "SCION_BENCH_REPORT_SECONDS";
    const WARMUP: Duration = Duration::from_secs(2);

    /// Starts the report once per process (`theme_rebuild` remounts on every rebuild). Runs on its
    /// own thread on the wall clock: rebuilds replace the runtime and its timers.
    pub(super) fn schedule(scenario: Scenario) {
        static STARTED: AtomicBool = AtomicBool::new(false);
        let Some(seconds) = std::env::var(REPORT_ENV).ok().and_then(|s| s.parse::<f64>().ok()).filter(|s| *s > 0.0) else { return };
        if STARTED.swap(true, Ordering::Relaxed) {
            return;
        }
        std::thread::spawn(move || {
            std::thread::sleep(WARMUP);
            // The ring keeps only the last `RING_FRAMES` frames (5 s at 60 Hz, 2.5 s at 120 Hz):
            // drain it every 500 ms so the report covers the whole measured window.
            let end = std::time::Instant::now() + Duration::from_secs_f64(seconds);
            let mut last = FRAMES.latest_frame();
            let mut samples = Vec::new();
            loop {
                let now = std::time::Instant::now();
                if now >= end {
                    break;
                }
                std::thread::sleep((end - now).min(Duration::from_millis(500)));
                let fresh = FRAMES.since(last);
                last = fresh.last().map_or(last, |sample| sample.frame);
                samples.extend(fresh);
            }
            scion_core::devtools::emit_bench_line(&format!("SCION_COMPARE {}", json(scenario, &samples)));
        });
    }

    fn percentiles(mut values: Vec<f64>) -> String {
        values.sort_by(f64::total_cmp);
        format!(
            "{{\"p50\":{:.3},\"p95\":{:.3},\"p99\":{:.3},\"p999\":{:.3}}}",
            percentile(&values, 0.50), percentile(&values, 0.95), percentile(&values, 0.99), percentile(&values, 0.999)
        )
    }

    /// The comparison line for `samples`.
    pub(super) fn json(scenario: Scenario, samples: &[FrameSample]) -> String {
        let stats = FrameStats::from_samples(samples);
        let mut hz: Vec<u16> = samples.iter().map(|s| s.active_hz).filter(|h| *h > 0).collect();
        hz.sort_unstable();
        let hz = hz.get(hz.len() / 2).copied().unwrap_or(0);
        let intervals = samples.iter().filter(|s| s.actual_dt_us > 0).map(|s| f64::from(s.actual_dt_us) / 1000.0).collect();
        let work = samples.iter().map(|s| f64::from(s.work_us()) / 1000.0).collect();
        let peak_mb = samples.iter().map(|s| s.rss_bytes).max().unwrap_or(0) as f64 / 1_048_576.0;
        let stage = |f: fn(&FrameSample) -> u32| percentiles(samples.iter().map(|s| f64::from(f(s)) / 1000.0).collect());
        let stages = format!(
            "{{\"state\":{},\"layout\":{},\"mount\":{}}}",
            stage(|s| s.rust_state_us),
            stage(|s| s.taffy_layout_us),
            stage(|s| s.native_mount_us)
        );
        format!(
            "{{\"framework\":\"scion\",\"scenario\":\"{}\",\"mode\":\"{}\",\"hz\":{hz},\"frames\":{},\"interval_ms\":{},\"work_ms\":{},\"dropped\":{},\"stages_ms\":{stages},\"peak_footprint_mb\":{peak_mb:.1}}}",
            scenario.name(),
            if cfg!(debug_assertions) { "debug" } else { "release" },
            samples.len(),
            percentiles(intervals),
            percentiles(work),
            stats.dropped
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The report module (and the frame ring it reads) only exists in debug / `devtools` builds.
    #[cfg(any(debug_assertions, feature = "devtools"))]
    #[test]
    fn comparison_reports_are_json() {
        let samples: Vec<scion_core::devtools::FrameSample> = (1..=120)
            .map(|i| scion_core::devtools::FrameSample {
                frame: i,
                budget_us: 16_667,
                actual_dt_us: if i == 60 { 40_000 } else { 16_667 },
                rust_state_us: 300,
                native_mount_us: 200,
                active_hz: 60,
                rss_bytes: 30 << 20,
                ..Default::default()
            })
            .collect();
        let line = report::json(Scenario::VirtualList1000, &samples);
        let v: serde_json::Value = serde_json::from_str(&line).expect(&line);
        assert_eq!(v["framework"], "scion");
        assert_eq!(v["frames"], 120);
        assert_eq!(v["dropped"], 1);
        assert_eq!(v["hz"], 60);
        assert!((v["work_ms"]["p50"].as_f64().unwrap() - 0.5).abs() < 1e-9);
        assert!((v["peak_footprint_mb"].as_f64().unwrap() - 30.0).abs() < 0.05);
    }

    #[test]
    fn names_round_trip() {
        for s in Scenario::ALL {
            assert_eq!(Scenario::parse(s.name()), Some(s));
        }
        assert_eq!(Scenario::parse("nope"), None);
    }

    #[test]
    fn scroll_scenarios_drive_their_list_from_the_clock() {
        for scenario in [Scenario::VirtualList1000, Scenario::GlassShaderScroll] {
            // 60Hz and 240Hz frames over the same 100ms reach the same offset; 240Hz takes 4x the steps.
            for frame_ms in [16u64, 4] {
                let _ = scion_layout::motion::drain();
                let mut rt = Runtime::new();
                let list = scenario.mount(&mut rt).expect("list");
                rt.flush_mutations();
                let frames = 96 / frame_ms;
                for _ in 0..=frames {
                    rt.advance_clock(frame_ms);
                }
                let scrolls: Vec<f32> = scion_layout::motion::drain()
                    .into_iter()
                    .filter(|c| c.node == list)
                    .filter_map(|c| match c.kind {
                        scion_layout::motion::MotionKind::ScrollTo { y, .. } => Some(y),
                        _ => None,
                    })
                    .collect();
                assert_eq!(scrolls.len() as u64, frames + 1, "{scenario:?} at {frame_ms}ms: one scroll per frame");
                assert_eq!(scrolls[0], 0.0);
                assert!((scrolls.last().copied().unwrap_or_default() - 192.0).abs() < 0.5, "{scenario:?}: {scrolls:?}");
            }
        }
    }

    #[test]
    fn theme_rebuild_cycles_presets_and_hero_toggles() {
        let mut rt = Runtime::new();
        Scenario::ThemeRebuild.mount(&mut rt);
        assert!(rt.node_count() > 100);
        rt.advance_clock(400);
        assert!(scion_layout::lifecycle::take_rebuild_request());
        let mut rt = Runtime::new();
        Scenario::HeroMorph.mount(&mut rt);
        rt.flush_mutations();
        rt.advance_clock(700);
        assert!(rt.nodes().any(|(_, n)| n.a11y_label.as_deref() == Some("Close photo")));
    }

    #[test]
    fn theme_rebuilds_reconcile_across_every_preset() {
        let mut old = Runtime::new();
        Scenario::ThemeRebuild.mount(&mut old);
        old.flush_mutations();
        for step in 1..=Preset::ALL.len() {
            THEME_STEP.with(|s| s.set(step));
            let mut fresh = Runtime::new();
            Scenario::ThemeRebuild.mount(&mut fresh);
            let diverged = fresh
                .nodes()
                .find(|(id, n)| old.get_node(*id).is_none_or(|o| o.kind != n.kind || o.tag != n.tag || o.children != n.children || o.event_handlers != n.event_handlers))
                .map(|(id, n)| (id, n.kind, n.tag.clone(), old.get_node(id).map(|o| (o.kind, o.tag.clone(), o.event_handlers.clone(), n.event_handlers.clone()))));
            assert!(fresh.adopt_mounted_from(&old), "step {step}: {} vs {} nodes, first divergence {diverged:?}", fresh.node_count(), old.node_count());
            let ops = fresh.flush_mutations();
            assert!(!ops.iter().any(|op| matches!(op, scion_core::MutationOp::CreateView { .. } | scion_core::MutationOp::DestroyView { .. })));
            old = fresh;
        }
        THEME_STEP.with(|s| s.set(0));
    }

    /// What a theme switch asks of every `Text` label: the mounter keeps each node and only hears
    /// about the style. Most presets change the type scale, so those switches legitimately
    /// re-render labels; presets that share a scale must be a recolor and nothing else.
    #[test]
    fn theme_switch_restyles_text_in_place() {
        use scion_core::{MutationOp, WidgetKind};
        let mut old = Runtime::new();
        Scenario::ThemeRebuild.mount(&mut old);
        old.flush_mutations();
        let mut color_only_steps = 0;
        for step in 1..=Preset::ALL.len() {
            THEME_STEP.with(|s| s.set(step));
            let mut fresh = Runtime::new();
            Scenario::ThemeRebuild.mount(&mut fresh);
            assert!(fresh.adopt_mounted_from(&old));
            let ops = fresh.flush_mutations();
            let is_text = |id: NodeId| fresh.get_node(id).is_some_and(|n| n.kind == WidgetKind::Text);
            let texts = fresh.nodes().filter(|(_, n)| n.kind == WidgetKind::Text).count();
            let (mut styles, mut font_changes, mut set_texts) = (0, 0, 0);
            for op in &ops {
                match op {
                    MutationOp::CreateView { id, .. } | MutationOp::DestroyView { id } if is_text(*id) => {
                        panic!("step {step}: text node {id:?} recreated by a theme switch");
                    }
                    MutationOp::SetText { id, .. } if is_text(*id) => set_texts += 1,
                    MutationOp::SetTextStyle { id, font_size, weight, font_family, .. } if is_text(*id) => {
                        styles += 1;
                        let prev = &old.get_node(*id).expect("adopted node").text_style;
                        if (prev.font_size, prev.weight, prev.font_family.as_deref()) != (*font_size, *weight, font_family.as_deref()) {
                            font_changes += 1;
                        }
                    }
                    _ => {}
                }
            }
            // Every label is restyled (the color changed), only the preset-name title changes text.
            assert_eq!(styles, texts, "step {step}");
            assert_eq!(set_texts, 1, "step {step}");
            if font_changes == 0 {
                color_only_steps += 1;
            }
            old = fresh;
        }
        // Some presets share a type scale: those switches are pure recolors.
        assert!(color_only_steps >= 1, "no color-only switch in the preset cycle");
        THEME_STEP.with(|s| s.set(0));
    }
}
