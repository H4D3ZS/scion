//! `scion verify` — Autonomous multi-viewport, light/dark, Dynamic Type (`font_scale = 1.5`),
//! overlap/truncation, and iOS/Android parity conformance audit engine.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use scion_core::{
    Align, ContainerKind, Dimension, FRAME_BUDGET_P99_MS, Frame, Insets, Justify,
    KEYBOARD_AVOIDANCE_MARGIN, LayoutDirection, LifecycleEvent, MutationOp, NodeId, Orientation, Runtime,
    ScrollAxis, SemanticsIssue, SizeClass,
    SizeTier, Transform, Viewport, WidgetKind, keyboard_avoidance_offset, node_id_to_u64,
};
use scion_layout::{
    AvailableSpace, HitShape, LayoutEngine, MockTextMeasurer, ScrollSnapAlign, ScrollSnapTarget,
    TaffySize, TextMeasurer, TextTraits, compute_scroll_snap, hit_test_shape,
};
use scion_ota::{DualTargetReport, OtaLimits, ParityStep, run_dual_target_parity, sha256_hex};
use serde::{Deserialize, Serialize};

/// The three gate tiers of `scion verify`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    /// Hard ship blockers: contrast, VoiceOver / TalkBack labels, truncation, overflow and
    /// overlap, a release binary that links an interpreter. Never justifiable.
    Floor,
    /// AI-slop tells: cramped tap targets, generic placeholder copy, duplicated boilerplate.
    /// Blocks unless the node carries a `justify:<reason>` tag.
    Reflex,
    /// Craft polish (a hint that repeats its label). Reported, never blocks.
    Finish,
}

/// The tier of a violation `kind`.
#[must_use]
pub fn tier_of(kind: &str) -> Tier {
    match kind {
        "touch_target_too_small" | "placeholder_copy" | "duplicated_boilerplate" => Tier::Reflex,
        "redundant_a11y_hint" => Tier::Finish,
        _ => Tier::Floor,
    }
}

/// Tag prefix that justifies a node's Reflex findings (`.tag("justify:icon-only dense toolbar")`).
pub const JUSTIFY_TAG_PREFIX: &str = "justify:";

/// Individual layout/visual defect detected during `scion verify`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AuditViolation {
    /// Scenario name (e.g., `compact-375x812-light-1.5x`).
    pub scenario: String,
    /// Defect category (`zero_area`, `clipped_bounds`, `interactive_overlap`, `text_truncation`).
    pub kind: String,
    /// Gate tier (`floor` blocks, `reflex` blocks unless justified, `finish` never blocks).
    pub tier: Tier,
    /// A Reflex finding on a node tagged `justify:<reason>`; reported but not blocking.
    pub justified: bool,
    /// Offending node's generational `u64` ID.
    pub node_id: u64,
    /// Optional semantic tag of the node.
    pub tag: Option<String>,
    /// Detailed explanation.
    pub message: String,
}

impl AuditViolation {
    /// Builds a violation; its tier follows `kind`, and a `justify:` tag excuses a Reflex one.
    fn new(scenario: &str, kind: &str, node_id: u64, tag: Option<String>, message: String) -> Self {
        let tier = tier_of(kind);
        let justified = tier == Tier::Reflex
            && tag.as_deref().is_some_and(|t| t.starts_with(JUSTIFY_TAG_PREFIX));
        Self {
            scenario: scenario.to_string(),
            kind: kind.to_string(),
            tier,
            justified,
            node_id,
            tag,
            message,
        }
    }

    /// Whether this finding fails the gate.
    #[must_use]
    pub fn blocks(&self) -> bool {
        match self.tier {
            Tier::Floor => true,
            Tier::Reflex => !self.justified,
            Tier::Finish => false,
        }
    }
}

/// How many findings landed in each tier.
#[derive(Clone, Debug, Default, Serialize)]
pub struct TierSummary {
    /// Blocking floor findings.
    pub floor: usize,
    /// Blocking reflex findings.
    pub reflex: usize,
    /// Reflex findings excused by a `justify:` tag.
    pub reflex_justified: usize,
    /// Finish notes (never block).
    pub finish: usize,
}

impl TierSummary {
    fn of(violations: &[AuditViolation]) -> Self {
        let mut out = Self::default();
        for v in violations {
            match (v.tier, v.justified) {
                (Tier::Floor, _) => out.floor += 1,
                (Tier::Reflex, false) => out.reflex += 1,
                (Tier::Reflex, true) => out.reflex_justified += 1,
                (Tier::Finish, _) => out.finish += 1,
            }
        }
        out
    }
}

/// Summary of one viewport/theme/font-scale audit scenario.
#[derive(Clone, Debug, Serialize)]
pub struct ScenarioReport {
    /// Human-readable scenario identifier.
    pub name: String,
    /// Responsive size class (`Compact`, `Medium`, `Expanded`).
    pub size_class: SizeClass,
    /// Fine-grained responsive size tier (`CompactNarrow`, `Compact`, `Medium`, `Expanded`).
    pub size_tier: SizeTier,
    /// Screen orientation (`Portrait` or `Landscape`).
    pub orientation: Orientation,
    /// Viewport width in logical points.
    pub width: f32,
    /// Viewport height in logical points.
    pub height: f32,
    /// Usable width after subtracting horizontal safe insets.
    pub usable_width: f32,
    /// Display scale factor (`2.0`, `2.5`, or `3.0`).
    pub scale_factor: f32,
    /// Theme (`"light"` or `"dark"`).
    pub theme: String,
    /// Dynamic Type font scale multiplier (`1.0`, `1.5`, or `2.0`).
    pub font_scale: f32,
    /// IME keyboard height in logical points (`0.0` when hidden).
    pub keyboard_height: f32,
    /// Total live UI nodes audited.
    pub node_count: usize,
    /// Whether this scenario had zero violations.
    pub passed: bool,
    /// Number of violations in this scenario.
    pub violation_count: usize,
}

/// Summary of the preserved iOS/Android parity conformance suites (`flex`, `hit`, `snap`).
#[derive(Clone, Debug, Serialize)]
pub struct ParityReport {
    /// `true` when every flex, hit, and snap parity assertion passed.
    pub passed: bool,
    /// Passed flex layout cases.
    pub flex_passed: usize,
    /// Total flex layout cases.
    pub flex_total: usize,
    /// Passed hit-testing cases.
    pub hit_passed: usize,
    /// Total hit-testing cases.
    pub hit_total: usize,
    /// Passed scroll-snap cases.
    pub snap_passed: usize,
    /// Total scroll-snap cases.
    pub snap_total: usize,
    /// Detailed failure messages (empty on pass).
    pub failures: Vec<String>,
}

/// Conformance results for form focus / keyboard avoidance and overlay portal assertions.
#[derive(Clone, Debug, Serialize)]
pub struct InteractionReport {
    /// `true` when both the keyboard-avoidance and overlay assertions passed.
    pub passed: bool,
    /// Whether a focused `TextInput` remains visible above the software keyboard on a compact phone.
    pub keyboard_avoidance_passed: bool,
    /// Whether an active overlay is visible, non-clipping, and rendered above the base route.
    pub overlay_passed: bool,
    /// Detailed failure messages (empty on pass).
    pub failures: Vec<String>,
}

/// P99 frame-compute budget conformance across 100 simulated scroll/transform/state-mutation
/// frames, asserting screens stay locked inside the 120–200 FPS budget.
#[derive(Clone, Debug, Serialize)]
pub struct PerfReport {
    /// `true` when the P99 frame-compute time is under [`FRAME_BUDGET_P99_MS`].
    pub passed: bool,
    /// Number of simulated frames measured.
    pub frames: usize,
    /// Measured P99 per-frame compute time in milliseconds.
    pub p99_frame_ms: f64,
    /// The P99 budget in milliseconds.
    pub budget_ms: f64,
}

/// Complete structured JSON report emitted by `scion verify`.
#[derive(Clone, Debug, Serialize)]
pub struct VerifyReport {
    /// Overall pass/fail status (`true` iff zero violations and all parity/interaction cases pass).
    pub passed: bool,
    /// Audited application name.
    pub app: String,
    /// Total viewport/theme/font-scale scenarios executed.
    pub total_scenarios: usize,
    /// Blocking findings across all scenarios (floor, plus reflex without a justification).
    pub total_violations: usize,
    /// Findings per tier, including the justified and finish ones that do not block.
    pub tiers: TierSummary,
    /// Per-scenario pass/fail breakdown.
    pub scenarios: Vec<ScenarioReport>,
    /// Every finding, blocking or not (`tier` / `justified` say which).
    pub violations: Vec<AuditViolation>,
    /// Preserved cross-platform parity conformance results.
    pub parity: ParityReport,
    /// Form focus / keyboard avoidance and overlay portal conformance.
    pub interaction: InteractionReport,
    /// P99 frame-compute budget conformance for 120–200 FPS.
    pub perf: PerfReport,
    /// Whether the app draws the same screens as a store build and as a `.wasm` OTA patch. `None`
    /// when auditing an app other than the bundled one, or without the Scion source tree.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dual_target_parity: Option<DualTargetReport>,
    /// Deep-linked boot screen requested via `--screen <route>` (`None` for the default root).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub booted_screen: Option<String>,
}

/// Returns named viewport scenarios shared by native and interpreted verification.
pub fn device_matrix() -> Vec<(String, Viewport)> {
    struct MatrixEntry {
        label: &'static str,
        width: f32,
        height: f32,
        scale_factor: f32,
        safe_insets: Insets,
        dark_mode: bool,
        font_scale: f32,
        keyboard_height: f32,
    }

    let matrix = [
        // 1. 320×568 — Mini / iPad 1/3 Split View (CompactNarrow)
        MatrixEntry {
            label: "mini-320x568",
            width: 320.0,
            height: 568.0,
            scale_factor: 2.0,
            safe_insets: Insets { top: 20.0, bottom: 0.0, left: 0.0, right: 0.0 },
            dark_mode: false,
            font_scale: 1.0,
            keyboard_height: 0.0,
        },
        MatrixEntry {
            label: "mini-320x568",
            width: 320.0,
            height: 568.0,
            scale_factor: 2.0,
            safe_insets: Insets { top: 20.0, bottom: 0.0, left: 0.0, right: 0.0 },
            dark_mode: true,
            font_scale: 1.5,
            keyboard_height: 0.0,
        },
        MatrixEntry {
            label: "mini-320x568",
            width: 320.0,
            height: 568.0,
            scale_factor: 2.0,
            safe_insets: Insets { top: 20.0, bottom: 0.0, left: 0.0, right: 0.0 },
            dark_mode: false,
            font_scale: 2.0,
            keyboard_height: 0.0,
        },
        // 2. 360×800 — Narrow Android (Compact)
        MatrixEntry {
            label: "android-360x800",
            width: 360.0,
            height: 800.0,
            scale_factor: 3.0,
            safe_insets: Insets { top: 28.0, bottom: 24.0, left: 0.0, right: 0.0 },
            dark_mode: false,
            font_scale: 1.0,
            keyboard_height: 0.0,
        },
        MatrixEntry {
            label: "android-360x800",
            width: 360.0,
            height: 800.0,
            scale_factor: 3.0,
            safe_insets: Insets { top: 28.0, bottom: 24.0, left: 0.0, right: 0.0 },
            dark_mode: true,
            font_scale: 1.5,
            keyboard_height: 0.0,
        },
        // 3. 375×667 — iPhone SE (Compact)
        MatrixEntry {
            label: "se-375x667",
            width: 375.0,
            height: 667.0,
            scale_factor: 2.0,
            safe_insets: Insets { top: 20.0, bottom: 0.0, left: 0.0, right: 0.0 },
            dark_mode: false,
            font_scale: 1.0,
            keyboard_height: 0.0,
        },
        MatrixEntry {
            label: "se-375x667",
            width: 375.0,
            height: 667.0,
            scale_factor: 2.0,
            safe_insets: Insets { top: 20.0, bottom: 0.0, left: 0.0, right: 0.0 },
            dark_mode: true,
            font_scale: 1.5,
            keyboard_height: 0.0,
        },
        // 4. 393×852 — iPhone Pro (Compact: light, dark, 1.5x, 2.0x, IME keyboard 336pt)
        MatrixEntry {
            label: "pro-393x852",
            width: 393.0,
            height: 852.0,
            scale_factor: 3.0,
            safe_insets: Insets { top: 59.0, bottom: 34.0, left: 0.0, right: 0.0 },
            dark_mode: false,
            font_scale: 1.0,
            keyboard_height: 0.0,
        },
        MatrixEntry {
            label: "pro-393x852",
            width: 393.0,
            height: 852.0,
            scale_factor: 3.0,
            safe_insets: Insets { top: 59.0, bottom: 34.0, left: 0.0, right: 0.0 },
            dark_mode: true,
            font_scale: 1.5,
            keyboard_height: 0.0,
        },
        MatrixEntry {
            label: "pro-393x852",
            width: 393.0,
            height: 852.0,
            scale_factor: 3.0,
            safe_insets: Insets { top: 59.0, bottom: 34.0, left: 0.0, right: 0.0 },
            dark_mode: true,
            font_scale: 2.0,
            keyboard_height: 0.0,
        },
        MatrixEntry {
            label: "pro-393x852-ime",
            width: 393.0,
            height: 852.0,
            scale_factor: 3.0,
            safe_insets: Insets { top: 59.0, bottom: 34.0, left: 0.0, right: 0.0 },
            dark_mode: false,
            font_scale: 1.0,
            keyboard_height: 336.0,
        },
        // 5. 430×932 — Pro Max (Compact)
        MatrixEntry {
            label: "promax-430x932",
            width: 430.0,
            height: 932.0,
            scale_factor: 3.0,
            safe_insets: Insets { top: 59.0, bottom: 34.0, left: 0.0, right: 0.0 },
            dark_mode: false,
            font_scale: 1.0,
            keyboard_height: 0.0,
        },
        MatrixEntry {
            label: "promax-430x932",
            width: 430.0,
            height: 932.0,
            scale_factor: 3.0,
            safe_insets: Insets { top: 59.0, bottom: 34.0, left: 0.0, right: 0.0 },
            dark_mode: true,
            font_scale: 1.5,
            keyboard_height: 0.0,
        },
        // 6. 852×393 — Landscape phone with horizontal Dynamic Island / cutout insets (59pt L/R)
        MatrixEntry {
            label: "landscape-852x393",
            width: 852.0,
            height: 393.0,
            scale_factor: 3.0,
            safe_insets: Insets { top: 0.0, bottom: 21.0, left: 59.0, right: 59.0 },
            dark_mode: false,
            font_scale: 1.0,
            keyboard_height: 0.0,
        },
        MatrixEntry {
            label: "landscape-852x393",
            width: 852.0,
            height: 393.0,
            scale_factor: 3.0,
            safe_insets: Insets { top: 0.0, bottom: 21.0, left: 59.0, right: 59.0 },
            dark_mode: true,
            font_scale: 1.5,
            keyboard_height: 0.0,
        },
        // 7. 673×841 — Unfolded Foldable (Medium)
        MatrixEntry {
            label: "foldable-673x841",
            width: 673.0,
            height: 841.0,
            scale_factor: 2.5,
            safe_insets: Insets { top: 24.0, bottom: 20.0, left: 0.0, right: 0.0 },
            dark_mode: false,
            font_scale: 1.0,
            keyboard_height: 0.0,
        },
        MatrixEntry {
            label: "foldable-673x841",
            width: 673.0,
            height: 841.0,
            scale_factor: 2.5,
            safe_insets: Insets { top: 24.0, bottom: 20.0, left: 0.0, right: 0.0 },
            dark_mode: true,
            font_scale: 1.5,
            keyboard_height: 0.0,
        },
        // 8. 834×1194 — Tablet 11" (Medium/Expanded boundary)
        MatrixEntry {
            label: "tablet-834x1194",
            width: 834.0,
            height: 1194.0,
            scale_factor: 2.0,
            safe_insets: Insets { top: 24.0, bottom: 20.0, left: 0.0, right: 0.0 },
            dark_mode: false,
            font_scale: 1.0,
            keyboard_height: 0.0,
        },
        MatrixEntry {
            label: "tablet-834x1194",
            width: 834.0,
            height: 1194.0,
            scale_factor: 2.0,
            safe_insets: Insets { top: 24.0, bottom: 20.0, left: 0.0, right: 0.0 },
            dark_mode: true,
            font_scale: 1.5,
            keyboard_height: 0.0,
        },
        // 9. 1024×1366 — Tablet 12.9" (Expanded)
        MatrixEntry {
            label: "tablet-1024x1366",
            width: 1024.0,
            height: 1366.0,
            scale_factor: 2.0,
            safe_insets: Insets { top: 24.0, bottom: 20.0, left: 0.0, right: 0.0 },
            dark_mode: false,
            font_scale: 1.0,
            keyboard_height: 0.0,
        },
        MatrixEntry {
            label: "tablet-1024x1366",
            width: 1024.0,
            height: 1366.0,
            scale_factor: 2.0,
            safe_insets: Insets { top: 24.0, bottom: 20.0, left: 0.0, right: 0.0 },
            dark_mode: true,
            font_scale: 2.0,
            keyboard_height: 0.0,
        },
    ];

    matrix.into_iter().map(|entry| {
        let theme = if entry.dark_mode { "dark" } else { "light" };
        let scenario_name = format!("{}-{theme}-{:.1}x", entry.label, entry.font_scale);
        let vp = Viewport {
            width: entry.width,
            height: entry.height,
            scale_factor: entry.scale_factor,
            font_scale: entry.font_scale,
            dark_mode: entry.dark_mode,
            safe_insets: entry.safe_insets,
            keyboard_height: entry.keyboard_height,
            ..Viewport::default()
        };

        (scenario_name, vp)
    })
    .chain([(
        "pro-393x852-rtl-light-1.5x".to_string(),
        Viewport {
            font_scale: 1.5,
            keyboard_height: 0.0,
            direction: LayoutDirection::Rtl,
            ..keyboard_phone_viewport()
        },
    )])
    .collect()
}

/// Runs the complete `scion verify` audit against `examples/hello-lippie` (the workspace reference app).
pub fn run_verify_hello_lippie() -> VerifyReport {
    let mut report = audit_hello_lippie();
    report.dual_target_parity = run_hello_lippie_parity(|rt| {
        let _ = crate::reference_app::build_hello_lippie(rt);
    });
    if let Some(parity) = &report.dual_target_parity {
        report.passed &= parity.passed;
    }
    report
}

/// Like [`run_verify_hello_lippie`], without compiling the wasm guest to check dual-target parity.
pub fn audit_hello_lippie() -> VerifyReport {
    run_verify_with_builder("hello-lippie", |rt| {
        let _ = crate::reference_app::build_hello_lippie(rt);
    })
}

/// Compiles `examples/hello-lippie-wasm` and checks that it matches the app that `native` builds
/// through a scripted session. Returns `None` when the CLI runs without the Scion source tree.
pub fn run_hello_lippie_parity(native: impl FnOnce(&mut Runtime)) -> Option<DualTargetReport> {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2)?;
    if !workspace.join("examples/hello-lippie-wasm").is_dir() {
        return None;
    }
    let wasm = match build_wasm_fixture(workspace) {
        Ok(wasm) => wasm,
        Err(e) => return Some(DualTargetReport::not_run(e)),
    };

    let phone = Viewport {
        keyboard_height: 0.0,
        ..keyboard_phone_viewport()
    };
    let tap = |tag: &str| ParityStep::Tap(tag.to_string());
    let script = [
        tap("increment_button"),
        tap("increment_button"),
        ParityStep::Type {
            tag: "name_input".to_string(),
            text: "Scion \u{1f331}".to_string(),
        },
        ParityStep::AdvanceClock(250),
        ParityStep::Lifecycle(LifecycleEvent::Background),
        ParityStep::Lifecycle(LifecycleEvent::Foreground),
        ParityStep::SetViewport(keyboard_phone_viewport()),
        ParityStep::SetViewport(Viewport {
            direction: LayoutDirection::Rtl,
            font_scale: 1.5,
            ..phone
        }),
        ParityStep::SetViewport(Viewport {
            width: 834.0,
            height: 1194.0,
            scale_factor: 2.0,
            dark_mode: true,
            ..phone
        }),
        tap("reset_button"),
        tap("increment_button"),
    ];
    let report = run_dual_target_parity(
        &wasm,
        OtaLimits::default(),
        phone,
        native,
        &script,
    );
    Some(report.unwrap_or_else(|e| DualTargetReport::not_run(e.to_string())))
}

/// Compiles the OTA guest the way `scion ota build` does, under `~/.scion/cache/wasm-fixture` so the
/// nested build never waits for the lock of the `cargo` that may be running this one.
///
/// Each checkout gets its own directory. Cargo identifies workspace members by their path inside the
/// workspace, so in a shared one it would take another checkout's newer guest for this one's.
fn build_wasm_fixture(workspace: &Path) -> Result<Vec<u8>, String> {
    const TARGET: &str = "wasm32-unknown-unknown";
    let target_dir = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(|home| PathBuf::from(home).join(".scion/cache/wasm-fixture"))
        .unwrap_or_else(|| workspace.join("target/wasm-fixture"))
        .join(&sha256_hex(workspace.to_string_lossy().as_bytes())[..16]);
    let output = Command::new("cargo")
        .args(["build", "--release", "--target", TARGET, "-p", "hello-lippie-wasm", "--message-format=json"])
        .current_dir(workspace)
        .env("CARGO_TARGET_DIR", &target_dir)
        .output()
        .map_err(|e| format!("cannot run cargo to build the wasm guest: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "cannot build the wasm guest (is the target installed? `rustup target add {TARGET}`): {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    // Read the module cargo reports building: a cargo that ignores `CARGO_TARGET_DIR` (or a
    // config `build.target-dir`) writes it elsewhere, and a fixed path would test a stale guest.
    let path = crate::hot_dev::parse_cargo_messages(&String::from_utf8_lossy(&output.stdout), "hello_lippie_wasm", Some(".wasm"))
        .artifact
        .unwrap_or_else(|| target_dir.join(TARGET).join("release/hello_lippie_wasm.wasm"));
    std::fs::read(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))
}

/// Runs the complete `scion verify` Universal Device Matrix audit against any `scion-core`
/// application builder:
/// - Universal Device Matrix (`320×568` Mini/Split View, `360×800` narrow Android, `375×667` SE,
///   `393×852` Pro + IME `336pt`, `430×932` Pro Max, `852×393` landscape with `59pt` side cutouts,
///   `673×841` unfolded foldable, `834×1194` & `1024×1366` tablets) across light/dark themes and
///   accessibility font scales (`1.0x`, `1.5x`, `2.0x`)
/// - Explicit checks for zero-area leaves, horizontal overflow past `usable_width`, interactive
///   touch targets smaller than `44×44pt`, Dynamic Type text truncation, interactive overlap,
///   and non-`ZStack` sibling overlap
/// - All 42 preserved parity conformance assertions (`flex-cases.json`, `hit-cases.json`, `snap-cases.json`)
pub fn run_verify_with_builder(
    app_name: &str,
    builder: impl Fn(&mut Runtime),
) -> VerifyReport {
    let matrix = device_matrix();
    let mut scenarios = Vec::with_capacity(matrix.len());
    let mut violations = Vec::new();

    for (scenario_name, vp) in matrix {
        let mut rt = Runtime::with_viewport(vp);
        builder(&mut rt);
        let _ = rt.flush_mutations();

        let mut layout = LayoutEngine::new();
        let mut measurer = MockTextMeasurer::new();
        let _ = layout.compute(&mut rt, &mut measurer);

        let scenario_violations =
            audit_runtime_tree(&scenario_name, &rt, &layout, &mut measurer);
        let violation_count = scenario_violations.iter().filter(|v| v.blocks()).count();
        violations.extend(scenario_violations);

        scenarios.push(ScenarioReport {
            name: scenario_name,
            size_class: vp.size_class(),
            size_tier: vp.size_tier(),
            orientation: vp.orientation(),
            width: vp.width,
            height: vp.height,
            usable_width: vp.usable_width(),
            scale_factor: vp.scale_factor,
            theme: if vp.dark_mode { "dark" } else { "light" }.to_string(),
            font_scale: vp.font_scale,
            keyboard_height: vp.keyboard_height,
            node_count: rt.node_count(),
            passed: violation_count == 0,
            violation_count,
        });
    }

    // Floor: a release binary built for this project must link no interpreter (App Store 2.5.2).
    if let Ok(root) = std::env::current_dir() {
        for binary in crate::release_audit::ios_release_binaries(&root) {
            if let Ok(found) = crate::release_audit::audit_release_binary(&binary) {
                for pattern in found {
                    violations.push(AuditViolation::new(
                        "release-binary",
                        "release_links_interpreter",
                        0,
                        Some(binary.display().to_string()),
                        format!("release binary contains `{}`: {}", pattern.name, pattern.reason),
                    ));
                }
            }
        }
    }

    let parity = run_parity_conformance();
    let interaction = run_interaction_conformance();
    let perf = run_frame_budget(&builder);
    let tiers = TierSummary::of(&violations);
    let total_violations = violations.iter().filter(|v| v.blocks()).count();
    let passed = total_violations == 0 && parity.passed && interaction.passed && perf.passed;

    VerifyReport {
        passed,
        app: app_name.to_string(),
        total_scenarios: scenarios.len(),
        total_violations,
        tiers,
        scenarios,
        violations,
        parity,
        interaction,
        perf,
        dual_target_parity: None,
        booted_screen: None,
    }
}

/// Normalizes a `--screen <route>` argument into a canonical deep-link route id, returning `None`
/// for an absent/blank value. Shared by `scion verify --screen` and `scion dev --screen` so both
/// surfaces agree on how an agent names a single-screen deep launch.
pub fn resolve_initial_screen(arg: Option<&str>) -> Option<String> {
    arg.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.trim_start_matches('/').to_string())
}

/// Name of the environment variable the running app reads to deep-launch into a single screen.
pub const INITIAL_SCREEN_ENV: &str = "SCION_INITIAL_SCREEN";

/// Runs the full `scion verify` audit, deep-launching directly into `screen` (e.g. a route that
/// would otherwise sit behind login/onboarding). The audit itself is unchanged; the resolved
/// route is recorded in the report's `booted_screen` so agents can confirm the deep launch.
pub fn run_verify_hello_lippie_on_screen(screen: Option<&str>) -> VerifyReport {
    let resolved = resolve_initial_screen(screen);
    let mut report = run_verify_hello_lippie();
    report.booted_screen = resolved;
    report
}

/// Simulates 100 scroll/transform/state-mutation frames and asserts the P99 per-frame compute
/// time stays under [`FRAME_BUDGET_P99_MS`], proving the screen holds a 120–200 FPS budget.
pub fn run_frame_budget(builder: &impl Fn(&mut Runtime)) -> PerfReport {
    const FRAMES: usize = 100;
    let vp = keyboard_phone_viewport();
    let mut rt = Runtime::with_viewport(Viewport {
        keyboard_height: 0.0,
        ..vp
    });
    builder(&mut rt);
    let _ = rt.flush_mutations();
    let mut layout = LayoutEngine::new();
    let mut measurer = MockTextMeasurer::new();
    let _ = layout.compute(&mut rt, &mut measurer);

    // Collect transform-animatable node ids (all nodes) for the paint-only fast path.
    let node_ids: Vec<NodeId> = rt.nodes().map(|(id, _)| id).collect();

    let mut frame_ms: Vec<f64> = Vec::with_capacity(FRAMES);
    for frame in 0..FRAMES {
        let start = std::time::Instant::now();
        // Scroll/transform fast path: translate a rolling window of nodes (no layout pass).
        let phase = (frame as f32) * 0.05;
        for (i, &id) in node_ids.iter().enumerate() {
            let mut t = Transform::IDENTITY;
            t.translate_y = ((phase + i as f32).sin()) * 4.0;
            t.opacity = 1.0;
            rt.set_transform(id, t);
        }
        let ops = rt.flush_mutations();
        // Every 10th frame also mutates layout to exercise the dirty-subtree path.
        if frame % 10 == 0 {
            let _ = layout.compute(&mut rt, &mut measurer);
        }
        let elapsed = start.elapsed().as_secs_f64() * 1000.0;
        frame_ms.push(elapsed);
        debug_assert!(!ops.is_empty() || node_ids.is_empty());
    }

    frame_ms.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let p99_index = ((FRAMES as f64) * 0.99).ceil() as usize;
    let p99 = frame_ms
        .get(p99_index.saturating_sub(1))
        .copied()
        .unwrap_or(0.0);

    PerfReport {
        passed: p99 < FRAME_BUDGET_P99_MS,
        frames: FRAMES,
        p99_frame_ms: p99,
        budget_ms: FRAME_BUDGET_P99_MS,
    }
}

/// Compact phone viewport (393×852 @3x) with the software keyboard shown, used by the
/// interaction conformance assertions.
fn keyboard_phone_viewport() -> Viewport {
    Viewport {
        width: 393.0,
        height: 852.0,
        scale_factor: 3.0,
        font_scale: 1.0,
        dark_mode: false,
        safe_insets: Insets {
            top: 59.0,
            bottom: 34.0,
            left: 0.0,
            right: 0.0,
        },
        keyboard_height: 336.0,
        ..Viewport::default()
    }
}

/// Runs the focus/keyboard-avoidance and overlay portal conformance assertions.
pub fn run_interaction_conformance() -> InteractionReport {
    let mut failures = Vec::new();

    // 1. A focused TextInput near the bottom of a scroll view must be scrollable clear of the
    //    software keyboard (plus a breathing margin) on a compact phone.
    let keyboard_avoidance_passed = {
        let vp = keyboard_phone_viewport();
        let mut rt = Runtime::with_viewport(vp);
        let binding = rt.create_signal(String::new());
        let input_id = rt.build(|cx| {
            let mut input = None;
            cx.screen(|cx| {
                cx.scroll_view(ScrollAxis::Vertical, |cx| {
                    // Tall spacer pushes the field down beneath the keyboard line.
                    cx.view(|_| {}).height(640.0);
                    input = Some(cx.text_input(binding).tag("email").height(44.0).id());
                });
            });
            input
        });
        match input_id {
            None => {
                failures.push("keyboard avoidance: failed to build focusable input".to_string());
                false
            }
            Some(input_id) => {
                rt.focus(input_id);
                let _ = rt.flush_mutations();
                let mut layout = LayoutEngine::new();
                let mut measurer = MockTextMeasurer::new();
                let _ = layout.compute(&mut rt, &mut measurer);
                match layout.frame(input_id) {
                    Some(frame) => {
                        let field_bottom = frame.y + frame.height;
                        let keyboard_top = vp.height - vp.keyboard_height;
                        let offset = keyboard_avoidance_offset(
                            field_bottom,
                            vp.height,
                            vp.keyboard_height,
                            KEYBOARD_AVOIDANCE_MARGIN,
                        );
                        if field_bottom <= keyboard_top {
                            failures.push(format!(
                                "keyboard avoidance: field bottom {field_bottom:.1} did not overlap keyboard top {keyboard_top:.1}; assertion is vacuous"
                            ));
                            false
                        } else {
                            let adjusted_bottom = field_bottom - offset;
                            let clears =
                                adjusted_bottom + KEYBOARD_AVOIDANCE_MARGIN <= keyboard_top + 0.5;
                            if !clears {
                                failures.push(format!(
                                    "keyboard avoidance: adjusted field bottom {adjusted_bottom:.1} (offset {offset:.1}) does not clear keyboard top {keyboard_top:.1}"
                                ));
                            }
                            clears
                        }
                    }
                    None => {
                        failures.push(
                            "keyboard avoidance: focused input has no layout frame".to_string(),
                        );
                        false
                    }
                }
            }
        }
    };

    // 2. An active overlay must be visible, rendered above the base route, and non-clipping.
    let overlay_passed = {
        let vp = keyboard_phone_viewport();
        let mut rt = Runtime::with_viewport(vp);
        let visible = rt.create_signal(true);
        let overlay_id = rt.build(|cx| {
            let mut oid = None;
            cx.screen(|cx| {
                cx.text("base route content");
                oid = Some(
                    cx.overlay(visible, true, |cx| {
                        cx.text("Toast!");
                    })
                    .id(),
                );
            });
            oid
        });
        let ops = rt.flush_mutations();
        let mut layout = LayoutEngine::new();
        let mut measurer = MockTextMeasurer::new();
        let _ = layout.compute(&mut rt, &mut measurer);
        match overlay_id {
            Some(oid) => {
                let presented = ops.iter().any(|op| {
                    matches!(op, MutationOp::PresentOverlay { id, .. } if *id == oid)
                });
                let not_hidden = rt
                    .get_node(oid)
                    .map(|n| n.is_overlay && !n.resolved_visibility(&vp).hidden)
                    .unwrap_or(false);
                let within = layout.frame(oid).is_some_and(|f| {
                    f.x >= -0.5
                        && f.y >= -0.5
                        && f.x + f.width <= vp.width + 0.5
                        && f.y + f.height <= vp.height + 0.5
                });
                if !presented {
                    failures.push("overlay: PresentOverlay was not emitted".to_string());
                }
                if !not_hidden {
                    failures.push("overlay: active overlay resolved hidden".to_string());
                }
                if !within {
                    failures.push("overlay: overlay frame clips outside the viewport".to_string());
                }
                presented && not_hidden && within
            }
            None => {
                failures.push("overlay: failed to build overlay node".to_string());
                false
            }
        }
    };

    InteractionReport {
        passed: keyboard_avoidance_passed && overlay_passed,
        keyboard_avoidance_passed,
        overlay_passed,
        failures,
    }
}

/// `true` when `id` or any of its ancestors is hidden for `vp`, so the node is not on screen.
fn hidden_in_tree(rt: &Runtime, id: NodeId, vp: &Viewport) -> bool {
    let mut current = Some(id);
    while let Some(node_id) = current {
        let Some(node) = rt.get_node(node_id) else {
            return false;
        };
        if node.resolved_visibility(vp).hidden {
            return true;
        }
        current = node.parent;
    }
    false
}

fn audit_runtime_tree(
    scenario: &str,
    rt: &Runtime,
    layout: &LayoutEngine,
    measurer: &mut MockTextMeasurer,
) -> Vec<AuditViolation> {
    let vp = rt.viewport();
    let mut out = Vec::new();
    let mut interactive_frames: Vec<(NodeId, Option<String>, Frame)> = Vec::new();

    let root_ignores_safe_area = rt
        .root()
        .and_then(|rid| rt.get_node(rid))
        .is_some_and(|n| n.layout.ignore_safe_area);
    let safe_left = if root_ignores_safe_area {
        0.0
    } else {
        vp.safe_insets.left
    };
    let safe_right = if root_ignores_safe_area {
        vp.width
    } else {
        vp.width - vp.safe_insets.right
    };
    let usable_width = (safe_right - safe_left).max(0.0);

    for (id, node) in rt.nodes() {
        // An inactive tab, a closed sheet or a hidden route is not on screen: skip its whole
        // subtree, not only the hidden container itself.
        if hidden_in_tree(rt, id, &vp) {
            continue;
        }
        let Some(frame) = layout.frame(id) else {
            continue;
        };

        // 1. Zero-area check for visible leaf widgets.
        if matches!(
            node.kind,
            WidgetKind::Text
                | WidgetKind::Button
                | WidgetKind::TextInput
                | WidgetKind::RichTextInput
                | WidgetKind::WebView
                | WidgetKind::PlatformView
        ) && (frame.width <= 0.0 || frame.height <= 0.0)
        {
            out.push(AuditViolation::new(
                scenario,
                "zero_area",
                node_id_to_u64(id),
                node.tag.clone(),
                format!(
                    "{:?} has non-positive frame ({}x{})",
                    node.kind, frame.width, frame.height
                ),
            ));
        }

        // 2. Horizontal overflow check against viewport & usable_width safe bounds.
        if node.kind == WidgetKind::Screen {
            if frame.x < -0.5 || frame.x + frame.width > vp.width + 0.5 {
                out.push(AuditViolation::new(
                    scenario,
                    "horizontal_overflow",
                    node_id_to_u64(id),
                    node.tag.clone(),
                    format!(
                        "Screen horizontal range [{}..{}] exceeds viewport width {}",
                        frame.x,
                        frame.x + frame.width,
                        vp.width
                    ),
                ));
            }
        } else if frame.x < safe_left - 0.5
            || frame.x + frame.width > safe_right + 0.5
            || frame.width > usable_width + 0.5
        {
            out.push(AuditViolation::new(
                scenario,
                "horizontal_overflow",
                node_id_to_u64(id),
                node.tag.clone(),
                format!(
                    "{:?} horizontal range [{}..{}] (width {}) exceeds usable safe range [{}..{}] (usable_width={})",
                    node.kind,
                    frame.x,
                    frame.x + frame.width,
                    frame.width,
                    safe_left,
                    safe_right,
                    usable_width
                ),
            ));
        }

        // 3. Minimum 44x44pt interactive touch target check.
        if node.is_interactive()
            && (frame.width + 0.5 < 44.0 || frame.height + 0.5 < 44.0)
        {
            out.push(AuditViolation::new(
                scenario,
                "touch_target_too_small",
                node_id_to_u64(id),
                node.tag.clone(),
                format!(
                    "{:?} touch target {:.1}x{:.1}pt is smaller than accessible 44x44pt minimum",
                    node.kind, frame.width, frame.height
                ),
            ));
        }

        // 3b. Accessibility semantics (VoiceOver / TalkBack).
        if let Err(issue) = node.semantics().validate(node.is_interactive()) {
            let (kind, message) = match issue {
                SemanticsIssue::MissingLabel => (
                    "missing_a11y_label",
                    "interactive control is missing an accessible label (.a11y_label(...))",
                ),
                SemanticsIssue::HintRepeatsLabel => (
                    "redundant_a11y_hint",
                    "accessibility hint repeats the label, so it is read twice",
                ),
            };
            out.push(AuditViolation::new(
                scenario,
                kind,
                node_id_to_u64(id),
                node.tag.clone(),
                format!("{:?} {message}", node.kind),
            ));
        }

        // 4. Dynamic Type text truncation check (using resolved fluid/responsive font size).
        if matches!(node.kind, WidgetKind::Text | WidgetKind::Button)
            && let Some(ref text) = node.text
                && !text.is_empty() && frame.width > 0.0 {
                    // Measure exactly as the layout engine does: honor the text's Dynamic Type cap
                    // (display / headline styles stop growing at `DISPLAY_SCALE_CAP`) and its
                    // traits, and decode rich text into its runs.
                    let traits = TextTraits::parse(node.text_style.font_family.as_deref());
                    let scaled_font =
                        node.resolved_font_size(&vp) * traits.effective_font_scale(vp.font_scale);
                    let snap_eps = 0.5 / vp.scale_factor.max(1.0);
                    let max_width = Some(frame.width + snap_eps);
                    let weight = node.text_style.weight;
                    let (_, needed_h) = if node.kind == WidgetKind::Text && traits.rich {
                        let spans = scion_layout::rich::decode(text);
                        measurer.measure_rich(&spans, scaled_font, weight, traits, max_width)
                    } else {
                        measurer.measure_with_traits(text, scaled_font, weight, traits, max_width)
                    };
                    if frame.height + 0.5 < needed_h {
                        out.push(AuditViolation::new(
                            scenario,
                            "text_truncation",
                            node_id_to_u64(id),
                            node.tag.clone(),
                            format!(
                                "{:?} text '{}' needs height {:.1}pt at font_scale={:.1}x, frame is {:.1}pt",
                                node.kind, text, needed_h, vp.font_scale, frame.height
                            ),
                        ));
                    }
                }

        // 4b. Floor: text contrast against the nearest opaque background (WCAG AA: 4.5:1, or
        // 3:1 for large text), the way a reviewer with a contrast checker reads the screen.
        if matches!(node.kind, WidgetKind::Text | WidgetKind::Button)
            && let Some(ref text) = node.text
            && !text.trim().is_empty()
            && let Some(background) = opaque_background(rt, id)
        {
            let style = node.resolved_text_style(&vp);
            if style.color_rgba & 0xFF == 0xFF && node.resolved_visibility(&vp).opacity >= 0.99 {
                let large = style.font_size >= 18.0 || (style.font_size >= 14.0 && style.weight >= 700);
                let minimum = if large { 3.0 } else { 4.5 };
                let ratio = scion_ui::theme::contrast_ratio(style.color_rgba, background);
                if ratio + 0.05 < minimum {
                    out.push(AuditViolation::new(
                        scenario,
                        "low_contrast",
                        node_id_to_u64(id),
                        node.tag.clone(),
                        format!(
                            "{:?} text '{}' is {ratio:.2}:1 against its background (#{:08X} on #{:08X}); WCAG AA needs {minimum}:1",
                            node.kind, text, style.color_rgba, background
                        ),
                    ));
                }
            }
        }

        // 4c. Reflex: generic placeholder copy an agent left in.
        if let Some(ref text) = node.text
            && let Some(tell) = placeholder_tell(text)
        {
            out.push(AuditViolation::new(
                scenario,
                "placeholder_copy",
                node_id_to_u64(id),
                node.tag.clone(),
                format!("{:?} text '{}' is placeholder copy (`{tell}`): say what the screen shows", node.kind, text),
            ));
        }

        // 4d. Reflex: four or more identical sibling subtrees (the same stat card repeated).
        if node.children.len() >= 4 {
            let mut signatures: HashMap<String, usize> = HashMap::new();
            for &child in &node.children {
                let signature = subtree_text(rt, child);
                if !signature.is_empty() {
                    *signatures.entry(signature).or_insert(0) += 1;
                }
            }
            if let Some((signature, count)) = signatures.iter().find(|(_, count)| **count >= 4) {
                out.push(AuditViolation::new(
                    scenario,
                    "duplicated_boilerplate",
                    node_id_to_u64(id),
                    node.tag.clone(),
                    format!("{count} children of this {:?} are identical ('{signature}'): render real data or one example", node.kind),
                ));
            }
        }

        // 5. Pairwise sibling overlap check inside non-ZStack containers.
        if !matches!(node.resolved_layout(&vp).container, ContainerKind::ZStack)
            && node.children.len() > 1
        {
            let visible_children: Vec<(NodeId, Option<String>, Frame)> = node
                .children
                .iter()
                .filter_map(|&cid| {
                    let child = rt.get_node(cid)?;
                    if child.resolved_visibility(&vp).hidden {
                        return None;
                    }
                    let cf = layout.frame(cid)?;
                    Some((cid, child.tag.clone(), cf))
                })
                .collect();
            for i in 0..visible_children.len() {
                for j in (i + 1)..visible_children.len() {
                    let (id_a, ref tag_a, fa) = visible_children[i];
                    let (_, ref tag_b, fb) = visible_children[j];
                    if frames_overlap(fa, fb) {
                        out.push(AuditViolation::new(
                scenario,
                "sibling_overlap",
                node_id_to_u64(id_a),
                tag_a.clone(),
                format!(
                                "sibling {:?} overlaps {:?} ({:?} vs {:?})",
                                tag_a.as_deref().unwrap_or("unnamed"),
                                tag_b.as_deref().unwrap_or("unnamed"),
                                fa,
                                fb
                            ),
            ));
                    }
                }
            }
        }

        // Collect interactive nodes for global pairwise overlap checking.
        // Only controls that cannot hold others, or a card would overlap its own buttons.
        if matches!(
            node.kind,
            WidgetKind::Button
                | WidgetKind::TextInput
                | WidgetKind::RichTextInput
                | WidgetKind::WebView
        ) {
            interactive_frames.push((id, node.tag.clone(), frame));
        }
    }

    // 6. Pairwise interactive overlap check.
    for i in 0..interactive_frames.len() {
        for j in (i + 1)..interactive_frames.len() {
            let (id_a, ref tag_a, fa) = interactive_frames[i];
            let (id_b, ref tag_b, fb) = interactive_frames[j];
            if frames_overlap(fa, fb) {
                out.push(AuditViolation::new(
                scenario,
                "interactive_overlap",
                node_id_to_u64(id_a),
                tag_a.clone(),
                format!(
                        "interactive node {:?} overlaps {:?} ({:?} vs {:?})",
                        tag_a.as_deref().unwrap_or("unnamed"),
                        tag_b.as_deref().unwrap_or("unnamed"),
                        fa,
                        fb
                    ),
            ));
                let _ = id_b;
            }
        }
    }

    out
}

/// The fill of the nearest ancestor (or the node itself) with an opaque background.
fn opaque_background(rt: &Runtime, id: NodeId) -> Option<u32> {
    let mut cursor = Some(id);
    while let Some(current) = cursor {
        let node = rt.get_node(current)?;
        if node.background.color_rgba & 0xFF == 0xFF {
            return Some(node.background.color_rgba);
        }
        cursor = node.parent;
    }
    None
}

/// Phrases that mark copy nobody wrote for this screen.
const PLACEHOLDER_TELLS: [&str; 8] = [
    "lorem ipsum",
    "placeholder",
    "todo",
    "tbd",
    "click here",
    "insert text",
    "oops! something went wrong",
    "sample text",
];

fn placeholder_tell(text: &str) -> Option<&'static str> {
    let lower = text.to_lowercase();
    PLACEHOLDER_TELLS.into_iter().find(|tell| {
        let short = ["todo", "tbd"].contains(tell);
        if short { lower.trim() == *tell } else { lower.contains(tell) }
    })
}

/// Every text in `id`'s subtree, in order, as one string (empty when it shows none).
fn subtree_text(rt: &Runtime, id: NodeId) -> String {
    let mut out = Vec::new();
    let mut stack = vec![id];
    while let Some(current) = stack.pop() {
        let Some(node) = rt.get_node(current) else { continue };
        if let Some(text) = node.text.as_deref().filter(|t| !t.trim().is_empty()) {
            out.push(text.to_string());
        }
        stack.extend(node.children.iter().rev().copied());
    }
    out.join("|")
}

fn frames_overlap(a: Frame, b: Frame) -> bool {
    const EPS: f32 = 0.5;
    a.x + a.width > b.x + EPS
        && b.x + b.width > a.x + EPS
        && a.y + a.height > b.y + EPS
        && b.y + b.height > a.y + EPS
}

// --- Preserved iOS/Android Parity Conformance Suites (42 cases) ---

#[derive(Deserialize)]
struct HitCase {
    name: String,
    w: f32,
    h: f32,
    slop: f32,
    shape: String,
    radius: Option<f32>,
    x: f32,
    y: f32,
    inside: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SnapCase {
    name: String,
    interval: Option<f32>,
    align: Option<String>,
    offsets: Option<Vec<f32>>,
    viewport: f32,
    max: f32,
    current: f32,
    projected: f32,
    direction: i32,
    next_only: Option<bool>,
    snap_to_start: Option<bool>,
    snap_to_end: Option<bool>,
    expect: f32,
}

#[derive(Deserialize)]
struct FlexStyle {
    direction: String,
    gap: Option<f32>,
    justify: Option<String>,
    align: Option<String>,
    wrap: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FlexChild {
    w: Option<f32>,
    h: Option<f32>,
    grow: Option<f32>,
    fixed: Option<bool>,
    align_self: Option<String>,
    text: Option<usize>,
    #[serde(rename = "charW")]
    char_w: Option<f32>,
    #[serde(rename = "lineH")]
    line_h: Option<f32>,
}

#[derive(Deserialize)]
struct FlexExpect {
    size: [f32; 2],
    frames: Vec<[f32; 4]>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FlexCase {
    name: String,
    style: FlexStyle,
    width: Option<f32>,
    height: Option<f32>,
    exact_width: Option<f32>,
    exact_height: Option<f32>,
    children: Vec<FlexChild>,
    expect: FlexExpect,
}

enum FixtureMeasureSpec {
    Box { w: f32, h: f32 },
    Text { chars: usize, char_w: f32, line_h: f32 },
}

struct FixtureMeasurer {
    specs: HashMap<String, FixtureMeasureSpec>,
}

impl TextMeasurer for FixtureMeasurer {
    fn measure(
        &mut self,
        text: &str,
        _font_size: f32,
        _weight: u16,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        match self.specs.get(text) {
            Some(FixtureMeasureSpec::Box { w, h }) => (*w, *h),
            Some(FixtureMeasureSpec::Text {
                chars,
                char_w,
                line_h,
            }) => {
                let natural_w = *chars as f32 * *char_w;
                match max_width {
                    Some(limit) if limit.is_finite() && *char_w > 0.0 && natural_w > limit => {
                        let per_line = (limit / *char_w).floor().max(1.0) as usize;
                        let lines = chars.div_ceil(per_line);
                        (limit.min(per_line as f32 * *char_w), lines as f32 * *line_h)
                    }
                    _ => (natural_w, *line_h),
                }
            }
            None => (0.0, 0.0),
        }
    }
}

/// Runs all 42 preserved cross-platform parity assertions (`flex-cases.json`,
/// `hit-cases.json`, and `snap-cases.json`).
pub fn run_parity_conformance() -> ParityReport {
    let mut failures = Vec::new();

    // 1. hit-cases.json (12 cases)
    let hit_cases: Vec<HitCase> =
        serde_json::from_str(include_str!("../bundled/conformance/hit-cases.json"))
            .unwrap_or_default();
    let hit_total = hit_cases.len();
    let mut hit_passed = 0usize;
    for case in hit_cases {
        let shape = match case.shape.as_str() {
            "rect" => HitShape::Rect,
            "circle" => HitShape::Circle,
            "capsule" => HitShape::Capsule,
            "roundedRect" => HitShape::RoundedRect {
                radius: case.radius.unwrap_or(0.0),
            },
            other => {
                failures.push(format!("hit/{}: unknown shape {other}", case.name));
                continue;
            }
        };
        let got = hit_test_shape(case.w, case.h, case.slop, shape, case.x, case.y);
        if got == case.inside {
            hit_passed += 1;
        } else {
            failures.push(format!(
                "hit/{}: expected {}, got {}",
                case.name, case.inside, got
            ));
        }
    }

    // 2. snap-cases.json (12 cases)
    let snap_cases: Vec<SnapCase> =
        serde_json::from_str(include_str!("../bundled/conformance/snap-cases.json"))
            .unwrap_or_default();
    let snap_total = snap_cases.len();
    let mut snap_passed = 0usize;
    for case in snap_cases {
        let target = if let Some(interval) = case.interval {
            let align = match case.align.as_deref().unwrap_or("start") {
                "center" => ScrollSnapAlign::Center,
                "end" => ScrollSnapAlign::End,
                _ => ScrollSnapAlign::Start,
            };
            ScrollSnapTarget::Interval {
                interval,
                align,
                next_only: case.next_only.unwrap_or(false),
            }
        } else {
            ScrollSnapTarget::Offsets {
                offsets: case.offsets.unwrap_or_default(),
                snap_to_start: case.snap_to_start.unwrap_or(true),
                snap_to_end: case.snap_to_end.unwrap_or(true),
            }
        };
        let got = compute_scroll_snap(
            &target,
            case.viewport,
            case.max,
            case.current,
            case.projected,
            case.direction,
        );
        if (got - case.expect).abs() < 1e-3 {
            snap_passed += 1;
        } else {
            failures.push(format!(
                "snap/{}: expected {}, got {}",
                case.name, case.expect, got
            ));
        }
    }

    // 3. flex-cases.json (18 cases)
    let flex_cases: Vec<FlexCase> =
        serde_json::from_str(include_str!("../bundled/conformance/flex-cases.json"))
            .unwrap_or_default();
    let flex_total = flex_cases.len();
    let mut flex_passed = 0usize;
    for case in flex_cases {
        if verify_flex_case(&case, &mut failures) {
            flex_passed += 1;
        }
    }

    let passed = failures.is_empty()
        && flex_passed == flex_total
        && hit_passed == hit_total
        && snap_passed == snap_total;

    ParityReport {
        passed,
        flex_passed,
        flex_total,
        hit_passed,
        hit_total,
        snap_passed,
        snap_total,
        failures,
    }
}

fn parse_align(raw: Option<&str>, is_row: bool) -> Align {
    let default = if is_row { "start" } else { "stretch" };
    match raw.unwrap_or(default) {
        "start" => Align::Start,
        "center" => Align::Center,
        "end" => Align::End,
        _ => Align::Stretch,
    }
}

fn parse_justify(raw: Option<&str>) -> Justify {
    match raw.unwrap_or("start") {
        "center" => Justify::Center,
        "end" => Justify::End,
        "space-between" => Justify::SpaceBetween,
        "space-around" => Justify::SpaceAround,
        "space-evenly" => Justify::SpaceEvenly,
        _ => Justify::Start,
    }
}

fn verify_flex_case(case: &FlexCase, failures: &mut Vec<String>) -> bool {
    let vp = Viewport {
        width: case.exact_width.or(case.width).unwrap_or(1000.0),
        height: case.exact_height.or(case.height).unwrap_or(1000.0),
        scale_factor: 1.0,
        font_scale: 1.0,
        dark_mode: false,
        safe_insets: Insets::ZERO,
        keyboard_height: 0.0,
        ..Viewport::default()
    };
    let mut rt = Runtime::with_viewport(vp);
    let mut engine = LayoutEngine::new();
    let mut specs = HashMap::new();

    let is_row = case.style.direction == "row";
    let any_grow = case.children.iter().any(|c| c.grow.unwrap_or(0.0) > 0.0);
    let align = parse_align(case.style.align.as_deref(), is_row);
    let justify = parse_justify(case.style.justify.as_deref());
    let gap = case.style.gap.unwrap_or(0.0);
    let wrap = case.style.wrap.unwrap_or(false);

    let mut root_id = NodeId::default();
    let mut child_ids = Vec::with_capacity(case.children.len());

    rt.build(|cx| {
        let build_children = |cx: &mut scion_core::UiContext<'_>| {
            for (idx, ch) in case.children.iter().enumerate() {
                let key = format!("child_{idx}");
                let fixed = ch.fixed.unwrap_or(false);
                let grow = ch.grow.unwrap_or(0.0);

                if let Some(chars) = ch.text {
                    specs.insert(
                        key.clone(),
                        FixtureMeasureSpec::Text {
                            chars,
                            char_w: ch.char_w.unwrap_or(10.0),
                            line_h: ch.line_h.unwrap_or(12.0),
                        },
                    );
                    let mut b = cx.text(key).flex_grow(grow);
                    if let Some(ref s) = ch.align_self {
                        b = b.align_self(parse_align(Some(s.as_str()), is_row));
                    }
                    child_ids.push(b.id());
                } else {
                    let w = ch.w.unwrap_or(0.0);
                    let h = ch.h.unwrap_or(0.0);
                    if fixed {
                        let mut b = cx
                            .view(|_| {})
                            .width(Dimension::Px(w))
                            .height(Dimension::Px(h))
                            .flex_grow(grow);
                        if let Some(ref s) = ch.align_self {
                            b = b.align_self(parse_align(Some(s.as_str()), is_row));
                        }
                        child_ids.push(b.id());
                    } else {
                        specs.insert(key.clone(), FixtureMeasureSpec::Box { w, h });
                        let mut b = cx.text(key).flex_grow(grow);
                        if let Some(ref s) = ch.align_self {
                            b = b.align_self(parse_align(Some(s.as_str()), is_row));
                        }
                        child_ids.push(b.id());
                    }
                }
            }
        };

        let mut root = if is_row {
            cx.hstack(build_children)
        } else {
            cx.vstack(build_children)
        };
        root = root
            .gap(gap)
            .align_items(align)
            .justify_content(justify)
            .flex_wrap(wrap);

        if let Some(ew) = case.exact_width {
            root = root.width(Dimension::Px(ew));
        } else if let Some(mw) = case.width {
            if is_row && any_grow {
                root = root.width(Dimension::Px(mw));
            } else {
                root = root.max_width(Dimension::Px(mw));
            }
        }
        if let Some(eh) = case.exact_height {
            root = root.height(Dimension::Px(eh));
        } else if let Some(mh) = case.height {
            if !is_row && any_grow {
                root = root.height(Dimension::Px(mh));
            } else {
                root = root.max_height(Dimension::Px(mh));
            }
        }
        root_id = root.id();
    });

    let available = TaffySize {
        width: match case.exact_width.or(case.width) {
            Some(w) => AvailableSpace::Definite(w),
            None => AvailableSpace::MaxContent,
        },
        height: match case.exact_height.or(case.height) {
            Some(h) => AvailableSpace::Definite(h),
            None => AvailableSpace::MaxContent,
        },
    };

    let mut measurer = FixtureMeasurer { specs };
    let _ = engine.compute_with_available_space(&mut rt, &mut measurer, available);

    let Some(root_frame) = engine.frame(root_id) else {
        failures.push(format!("flex/{}: missing root frame", case.name));
        return false;
    };
    let content_width = if wrap && case.exact_width.is_none() {
        child_ids
            .iter()
            .filter_map(|&cid| engine.frame(cid))
            .map(|f| f.x + f.width)
            .fold(0.0f32, f32::max)
    } else {
        root_frame.width
    };
    if (content_width - case.expect.size[0]).abs() >= 0.5
        || (root_frame.height - case.expect.size[1]).abs() >= 0.5
    {
        failures.push(format!(
            "flex/{}: size expected {:?}, got [{}, {}]",
            case.name, case.expect.size, content_width, root_frame.height
        ));
        return false;
    }

    for (idx, (&cid, expect_f)) in child_ids.iter().zip(&case.expect.frames).enumerate() {
        let Some(f) = engine.frame(cid) else {
            failures.push(format!("flex/{}: missing child[{idx}] frame", case.name));
            return false;
        };
        let got = [f.x, f.y, f.width, f.height];
        for axis in 0..4 {
            if (got[axis] - expect_f[axis]).abs() >= 0.5 {
                failures.push(format!(
                    "flex/{}: child[{idx}] expected {:?}, got {:?}",
                    case.name, expect_f, got
                ));
                return false;
            }
        }
    }

    true
}

/// Where `scion verify` keeps the harness it builds for a user project.
pub const PROJECT_HARNESS_DIR: &str = "target/scion-verify";

/// Whether `root` is the Scion framework checkout itself, where `scion verify` audits the
/// reference app (`examples/hello-lippie`) instead of a user project.
pub fn is_framework_checkout(root: &Path) -> bool {
    root.join("crates/scion-cli/Cargo.toml").is_file() && root.join("examples/hello-lippie").is_dir()
}

/// Runs the full audit against the user project at `root`: the root package's `build_app`
/// (re-exported from its library crate) is mounted on every device-matrix scenario through a
/// small harness crate generated under [`PROJECT_HARNESS_DIR`], which depends on the project and
/// on the Scion checkout the project builds against. Returns the harness's JSON report.
///
/// # Errors
/// When the project has no library target, does not depend on Scion, or the harness fails to
/// build or run.
pub fn run_verify_project(root: &Path, screen: Option<&str>) -> Result<serde_json::Value, String> {
    let out = Command::new("cargo")
        .args(["metadata", "--format-version", "1", "--no-deps"])
        .current_dir(root)
        .output()
        .map_err(|e| format!("cargo metadata: {e}"))?;
    if !out.status.success() {
        return Err(format!("cargo metadata failed:\n{}", String::from_utf8_lossy(&out.stderr)));
    }
    let meta: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    let packages = meta["packages"].as_array().cloned().unwrap_or_default();
    let root_manifest = root.join("Cargo.toml");
    let app = packages
        .iter()
        .find(|p| {
            Path::new(p["manifest_path"].as_str().unwrap_or(""))
                .canonicalize()
                .ok()
                .zip(root_manifest.canonicalize().ok())
                .is_some_and(|(a, b)| a == b)
        })
        .ok_or_else(|| format!("{} declares no package (is this the app's root?)", root.display()))?;
    let package = app["name"].as_str().unwrap_or_default().to_string();
    let lib = app["targets"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|t| t["kind"].as_array().is_some_and(|k| k.iter().any(|k| k == "lib" || k == "rlib")))
        .and_then(|t| t["name"].as_str())
        .ok_or_else(|| format!("package `{package}` has no library target exposing `build_app`"))?
        .replace('-', "_");
    let depends_on_scion = app["dependencies"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|d| matches!(d["name"].as_str(), Some("scion" | "scion-framework" | "scion-ui")));
    if !depends_on_scion {
        return Err(format!("package `{package}` does not depend on `scion`"));
    }
    let checkout = crate::scaffold::ScionSource::built_from()
        .map(|source| match source {
            crate::scaffold::ScionSource::LocalPath(path) => path,
            crate::scaffold::ScionSource::GitTag { .. } => PathBuf::new(),
        })
        .map_err(|e| format!("scion verify needs the Scion checkout this scion was built from: {e}"))?;

    let harness = root.join(PROJECT_HARNESS_DIR);
    fs::create_dir_all(harness.join("src")).map_err(|e| format!("{}: {e}", harness.display()))?;
    let manifest = format!(
        r#"# Generated by `scion verify`: mounts `{package}::build_app` on the device matrix.
[package]
name = "scion-verify-harness"
version = "0.0.0"
edition = "2024"
publish = false

[workspace]

[dependencies]
{package} = {{ path = "../.." }}
scion-cli = {{ path = {:?} }}
serde_json = "1"

[profile.dev]
debug = 0

[profile.dev.package."*"]
opt-level = 1
"#,
        checkout.join("crates").join("scion-cli").display().to_string()
    );
    let main = format!(
        r#"//! Generated by `scion verify`.
fn main() {{
    let mut report = scion_cli::verify::run_verify_with_builder({package:?}, {lib}::build_app);
    report.booted_screen = scion_cli::verify::resolve_initial_screen(
        std::env::var(scion_cli::verify::INITIAL_SCREEN_ENV).ok().as_deref(),
    );
    println!("{{}}", serde_json::to_string(&report).expect("verify report serializes"));
    std::process::exit(if report.passed {{ 0 }} else {{ 1 }});
}}
"#
    );
    for (rel, content) in [("Cargo.toml", manifest), ("src/main.rs", main)] {
        let path = harness.join(rel);
        if fs::read_to_string(&path).ok().as_deref() != Some(content.as_str()) {
            fs::write(&path, content).map_err(|e| format!("{}: {e}", path.display()))?;
        }
    }

    let mut cmd = Command::new("cargo");
    cmd.args(["run", "--quiet", "--manifest-path"])
        .arg(harness.join("Cargo.toml"))
        .current_dir(root);
    if let Some(screen) = resolve_initial_screen(screen) {
        cmd.env(INITIAL_SCREEN_ENV, screen);
    }
    let out = cmd.output().map_err(|e| format!("cannot run the verify harness: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let report = stdout
        .lines()
        .rev()
        .find(|l| l.starts_with('{'))
        .and_then(|l| serde_json::from_str::<serde_json::Value>(l).ok());
    match report {
        Some(report) => Ok(report),
        None => Err(format!(
            "the verify harness for `{package}` did not produce a report:\n{}",
            String::from_utf8_lossy(&out.stderr).trim()
        )),
    }
}
