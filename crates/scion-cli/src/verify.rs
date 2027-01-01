//! `scion verify` — Autonomous multi-viewport, light/dark, Dynamic Type (`font_scale = 1.5`),
//! overlap/truncation, and iOS/Android parity conformance audit engine.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub mod native;
mod routes;

pub(crate) use routes::name_of;
pub use routes::{LinkReport, OpenedBy, RouteCoverage, RouteReport, VerifyScope};

use scion_core::{
    Align, ContainerKind, Dimension, FRAME_BUDGET_P99_MS, Frame, Insets, Justify,
    KEYBOARD_AVOIDANCE_MARGIN, LayoutDirection, LifecycleEvent, MutationOp, NodeId, Orientation, Runtime,
    ScrollAxis, SemanticsIssue, SizeClass,
    SizeTier, Transform, UiNode, Viewport, WidgetKind, keyboard_avoidance_offset, node_id_to_u64,
};
use scion_layout::{
    AvailableSpace, HitShape, LayoutEngine, MockTextMeasurer, ScrollSnapAlign, ScrollSnapTarget,
    TaffySize, TextMeasurer, TextTraits, breaks_nowhere, compute_scroll_snap, hit_test_shape, is_value,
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
    /// AI-slop tells: cramped tap targets, broken words, generic placeholder copy, duplicated boilerplate.
    /// Blocks unless the node carries a `justify:<reason>` tag.
    Reflex,
    /// Craft polish (a hint that repeats its label). Reported, never blocks.
    Finish,
}

/// One table of what an audit can find, so that a kind without a tier, a name or a place in
/// [`ViolationKind::ALL`] does not compile.
macro_rules! violation_kinds {
    ($($(#[$doc:meta])* $variant:ident = $name:literal, $tier:ident;)*) => {
        /// What `scion verify` can find.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum ViolationKind {
            $($(#[$doc])* $variant,)*
        }

        impl ViolationKind {
            /// Every kind there is.
            pub const ALL: &'static [Self] = &[$(Self::$variant),*];

            /// Its name in a report.
            #[must_use]
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)*
                }
            }

            /// The gate tier it belongs to.
            #[must_use]
            pub const fn tier(self) -> Tier {
                match self {
                    $(Self::$variant => Tier::$tier,)*
                }
            }
        }
    };
}

violation_kinds! {
    /// A text or a control with no area. An empty text is one too, unless [`Self::EmptyByDesign`].
    ZeroArea = "zero_area", Floor;
    /// A text that is empty and says that it is meant to be: it is hidden from screen readers, or it carries
    /// a `justify:` tag. Reported and never blocking, so that a blank which only looks deliberate is seen.
    EmptyByDesign = "empty_by_design", Finish;
    /// Something reaches past the usable width.
    HorizontalOverflow = "horizontal_overflow", Floor;
    /// A control with less than 44x44pt to touch.
    TouchTargetTooSmall = "touch_target_too_small", Reflex;
    /// A control a screen reader cannot name.
    MissingA11yLabel = "missing_a11y_label", Floor;
    /// A hint that repeats the label.
    RedundantA11yHint = "redundant_a11y_hint", Finish;
    /// A text that needs more height than it has.
    TextTruncation = "text_truncation", Floor;
    /// An amount cut to fewer lines than it needs. A name with an ellipsis is still that name; "$2.…" is no amount.
    ValueCut = "value_cut", Floor;
    /// A word broken inside, on a screen that is wide enough for it.
    WordBroken = "word_broken", Reflex;
    /// A text too close to the colour behind it.
    LowContrast = "low_contrast", Floor;
    /// Copy nobody wrote for this screen.
    PlaceholderCopy = "placeholder_copy", Reflex;
    /// Four or more siblings that say the same.
    DuplicatedBoilerplate = "duplicated_boilerplate", Reflex;
    /// Siblings that lie on each other outside a `ZStack`.
    SiblingOverlap = "sibling_overlap", Floor;
    /// Controls that lie on each other.
    InteractiveOverlap = "interactive_overlap", Floor;
    /// A route was opened and the app shows another one.
    RouteNotShown = "route_not_shown", Floor;
    /// A route was opened and there is nothing to see on it.
    BlankScreen = "blank_screen", Floor;
    /// A URL that a route declares leads somewhere else.
    DeepLinkMisroutes = "deep_link_misroutes", Floor;
    /// A URL shows a screen behind the gate while the gate is closed.
    DeepLinkPassesGate = "deep_link_passes_gate", Floor;
    /// `--native`: a view is not where Rust put it.
    NativeFrameDiffers = "native_frame_differs", Floor;
    /// `--native`: a text or control reaches out of the window, and nothing there scrolls.
    OffScreen = "off_screen", Floor;
    /// `--native`: a touch in the middle of a control reaches something else.
    ControlCovered = "control_covered", Floor;
    /// `--native`: the icon of a system control lies on its label.
    IconOnLabel = "icon_on_label", Floor;
    /// `--native`: a picture is not the stored one.
    PictureChanged = "picture_changed", Floor;
    /// A release binary with an interpreter in it.
    ReleaseLinksInterpreter = "release_links_interpreter", Floor;
}

impl ViolationKind {
    /// The kind a report calls `name`.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|kind| kind.as_str() == name)
    }
}

impl std::fmt::Display for ViolationKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl Serialize for ViolationKind {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl PartialEq<str> for ViolationKind {
    fn eq(&self, name: &str) -> bool {
        self.as_str() == name
    }
}

impl PartialEq<&str> for ViolationKind {
    fn eq(&self, name: &&str) -> bool {
        self.as_str() == *name
    }
}

/// How a check ended. Only the first is a pass: the other five are different reasons not to have one, and
/// none may be reported as another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum VerifyOutcome {
    /// It ran, and what it checks holds.
    Passed,
    /// It ran, and what it checks does not hold.
    Failed,
    /// It cannot exist here.
    Unsupported,
    /// It could have run and did not.
    NotExecuted,
    /// Something it needs is missing.
    Blocked,
    /// It ran, and the result settles nothing.
    Inconclusive,
}

/// Tag prefix that justifies a node's Reflex findings (`.tag("justify:icon-only dense toolbar")`).
pub const JUSTIFY_TAG_PREFIX: &str = "justify:";

/// Individual layout/visual defect detected during `scion verify`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AuditViolation {
    /// Scenario name (e.g., `compact-375x812-light-1.5x`), after the route for one that was opened
    /// (`goal/1 on compact-375x812-light-1.5x`).
    pub scenario: String,
    /// The declared route it was found on. Left out for the launch screen of an app that has no router.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub route: Option<String>,
    /// Defect category.
    pub kind: ViolationKind,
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
    fn new(scenario: &str, kind: ViolationKind, node_id: u64, tag: Option<String>, message: String) -> Self {
        let tier = kind.tier();
        let justified = tier == Tier::Reflex
            && tag.as_deref().is_some_and(|t| t.starts_with(JUSTIFY_TAG_PREFIX));
        Self {
            scenario: scenario.to_string(),
            route: None,
            kind,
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
    /// Dynamic Type font scale multiplier (`1.0`, `1.5`, `2.0` or `53/17`).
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

/// What [`ParityReport`] and [`InteractionReport`] are about. Neither is given the app: they lay out scenes of
/// their own, so they come out the same for every app this `scion` verifies.
const ABOUT_SCION: &str = "scion itself, on built-in scenes: nothing in the app can change it";

/// Summary of the preserved iOS/Android parity conformance suites (`flex`, `hit`, `snap`).
#[derive(Clone, Debug, Serialize)]
pub struct ParityReport {
    /// What was tested, which is not the app.
    pub about: &'static str,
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
    /// What was tested, which is not the app.
    pub about: &'static str,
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
///
/// This is what Scion's own work in a frame *costs*, so the budget is on the CPU time of the thread.
/// It does not say whether a frame reaches the display in time. A device or emulator harness, which
/// does, must judge wall-clock time: a frame of 3 ms of CPU that took 20 ms was dropped.
#[derive(Clone, Debug, Serialize)]
pub struct PerfReport {
    /// `true` when the P99 frame-compute time is under [`FRAME_BUDGET_P99_MS`].
    pub passed: bool,
    /// The declared route that was measured: the slowest of those opened, when there are several.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub route: Option<String>,
    /// Number of simulated frames measured.
    pub frames: usize,
    /// Measured P99 per-frame compute time in milliseconds of CPU time (of wall-clock time where
    /// the platform has no such clock for a thread, as on Windows).
    pub p99_frame_ms: f64,
    /// The P99 budget in milliseconds.
    pub budget_ms: f64,
    /// Median wall-clock time of the same frames in milliseconds. Reported, never judged: far above
    /// the CPU time, it says that the machine was overloaded or throttled.
    pub wall_p50_ms: f64,
    /// P95 wall-clock time in milliseconds. Reported, never judged.
    pub wall_p95_ms: f64,
    /// P99 wall-clock time in milliseconds. Reported, never judged.
    pub wall_p99_ms: f64,
}

/// Complete structured JSON report emitted by `scion verify`.
#[derive(Clone, Debug, Serialize)]
pub struct VerifyReport {
    /// Overall pass/fail status: no blocking violation, every parity and interaction case passed, the frame
    /// budget held, and every route that was to be verified was. Which screens that is about is in
    /// [`Self::routes`].
    pub passed: bool,
    /// Why the report does not pass, when no violation says so.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Audited application name.
    pub app: String,
    /// Total viewport/theme/font-scale scenarios executed, over every screen.
    pub total_scenarios: usize,
    /// Blocking findings across all scenarios (floor, plus reflex without a justification).
    pub total_violations: usize,
    /// Findings per tier, including the justified and finish ones that do not block.
    pub tiers: TierSummary,
    /// Per-scenario pass/fail breakdown of the launch screen, or of the one `--screen` asked for. The other
    /// screens are in [`Self::routes`].
    pub scenarios: Vec<ScenarioReport>,
    /// Every finding, blocking or not (`tier` / `justified` say which).
    pub violations: Vec<AuditViolation>,
    /// What this audit did not look at in this app, so that no findings are not taken for no faults. Left
    /// out when there is nothing to say.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub not_judged: Vec<String>,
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
    /// Route asked for via `--screen <route>`. It records the **request** and nothing else. Whether the app
    /// showed it is in [`Self::routes`], where it is read from the tree the app mounted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requested_screen: Option<String>,
    /// Which screens of the app this report is about, and what became of each.
    pub routes: RouteCoverage,
}

/// Returns named viewport scenarios shared by native and interpreted verification.
///
/// 24 chosen ones and not every size, appearance and text size: each size is audited in light at 1.0x and in
/// dark at an enlarged size, the narrowest and the commonest at more, and the commonest also at the largest
/// text an iPhone has (3.1x) and from right to left. A colour does not depend on the text size, so one pass in
/// each appearance finds a bad one; the enlarged sizes are for the layout. What that misses is a fault at one
/// size in one appearance only, such as a layout an app builds for dark.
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
        // 4. 393×852 — iPhone Pro (Compact: light, dark, 1.5x, 2.0x, 3.1x, IME keyboard 336pt)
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
        // Dark at the default text size: how a great many people hold their phone.
        MatrixEntry {
            label: "pro-393x852",
            width: 393.0,
            height: 852.0,
            scale_factor: 3.0,
            safe_insets: Insets { top: 59.0, bottom: 34.0, left: 0.0, right: 0.0 },
            dark_mode: true,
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
        // The largest text an iPhone has: body text of 53 points, and 17 by default.
        MatrixEntry {
            label: "pro-393x852",
            width: 393.0,
            height: 852.0,
            scale_factor: 3.0,
            safe_insets: Insets { top: 59.0, bottom: 34.0, left: 0.0, right: 0.0 },
            dark_mode: false,
            font_scale: 53.0 / 17.0,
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
    let _lock = crate::build_lock::hold(workspace, Some(&target_dir), "scion verify (wasm guest)")?;
    let mut cargo = crate::lockfile::cargo();
    cargo
        .args(["build", "--release", "--target", TARGET, "-p", "hello-lippie-wasm", "--message-format=json"])
        .current_dir(workspace)
        .env("CARGO_TARGET_DIR", &target_dir);
    let output = crate::build_lock::output(&mut cargo)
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

/// One screen, audited over the device matrix.
#[derive(Clone, Debug, Default)]
pub(crate) struct ScreenAudit {
    scenarios: Vec<ScenarioReport>,
    violations: Vec<AuditViolation>,
    /// The routes whose screens were visible, for each scenario.
    shown: Vec<Vec<String>>,
    /// What was to be read on it in the first scenario.
    shows: String,
    /// Nodes inside sideways scrollers, whose width is not judged.
    in_sideways_scrollers: usize,
    /// Texts over something this cannot see through, whose contrast is not judged.
    on_unknown_background: usize,
    /// Texts with room and nothing in them, which do not say that they are meant to be empty.
    empty_with_room: usize,
}

impl ScreenAudit {
    /// The routes that were visible in every scenario, if they were the same.
    fn shown_everywhere(&self) -> Option<String> {
        let first = self.shown.first().filter(|shown| !shown.is_empty())?;
        self.shown.iter().all(|shown| shown == first).then(|| first.join(", "))
    }
}

/// Lays `rt` out as it is once it has come to rest: a screen that navigates while it is built is replaced in
/// the frame after.
fn lay_out(rt: &mut Runtime) -> (LayoutEngine, MockTextMeasurer) {
    const FRAMES: usize = 4;
    for _ in 0..FRAMES {
        if rt.flush_mutations().is_empty() {
            break;
        }
    }
    let mut layout = LayoutEngine::new();
    let mut measurer = MockTextMeasurer::new();
    let _ = layout.compute(rt, &mut measurer);
    (layout, measurer)
}

/// Builds a screen for every scenario of the device matrix and audits it. `route` is the name and the id of
/// the route it is to show; a scenario that shows another one is not audited, because what it would find is
/// not about this route.
fn audit_screen(build: &dyn Fn(&mut Runtime), route: Option<(&str, &str)>) -> ScreenAudit {
    let mut audit = ScreenAudit::default();
    for (scenario_name, vp) in device_matrix() {
        let mut rt = Runtime::with_viewport(vp);
        build(&mut rt);
        let (layout, mut measurer) = lay_out(&mut rt);
        // An app may set the viewport itself, as one with an appearance of its own does.
        let seen_at = rt.viewport();
        let shown = routes::shown_routes(&rt, &layout, &seen_at);
        let scenario = route.map_or_else(|| scenario_name.clone(), |(name, _)| format!("{name} on {scenario_name}"));

        let wrong_screen = route.is_some_and(|(_, id)| !shown.iter().any(|shown| shown == id));
        let mut found = Vec::new();
        if wrong_screen {
            if let Some((_, id)) = route.filter(|_| !shown.is_empty()) {
                let message = format!("`{id}` was opened and the app shows `{}`", shown.join(", "));
                found.push(AuditViolation::new(&scenario, ViolationKind::RouteNotShown, 0, None, message));
            }
        } else {
            for (id, node) in rt.nodes().filter(|(id, _)| !hidden_in_tree(&rt, *id, &seen_at)) {
                audit.in_sideways_scrollers += usize::from(scrolls_sideways(&rt, id));
                audit.on_unknown_background += usize::from(matches!(contrast_of(&rt, id, node, &seen_at), Some(None)));
                let has_room = layout.frame(id).is_some_and(|frame| frame.width > 0.0 && frame.height > 0.0);
                audit.empty_with_room += usize::from(is_empty_text(node) && has_room && !is_meant_to_be_empty(&rt, id, node));
            }
            found = audit_runtime_tree(&scenario, &rt, &layout, &mut measurer);
            let judged = route.map_or(shown.clone(), |(_, id)| vec![id.to_string()]);
            for id in judged {
                let shows = routes::what_shows(&rt, &layout, &seen_at, &id);
                if shows.is_empty() {
                    let message = format!("`{id}` is open and there is nothing on it: no text, picture or control");
                    found.push(AuditViolation::new(&scenario, ViolationKind::BlankScreen, 0, None, message));
                }
                if audit.scenarios.is_empty() {
                    audit.shows.push_str(&shows);
                }
            }
        }
        for violation in &mut found {
            violation.route = route.map(|(name, _)| name.to_string());
        }
        let violation_count = found.iter().filter(|v| v.blocks()).count();
        audit.violations.append(&mut found);
        audit.shown.push(shown);
        audit.scenarios.push(ScenarioReport {
            name: scenario,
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
            passed: violation_count == 0 && !wrong_screen,
            violation_count,
        });
    }
    audit
}

/// Runs the complete `scion verify` Universal Device Matrix audit against any `scion-core`
/// application builder:
/// - Universal Device Matrix (`320×568` Mini/Split View, `360×800` narrow Android, `375×667` SE,
///   `393×852` Pro + IME `336pt`, `430×932` Pro Max, `852×393` landscape with `59pt` side cutouts,
///   `673×841` unfolded foldable, `834×1194` & `1024×1366` tablets) across light/dark themes and
///   accessibility font scales (`1.0x`, `1.5x`, `2.0x`, and `3.1x` on the Pro)
/// - Explicit checks for zero-area leaves, horizontal overflow past `usable_width`, interactive
///   touch targets smaller than `44×44pt`, Dynamic Type text truncation, interactive overlap,
///   and non-`ZStack` sibling overlap
/// - All 42 preserved parity conformance assertions (`flex-cases.json`, `hit-cases.json`, `snap-cases.json`)
///
/// It does so for the launch screen and for every route the app declares
/// ([`Route::every_route`](scion_router::Route::every_route)); [`VerifyReport::routes`] says which those were.
pub fn run_verify_with_builder(
    app_name: &str,
    builder: impl Fn(&mut Runtime),
) -> VerifyReport {
    run_verify_scoped(app_name, builder, &VerifyScope::default(), None)
}

/// [`run_verify_with_builder`] for the screens in `scope`. `app_data` is a directory that the app keeps its data
/// in and that holds nothing else: it is **deleted** before each route, so that every screen is seen as it is
/// after a first launch.
pub fn run_verify_scoped(
    app_name: &str,
    builder: impl Fn(&mut Runtime),
    scope: &VerifyScope,
    app_data: Option<&Path>,
) -> VerifyReport {
    let subject = routes::Subject { build: &builder, app_data };
    subject.start_over();
    let mut launch = (!matches!(scope, VerifyScope::Screen(_))).then(|| audit_screen(&builder, None));
    let launch_perf = launch.is_some().then(|| run_frame_budget(&builder));
    let opened = routes::verify_routes(
        &subject,
        scope,
        launch.as_ref(),
        launch_perf.as_ref().map(|perf| perf.p99_frame_ms),
    );
    let coverage = opened.coverage;

    // A finding on the launch screen belongs to its route as well.
    let launched_on = launch.as_ref().and_then(ScreenAudit::shown_everywhere);
    let mut violations = Vec::new();
    let mut scenarios = Vec::new();
    let mut total_scenarios: usize = opened.audits.iter().map(|audit| audit.scenarios.len()).sum();
    let mut in_sideways_scrollers: usize = opened.audits.iter().map(|audit| audit.in_sideways_scrollers).sum();
    let mut on_unknown_background: usize = opened.audits.iter().map(|audit| audit.on_unknown_background).sum();
    let mut empty_with_room: usize = opened.audits.iter().map(|audit| audit.empty_with_room).sum();
    if let Some(launch) = &mut launch {
        for violation in &mut launch.violations {
            violation.route.clone_from(&launched_on);
        }
        violations.append(&mut launch.violations);
        scenarios.append(&mut launch.scenarios);
        total_scenarios += scenarios.len();
        in_sideways_scrollers += launch.in_sideways_scrollers;
        on_unknown_background += launch.on_unknown_background;
        empty_with_room += launch.empty_with_room;
    } else if let Some(asked) = opened.audits.first() {
        scenarios.extend(asked.scenarios.iter().cloned());
    }
    violations.extend(opened.violations);

    // Floor: a release binary built for this project must link no interpreter (App Store 2.5.2).
    let release_violation = |node: Option<String>, message: String| {
        AuditViolation::new("release-binary", ViolationKind::ReleaseLinksInterpreter, 0, node, message)
    };
    let audited = std::env::current_dir()
        .map_err(|e| format!("cannot tell which project this is: {e}"))
        .and_then(|root| crate::release_audit::audit_built_binaries(&root));
    match audited {
        Ok(binaries) => violations.extend(binaries.iter().flat_map(|binary| {
            binary.found.iter().map(|pattern| {
                release_violation(
                    Some(binary.record.path.clone()),
                    format!("release binary contains `{}`: {}", pattern.name, pattern.reason),
                )
            })
        })),
        Err(err) => violations.push(release_violation(None, err)),
    }

    let parity = run_parity_conformance();
    let interaction = run_interaction_conformance();
    // The slowest screen speaks for the app. Without one that was measured nothing held a budget.
    let perf = launch_perf
        .into_iter()
        .chain(opened.perf)
        .max_by(|a, b| a.p99_frame_ms.total_cmp(&b.p99_frame_ms))
        .unwrap_or_else(PerfReport::not_measured);
    let tiers = TierSummary::of(&violations);
    let total_violations = violations.iter().filter(|v| v.blocks()).count();
    let covered = coverage.satisfies(scope);
    let passed = total_violations == 0 && parity.passed && interaction.passed && perf.passed && covered;
    // A violation says what is wrong by itself.
    let error = (!covered && total_violations == 0).then(|| coverage.reason.clone()).flatten();

    // Who asked for one screen knows that the others were not looked at.
    let mut not_judged = if matches!(scope, VerifyScope::Screen(_)) { Vec::new() } else { coverage.not_judged() };
    if in_sideways_scrollers > 0 {
        not_judged.push(format!(
            "horizontal overflow inside sideways scrollers: {in_sideways_scrollers} nodes over all scenarios \
             were not checked for their width; look at them on a narrow screen"
        ));
    }
    if on_unknown_background > 0 {
        not_judged.push(format!(
            "contrast of text with no opaque colour of its own or behind it: {on_unknown_background} texts over all \
             scenarios, such as those on a picture, were not checked; look at them in light and in dark"
        ));
    }

    if empty_with_room > 0 {
        not_judged.push(format!(
            "{empty_with_room} empty texts over all scenarios that take up room: each is a line that waits for \
             something to say, or a value that did not arrive"
        ));
    }

    VerifyReport {
        passed,
        error,
        not_judged,
        app: app_name.to_string(),
        total_scenarios,
        total_violations,
        tiers,
        scenarios,
        violations,
        parity,
        interaction,
        perf,
        dual_target_parity: None,
        requested_screen: match scope {
            VerifyScope::Screen(id) => Some(id.clone()),
            _ => None,
        },
        routes: coverage,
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

/// Name of the environment variable that `scion dev --screen` launches an app with, which the app **may**
/// read to open on that screen.
///
/// Nothing obliges it to, so a request on this channel is no evidence that the screen was reached. `scion
/// verify` does not use it: it opens the routes an app declares itself and looks at what was mounted
/// ([`VerifyReport::routes`]), and it takes the variable out of the harness's environment, so that one left
/// over in a shell does not decide what is called the launch screen.
pub const INITIAL_SCREEN_ENV: &str = "SCION_INITIAL_SCREEN";

/// Verifies the bundled reference app for `screen`, or as [`run_verify_hello_lippie`] does without one.
///
/// That app is one screen without a router, so no route of it can be opened. Asking for one is answered
/// with `unsupported` and does not pass.
pub fn run_verify_hello_lippie_on_screen(screen: Option<&str>) -> VerifyReport {
    match resolve_initial_screen(screen) {
        Some(id) => audit_hello_lippie_scoped(&VerifyScope::Screen(id)),
        None => run_verify_hello_lippie(),
    }
}

/// [`audit_hello_lippie`] for the screens in `scope`.
pub fn audit_hello_lippie_scoped(scope: &VerifyScope) -> VerifyReport {
    let build = |rt: &mut Runtime| {
        let _ = crate::reference_app::build_hello_lippie(rt);
    };
    run_verify_scoped("hello-lippie", build, scope, None)
}

/// CPU time this thread has used, in milliseconds.
#[cfg(unix)]
fn thread_cpu_ms() -> f64 {
    let used = rustix::time::clock_gettime(rustix::time::ClockId::ThreadCPUTime);
    used.tv_sec as f64 * 1000.0 + used.tv_nsec as f64 / 1_000_000.0
}

/// Std has no such clock, so elsewhere the budget is on wall-clock time and a busy machine can fail it.
#[cfg(not(unix))]
fn thread_cpu_ms() -> f64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_secs_f64() * 1000.0
}

impl PerfReport {
    /// No screen was opened, so there is no cost to hold against the budget, and that is not a pass.
    fn not_measured() -> Self {
        Self {
            passed: false,
            route: None,
            frames: 0,
            p99_frame_ms: 0.0,
            budget_ms: FRAME_BUDGET_P99_MS,
            wall_p50_ms: 0.0,
            wall_p95_ms: 0.0,
            wall_p99_ms: 0.0,
        }
    }
}

/// Runs `frame` for each of 100 frames and holds its cost against the budget.
pub(crate) fn measure_frames(mut frame: impl FnMut(usize)) -> PerfReport {
    const FRAMES: usize = 100;
    let mut cpu_ms: Vec<f64> = Vec::with_capacity(FRAMES);
    let mut wall_ms: Vec<f64> = Vec::with_capacity(FRAMES);
    for number in 0..FRAMES {
        // CPU time, because the question is what the work costs. Wall-clock time also counts what the
        // scheduler gave to other programs: with 16 of them busy, 52 of 300 runs broke the budget by
        // it, and none used a fifth of the budget. Do not bring the wall clock back here, and do not
        // copy this into a harness that asks whether frames are shown in time: there, the wait is
        // the finding.
        let (started, used) = (std::time::Instant::now(), thread_cpu_ms());
        frame(number);
        cpu_ms.push(thread_cpu_ms() - used);
        wall_ms.push(started.elapsed().as_secs_f64() * 1000.0);
    }
    cpu_ms.sort_by(f64::total_cmp);
    wall_ms.sort_by(f64::total_cmp);
    let percentile = |sorted: &[f64], percent: usize| sorted[(FRAMES * percent).div_ceil(100) - 1];
    let p99 = percentile(&cpu_ms, 99);
    PerfReport {
        passed: p99 < FRAME_BUDGET_P99_MS,
        route: None,
        frames: FRAMES,
        p99_frame_ms: p99,
        budget_ms: FRAME_BUDGET_P99_MS,
        wall_p50_ms: percentile(&wall_ms, 50),
        wall_p95_ms: percentile(&wall_ms, 95),
        wall_p99_ms: percentile(&wall_ms, 99),
    }
}

/// Simulates 100 scroll/transform/state-mutation frames and asserts the P99 per-frame compute
/// time stays under [`FRAME_BUDGET_P99_MS`], proving the screen holds a 120–200 FPS budget.
pub fn run_frame_budget(builder: &impl Fn(&mut Runtime)) -> PerfReport {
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

    measure_frames(|frame| {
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
        debug_assert!(!ops.is_empty() || node_ids.is_empty());
    })
}

#[cfg(all(test, unix))]
mod frame_budget_tests {
    use super::*;

    #[test]
    fn a_frame_that_waits_for_the_processor_costs_nothing_and_is_still_reported() {
        // Two, because the P99 of 100 frames is the second longest.
        let report = measure_frames(|frame| {
            if frame < 2 {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        });
        assert!(report.passed && report.wall_p99_ms >= 5.0, "{report:?}");
    }

    #[test]
    fn a_frame_that_computes_for_longer_than_the_budget_fails() {
        let report = measure_frames(|frame| {
            let start = thread_cpu_ms();
            while frame < 2 && thread_cpu_ms() - start < FRAME_BUDGET_P99_MS {
                std::hint::spin_loop();
            }
        });
        assert!(!report.passed && report.p99_frame_ms >= FRAME_BUDGET_P99_MS, "{report:?}");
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
        about: ABOUT_SCION,
        passed: keyboard_avoidance_passed && overlay_passed,
        keyboard_avoidance_passed,
        overlay_passed,
        failures,
    }
}

/// The height and width a finger needs, in points.
const FINGER: f32 = 44.0;

/// `true` when `id` or any of its ancestors is hidden for `vp`, so the node is not on screen.
pub(crate) fn hidden_in_tree(rt: &Runtime, id: NodeId, vp: &Viewport) -> bool {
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

/// Whether an ancestor of `id` scrolls sideways, so that content past the edge of the screen can be reached.
/// The scroller itself still has to fit.
///
/// This is a gap in the audit: inside such a scroller no width is judged at all, so a card that is wider than
/// the screen, or than its page in a carousel, is not found. The report says so in `not_judged`.
fn scrolls_sideways(rt: &Runtime, id: NodeId) -> bool {
    let mut current = rt.get_node(id).and_then(|node| node.parent);
    while let Some(node) = current.and_then(|id| rt.get_node(id)) {
        if matches!(node.kind, WidgetKind::ScrollView | WidgetKind::LazyList)
            && node.layout.scroll_axis != ScrollAxis::Vertical
        {
            return true;
        }
        current = node.parent;
    }
    false
}

/// The width and height a touch on `node` may land in. It is the frame of every control but a switch, which is
/// lower than a finger on both systems: its host takes touches around it, up to 44 points, and a touch reaches it
/// only inside the containers it is in. A row of 32 points has no room to give.
///
/// Off the edge of a scroller there is room, once it is scrolled to.
fn touch_room(rt: &Runtime, layout: &LayoutEngine, node: &UiNode, frame: Frame) -> (f32, f32) {
    if node.kind != WidgetKind::Switch {
        return (frame.width, frame.height);
    }
    let around = |at: f32, side: f32| (at.min(at + (side - FINGER) / 2.0), (at + side).max(at + (side + FINGER) / 2.0));
    let ((mut left, mut right), (mut top, mut bottom)) = (around(frame.x, frame.width), around(frame.y, frame.height));
    let mut current = node.parent;
    while let Some((id, node)) = current.and_then(|id| Some((id, rt.get_node(id)?))) {
        if matches!(node.kind, WidgetKind::ScrollView | WidgetKind::LazyList) {
            break;
        }
        if let Some(edge) = layout.frame(id) {
            (left, right) = (left.max(edge.x), right.min(edge.x + edge.width));
            (top, bottom) = (top.max(edge.y), bottom.min(edge.y + edge.height));
        }
        current = node.parent;
    }
    (right - left, bottom - top)
}

/// Whether `id` may reach under a side cutout: a plain container that no `Screen` has kept clear of it.
///
/// Only a `Screen` applies the insets. Around one there is nothing to apply them yet: the stage of a
/// router, its routes and a layer for toasts are as wide as the window, or a screen could not run its
/// own background to the edge. They show nothing themselves. Text, a picture or a control out there is
/// still held to the insets, and so is every container inside a screen.
fn may_cross_insets(rt: &Runtime, id: NodeId) -> bool {
    let Some(node) = rt.get_node(id) else { return false };
    if node.kind != WidgetKind::View || node.is_interactive() {
        return false;
    }
    let mut current = node.parent;
    while let Some(node) = current.and_then(|id| rt.get_node(id)) {
        if node.kind == WidgetKind::Screen && !node.layout.ignore_safe_area {
            return false;
        }
        current = node.parent;
    }
    true
}

fn is_empty_text(node: &UiNode) -> bool {
    node.kind == WidgetKind::Text && node.text.as_deref().is_none_or(str::is_empty)
}

/// Whether the app says of an empty text that it is a blank: a screen reader passes over it, or it is justified.
fn is_meant_to_be_empty(rt: &Runtime, id: NodeId, node: &UiNode) -> bool {
    rt.is_a11y_hidden(id) || node.tag.as_deref().is_some_and(|tag| tag.starts_with(JUSTIFY_TAG_PREFIX))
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
            // A text with nothing in it is as wide as that, so only the app can say whether it is a blank
            // passcode slot or a name that did not arrive. Not said means not meant. One that its container makes
            // wide has an area and does not come here: it is counted in `not_judged`.
            let empty = is_empty_text(node);
            let meant = is_meant_to_be_empty(rt, id, node);
            let (kind, message) = if empty && meant {
                (ViolationKind::EmptyByDesign, "Text is empty, and is declared to be".to_string())
            } else if empty {
                (
                    ViolationKind::ZeroArea,
                    "Text is empty and nothing says it is meant to be: hide a decorative blank from screen readers \
                     (`.a11y_hidden(true)`), and do not build a text that has nothing to show"
                        .to_string(),
                )
            } else {
                let size = format!("({}x{})", frame.width, frame.height);
                (ViolationKind::ZeroArea, format!("{:?} has non-positive frame {size}", node.kind))
            };
            out.push(AuditViolation::new(scenario, kind, node_id_to_u64(id), node.tag.clone(), message));
        }

        // 2. Horizontal overflow check against viewport & usable_width safe bounds.
        if node.kind == WidgetKind::Screen {
            if frame.x < -0.5 || frame.x + frame.width > vp.width + 0.5 {
                out.push(AuditViolation::new(
                    scenario,
                    ViolationKind::HorizontalOverflow,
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
        } else if let (left, right) = if may_cross_insets(rt, id) { (0.0, vp.width) } else { (safe_left, safe_right) }
            && (frame.x < left - 0.5 || frame.x + frame.width > right + 0.5)
            && !scrolls_sideways(rt, id)
        {
            out.push(AuditViolation::new(
                scenario,
                ViolationKind::HorizontalOverflow,
                node_id_to_u64(id),
                node.tag.clone(),
                format!(
                    "{:?} horizontal range [{}..{}] (width {}) exceeds usable safe range [{}..{}] (usable_width={})",
                    node.kind,
                    frame.x,
                    frame.x + frame.width,
                    frame.width,
                    left,
                    right,
                    right - left
                ),
            ));
        }

        // 3. Minimum 44x44pt interactive touch target check.
        let (across, down) = touch_room(rt, layout, node, frame);
        if node.is_interactive() && (across + 0.5 < FINGER || down + 0.5 < FINGER) {
            out.push(AuditViolation::new(
                scenario,
                ViolationKind::TouchTargetTooSmall,
                node_id_to_u64(id),
                node.tag.clone(),
                format!("{:?} touch target {across:.1}x{down:.1}pt is smaller than accessible 44x44pt minimum", node.kind),
            ));
        }

        // 3b. Accessibility semantics (VoiceOver / TalkBack). Decorative subtrees and children
        // absorbed into an `A11yTree::Group` are not announced on their own.
        if !rt.is_a11y_hidden(id)
            && !rt.is_inside_a11y_group(id)
            && let Err(issue) = rt.node_semantics(id).validate(node.is_interactive())
        {
            let (kind, message) = match issue {
                SemanticsIssue::MissingLabel => (
                    ViolationKind::MissingA11yLabel,
                    "interactive control is missing an accessible label (.a11y_label(...))",
                ),
                SemanticsIssue::HintRepeatsLabel => (
                    ViolationKind::RedundantA11yHint,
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
                            ViolationKind::TextTruncation,
                            node_id_to_u64(id),
                            node.tag.clone(),
                            format!(
                                "{:?} text '{}' needs height {:.1}pt at font_scale={:.1}x, frame is {:.1}pt",
                                node.kind, text, needed_h, vp.font_scale, frame.height
                            ),
                        ));
                    }
                }

        // 4a. A text can stay inside its frame and be no use there: an amount without its end, or a word in two lines.
        if matches!(node.kind, WidgetKind::Text | WidgetKind::Button)
            && let Some(ref text) = node.text
            && frame.width > 0.0
        {
            let traits = TextTraits::parse(node.text_style.font_family.as_deref());
            let size = node.resolved_font_size(&vp) * traits.effective_font_scale(vp.font_scale);
            let whole = TextTraits { max_lines: 0, ..traits };
            let snap_eps = 0.5 / vp.scale_factor.max(1.0);
            let mut measure = |text: &str, traits, room| measurer.measure_with_traits(text, size, node.text_style.weight, traits, room);
            let room = frame.width + snap_eps;
            if !traits.rich && traits.max_lines > 0 && is_value(text) {
                if measure(text, whole, Some(room)).1 > measure(text, traits, Some(room)).1 + 0.5 {
                    out.push(AuditViolation::new(
                        scenario,
                        ViolationKind::ValueCut,
                        node_id_to_u64(id),
                        node.tag.clone(),
                        format!(
                            "{:?} '{text}' is cut at font_scale={:.1}x: it needs {:.0}pt in one line and has {:.0}pt",
                            node.kind,
                            vp.font_scale,
                            measure(text, whole, None).0,
                            frame.width
                        ),
                    ));
                }
            } else if !traits.rich && traits.max_lines != 1 {
                let screen = vp.usable_width() - SCREEN_MARGINS;
                let broken = text.split(scion_layout::ends_a_line).filter(|word| breaks_nowhere(word)).find_map(|word| {
                    let wide = measure(word, whole, None).0;
                    (wide > room && wide <= screen).then_some((word, wide))
                });
                if let Some((word, wide)) = broken {
                    out.push(AuditViolation::new(
                        scenario,
                        ViolationKind::WordBroken,
                        node_id_to_u64(id),
                        node.tag.clone(),
                        format!(
                            "{:?} '{text}' breaks inside `{word}` at font_scale={:.1}x: the word needs {wide:.0}pt and has {:.0}pt",
                            node.kind, vp.font_scale, frame.width
                        ),
                    ));
                }
            }
        }

        // 4b. Floor: text contrast against the nearest opaque background (WCAG AA: 4.5:1, or
        // 3:1 for large text), the way a reviewer with a contrast checker reads the screen.
        if let (Some(text), Some(Some(contrast))) = (&node.text, contrast_of(rt, id, node, &vp))
            && contrast.ratio + 0.05 < contrast.minimum
        {
            let Contrast { ratio, minimum, text_rgba, background_rgba } = contrast;
            out.push(AuditViolation::new(
                scenario,
                ViolationKind::LowContrast,
                node_id_to_u64(id),
                node.tag.clone(),
                format!(
                    "{:?} text '{}' is {ratio:.2}:1 against its background (#{text_rgba:08X} on #{background_rgba:08X}); WCAG AA needs {minimum}:1",
                    node.kind, text
                ),
            ));
        }

        // 4c. Reflex: generic placeholder copy an agent left in.
        if let Some(ref text) = node.text
            && let Some(tell) = placeholder_tell(text)
        {
            out.push(AuditViolation::new(
                scenario,
                ViolationKind::PlaceholderCopy,
                node_id_to_u64(id),
                node.tag.clone(),
                format!("{:?} text '{}' is placeholder copy (`{tell}`): say what the screen shows", node.kind, text),
            ));
        }

        // 4d. Reflex: four or more identical sibling subtrees (the same stat card repeated).
        if node.children.len() >= 4 {
            let mut signatures: HashMap<String, usize> = HashMap::new();
            for &child in &node.children {
                // A `VirtualList` keeps hidden spare rows, which show no copy of their own.
                if rt.get_node(child).is_some_and(|n| n.resolved_visibility(&vp).hidden) {
                    continue;
                }
                let signature = subtree_text(rt, child);
                if !signature.is_empty() {
                    *signatures.entry(signature).or_insert(0) += 1;
                }
            }
            if let Some((signature, count)) = signatures.iter().find(|(_, count)| **count >= 4) {
                out.push(AuditViolation::new(
                    scenario,
                    ViolationKind::DuplicatedBoilerplate,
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
                ViolationKind::SiblingOverlap,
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
                ViolationKind::InteractiveOverlap,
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

/// How readable a text is where it is hardest to read.
struct Contrast {
    ratio: f32,
    minimum: f32,
    text_rgba: u32,
    background_rgba: u32,
}

/// The contrast of the words on `node`: `None` when it has none, `Some(None)` when what is behind them, or
/// how much of it shows through them, is not known here.
fn contrast_of(rt: &Runtime, id: NodeId, node: &UiNode, vp: &Viewport) -> Option<Option<Contrast>> {
    if !matches!(node.kind, WidgetKind::Text | WidgetKind::Button) || node.text.as_deref()?.trim().is_empty() {
        return None;
    }
    let style = node.resolved_text_style(vp);
    if style.color_rgba & 0xFF != 0xFF || node.resolved_visibility(vp).opacity < 0.99 {
        return Some(None);
    }
    let large = style.font_size >= 18.0 || (style.font_size >= 14.0 && style.weight >= 700);
    let worst = opaque_backgrounds(rt, id)
        .into_iter()
        .map(|background| (scion_ui::theme::contrast_ratio(style.color_rgba, background), background))
        .min_by(|a, b| a.0.total_cmp(&b.0));
    Some(worst.map(|(ratio, background_rgba)| Contrast {
        ratio,
        minimum: if large { 3.0 } else { 4.5 },
        text_rgba: style.color_rgba,
        background_rgba,
    }))
}

/// The colours behind `id`: the fill of the nearest ancestor (or the node itself) with an opaque
/// background, or what a gradient shows where the node lies. Empty when that is not known, as over
/// a translucent gradient, which is a scrim for a picture this cannot see.
///
/// Nor can it see the picture under a translucent fill. But that fill leaves only so much of it, so it is judged by the
/// worst there is: once as if the picture were white there, and once as if it were black.
fn opaque_backgrounds(rt: &Runtime, id: NodeId) -> Vec<u32> {
    let mut cursor = Some(id);
    // Frames count from the window, all of them.
    let words = rt.get_node(id).and_then(|node| node.frame).unwrap_or_default();
    // The translucent fills between the words and where the search is, the innermost first.
    let mut veils: Vec<u32> = Vec::new();
    while let Some(node) = cursor.and_then(|current| rt.get_node(current)) {
        let frame = node.frame.unwrap_or_default();
        if let Some(gradient) = node.surface.as_ref().and_then(|surface| surface.gradient.as_ref()) {
            let mut colors = Vec::with_capacity(15);
            for across in [0.0, 0.25, 0.5, 0.75, 1.0] {
                for down in [0.0, 0.5, 1.0] {
                    let (px, py) = (words.x - frame.x + words.width * across, words.y - frame.y + words.height * down);
                    colors.push(gradient.color_at(frame.width, frame.height, px, py));
                }
            }
            return if colors.iter().all(|color| color & 0xFF == 0xFF) { colors } else { Vec::new() };
        }
        if node.background.color_rgba & 0xFF == 0xFF {
            return vec![node.background.color_rgba];
        }
        if node.background.color_rgba & 0xFF != 0 {
            veils.push(node.background.color_rgba);
        }
        if !veils.is_empty() && lies_over_a_picture(rt, node.parent, cursor, words) {
            let through = |picture: u32| veils.iter().rev().fold(picture, |under, veil| scion_ui::theme::Theme::blend_over(*veil, under));
            return vec![through(0xFFFF_FFFF), through(0x0000_00FF)];
        }
        cursor = node.parent;
    }
    Vec::new()
}

/// Whether a picture that `parent` drew before its child `id` lies under `words`.
fn lies_over_a_picture(rt: &Runtime, parent: Option<NodeId>, id: Option<NodeId>, words: Frame) -> bool {
    let Some(parent) = parent.and_then(|parent| rt.get_node(parent)) else { return false };
    parent.children.iter().take_while(|child| Some(**child) != id).filter_map(|child| rt.get_node(*child)).any(|child| {
        child.kind == WidgetKind::Image && child.frame.is_some_and(|picture| frames_overlap(picture, words))
    })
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

/// What the margins of a screen take from a word at least.
const SCREEN_MARGINS: f32 = 32.0;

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
        about: ABOUT_SCION,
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

/// Where an app keeps its data, when it is not on a phone.
pub(crate) const APP_DATA_ENV: &str = "SCION_APP_DATA_DIR";
/// Names that directory to the harness, which may then delete it.
const APP_DATA_ARG: &str = "--app-data";
/// Has the harness run the app for `scion mcp`.
const SERVE_ARG: &str = "--serve";

/// The whole of the program that `scion verify` and `scion mcp` generate: [`run_harness`], or with `--serve` the app itself, which
/// answers `scion mcp` over its standard input and output. That one is built again and again, so its `builder` has to last.
pub fn run_generated(app_name: &str, builder: impl Fn(&mut Runtime) + 'static) -> i32 {
    if std::env::args().nth(1).as_deref() == Some(SERVE_ARG) {
        return crate::mcp::serve_app(builder);
    }
    run_harness(app_name, builder)
}

/// The whole of a harness that verifies `builder` as its arguments say, prints the report as one line of JSON, and returns the
/// exit code.
pub fn run_harness(app_name: &str, builder: impl Fn(&mut Runtime)) -> i32 {
    let (mut scope, mut app_data) = (VerifyScope::default(), None);
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--all-screens" => scope = VerifyScope::AllScreens,
            "--screen" => scope = args.next().map_or(scope, VerifyScope::Screen),
            APP_DATA_ARG => app_data = args.next().map(PathBuf::from),
            other => {
                eprintln!("unexpected argument `{other}`");
                return 2;
            }
        }
    }
    let report = run_verify_scoped(app_name, builder, &scope, app_data.as_deref());
    match serde_json::to_string(&report) {
        Ok(json) => println!("{json}"),
        Err(err) => {
            eprintln!("the report cannot be written: {err}");
            return 2;
        }
    }
    i32::from(!report.passed)
}

/// Where `scion verify` keeps, in a user project, the versions its harness was resolved to.
pub const PROJECT_HARNESS_DIR: &str = "target/scion-verify";

/// A directory for a generated harness, which no other `scion verify` uses until this is dropped.
///
/// Cargo names the intermediates of a project outside Git after its path. A harness inside each
/// project therefore built Scion again for every one and left the result behind. These few
/// directories are used again instead: as many as there have been runs at the same time.
struct HarnessSlot {
    dir: PathBuf,
    /// Held through [`FileLock`], which unlocks when dropped. Closing the file is not enough: a
    /// child another thread is starting shares the open file until its `exec`, so the lock would
    /// outlive this slot and send the next run to a fresh directory for nothing.
    _lock: crate::build_lock::FileLock,
}

impl HarnessSlot {
    fn take(root: &Path) -> std::io::Result<Self> {
        fs::create_dir_all(root)?;
        let mut number = 0;
        loop {
            let lock = fs::File::options()
                .create(true)
                .truncate(false)
                .write(true)
                .open(root.join(format!("{number}.lock")))?;
            match crate::build_lock::FileLock::try_exclusive(lock) {
                Ok(lock) => {
                    let dir = root.join(number.to_string());
                    fs::create_dir_all(dir.join("src"))?;
                    return Ok(Self { dir, _lock: lock });
                }
                Err(fs::TryLockError::WouldBlock) => number += 1,
                Err(fs::TryLockError::Error(err)) => return Err(err),
            }
        }
    }
}

/// Whether `root` is the Scion framework checkout itself, where `scion verify` audits the
/// reference app (`examples/hello-lippie`) instead of a user project.
pub fn is_framework_checkout(root: &Path) -> bool {
    root.join("crates/scion-cli/Cargo.toml").is_file() && root.join("examples/hello-lippie").is_dir()
}

/// The Scion checkout that an app is verified with: the one it compiles, given the `path` of its dependency on
/// Scion. `asked`, the value of `SCION_SRC`, may not name another one, and decides for an app without a path.
fn checkout_of(dependency: Option<&str>, asked: Option<&str>) -> Result<PathBuf, String> {
    use crate::scaffold::ScionSource;
    let local = |dir: &Path| match ScionSource::local_checkout(dir)? {
        ScionSource::LocalPath(path) => Ok(path),
        ScionSource::GitTag { .. } => Err("not a local checkout".to_string()),
    };
    let asked = asked.map(|dir| local(Path::new(dir)).map_err(|e| format!("SCION_SRC: {e}"))).transpose()?;
    // `<checkout>/crates/<crate>`.
    let compiled = dependency.and_then(|dir| Path::new(dir).ancestors().nth(2)).map(local).transpose()?;
    match (compiled, asked) {
        (Some(compiled), Some(asked)) if compiled != asked => Err(format!(
            "the app compiles the Scion checkout {}, but SCION_SRC is {}: change the dependency or SCION_SRC, \
             so that the app is verified with the framework it runs on",
            compiled.display(),
            asked.display()
        )),
        (Some(checkout), _) | (None, Some(checkout)) => Ok(checkout),
        (None, None) => match ScionSource::built_from() {
            Ok(ScionSource::LocalPath(path)) => Ok(path),
            Ok(ScionSource::GitTag { .. }) => Err("this scion was not built from a local checkout".to_string()),
            Err(e) => Err(format!("scion verify needs the Scion checkout this scion was built from: {e}")),
        },
    }
}

/// Runs the full audit against the user project at `root`: the root package's `build_app`
/// (re-exported from its library crate) is mounted on every device-matrix scenario through a
/// small harness crate generated in `~/.scion/cache/verify`, which depends on the project and on the
/// Scion checkout the project builds against. It is built from the `Cargo.lock` of the project, so that
/// the app is audited in the versions it ships with.
/// Returns the harness's JSON report, where `framework` is that checkout.
///
/// # Errors
/// When the project has no library target, does not depend on Scion or on another checkout than `SCION_SRC`
/// names, or the harness fails to build or run.
pub fn run_verify_project(root: &Path, screen: Option<&str>) -> Result<serde_json::Value, String> {
    let scope = resolve_initial_screen(screen).map_or_else(VerifyScope::default, VerifyScope::Screen);
    run_verify_project_scoped(root, &scope)
}

/// The generated program of an app, written and not built yet.
struct Harness {
    app: ProjectApp,
    slot: HarnessSlot,
    _lock: crate::build_lock::BuildLock,
}

/// Writes the program that has the app at `root` in it: it verifies the app, or runs it for `scion mcp`.
fn write_harness_of(root: &Path) -> Result<Harness, String> {
    let app = project_app(root)?;
    let ProjectApp { package, lib, checkout, root, .. } = &app;
    let slots = crate::storage::reclaim::harness_dir();
    let slot = HarnessSlot::take(&slots).map_err(|e| format!("{}: {e}", slots.display()))?;
    let harness = &slot.dir;
    // Before anything is written: a build that outlived its `scion` can still be reading it.
    let lock = crate::build_lock::hold_directory(harness, "scion verify")?;
    let manifest = format!(
        r#"# Generated by `scion verify`: mounts `{package}::build_app` on the device matrix.
[package]
name = "scion-verify-harness"
version = "0.0.0"
edition = "2024"
publish = false

[workspace]

[dependencies]
{package} = {{ path = {:?} }}
scion-cli = {{ path = {:?} }}

[profile.dev]
debug = 0

[profile.dev.package."*"]
opt-level = 1
"#,
        root.display().to_string(),
        checkout.join("crates").join("scion-cli").display().to_string()
    );
    let main = format!(
        r#"//! Generated by `scion verify`.
fn main() {{
    std::process::exit(scion_cli::verify::run_generated({package:?}, {lib}::build_app));
}}
"#
    );
    write_harness(harness, &manifest, &main)?;
    take_versions(&app, harness)?;
    Ok(Harness { app, slot, _lock: lock })
}

/// [`run_verify_project`] for the screens in `scope`.
///
/// # Errors
/// As [`run_verify_project`].
pub fn run_verify_project_scoped(root: &Path, scope: &VerifyScope) -> Result<serde_json::Value, String> {
    let written = write_harness_of(root)?;
    let ProjectApp { package, checkout, root, .. } = &written.app;
    let harness = &written.slot.dir;

    let _lock = crate::build_lock::hold(harness, None, "scion verify")?;
    let mut cmd = crate::lockfile::cargo();
    cmd.args(["run", "--quiet", "--manifest-path"])
        .arg(harness.join("Cargo.toml"))
        .arg("--")
        .args(match scope {
            VerifyScope::Declared => Vec::new(),
            VerifyScope::AllScreens => vec!["--all-screens"],
            VerifyScope::Screen(id) => vec!["--screen", id],
        })
        .env_remove(INITIAL_SCREEN_ENV)
        .current_dir(root);
    // An app that is verified starts from nothing, and never touches what one run by hand has saved.
    // The harness deletes this directory, so a directory somebody chose is left to them.
    if std::env::var_os(APP_DATA_ENV).is_none() {
        let app_data = harness.join("app-data");
        cmd.arg(APP_DATA_ARG).arg(&app_data).env(APP_DATA_ENV, &app_data);
    }
    let out = crate::build_lock::output(&mut cmd).map_err(|e| format!("cannot run the verify harness: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let report = stdout
        .lines()
        .rev()
        .find(|l| l.starts_with('{'))
        .and_then(|l| serde_json::from_str::<serde_json::Value>(l).ok());
    match report {
        Some(mut report) => {
            report["framework"] = checkout.display().to_string().into();
            Ok(report)
        }
        None => Err(no_build_app(&written.app, &String::from_utf8_lossy(&out.stderr)).unwrap_or_else(|| format!(
            "the verify harness for `{package}` did not produce a report:\n{}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))),
    }
}

/// That the package has no `build_app` to call, when that is why a generated program did not compile. The compiler says it of a file
/// that nobody wrote, and it reads like an app that does not build. An app that does not is stopped before, in its own files.
fn no_build_app(app: &ProjectApp, stderr: &str) -> Option<String> {
    let ProjectApp { package, lib, .. } = app;
    let missing = format!("cannot find value `build_app` in crate `{lib}`");
    let why = if stderr.contains(&missing) {
        "has no `build_app`"
    } else if stderr.contains("function `build_app` is private") {
        "has a `build_app` that is not `pub`"
    } else {
        return None;
    };
    Some(format!(
        "nothing was audited: the package `{package}` {why}, so there is no app to open. An app has `pub fn build_app(rt: &mut Runtime)` in \
         src/lib.rs, or a `pub use` of it"
    ))
}

/// A built app that nobody else builds over until this is dropped.
pub(crate) struct BuiltApp {
    program: PathBuf,
    _harness: Harness,
}

impl BuiltApp {
    /// The command that runs it for `scion mcp`, with its data in `app_data`.
    pub(crate) fn serve(&self, root: &Path, app_data: &Path) -> Command {
        let mut command = Command::new(&self.program);
        command.arg(SERVE_ARG).env(APP_DATA_ENV, app_data).env_remove(INITIAL_SCREEN_ENV).current_dir(root);
        command
    }
}

/// Builds the app at `root` to be run headless.
///
/// # Errors
/// When it does not compile, with the file and the line of each error.
pub(crate) fn build_app_to_serve(root: &Path) -> Result<BuiltApp, String> {
    let harness = write_harness_of(root)?;
    let mut cargo = crate::lockfile::cargo();
    cargo.args(["build", "--quiet", "--message-format=json", "--manifest-path"]).arg(harness.slot.dir.join("Cargo.toml")).current_dir(&harness.app.root);
    let out = {
        let _lock = crate::build_lock::hold(&harness.slot.dir, None, "scion mcp")?;
        crate::build_lock::output(&mut cargo).map_err(|e| format!("cannot run cargo: {e}"))?
    };
    let messages: Vec<serde_json::Value> = String::from_utf8_lossy(&out.stdout).lines().filter_map(|line| serde_json::from_str(line).ok()).collect();
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        if crate::lockfile::is_stale(&stderr) {
            return Err(crate::lockfile::refusal(&harness.app.root));
        }
        let rendered: String = messages.iter().filter_map(|m| m["message"]["rendered"].as_str()).collect();
        if let Some(why) = no_build_app(&harness.app, &rendered) {
            return Err(why);
        }
        let errors = compile_errors(&messages, &harness.app.root);
        return Err(if errors.is_empty() { format!("the app was not built:\n{}", stderr.trim()) } else { errors });
    }
    let program = messages.iter().rev().find_map(|m| m["executable"].as_str()).map(PathBuf::from).ok_or("Cargo names no program that it built")?;
    Ok(BuiltApp { program, _harness: harness })
}

/// Errors of the compiler that are shown. The later ones are mostly consequences.
const ERRORS_SHOWN: usize = 5;

/// What the compiler said against the app at `root`: code, place, reason and its own advice, and the known fix.
pub(crate) fn compile_errors(messages: &[serde_json::Value], root: &Path) -> String {
    let place = |message: &serde_json::Value, span: &serde_json::Value| {
        let file = Path::new(span["file_name"].as_str().unwrap_or_default());
        let of_its_crate = Path::new(message["manifest_path"].as_str().unwrap_or_default()).parent().map(|dir| dir.join(file));
        let full = [Some(root.join(file)), of_its_crate].into_iter().flatten().find(|path| path.is_file());
        let full = full.and_then(|path| path.canonicalize().ok()).unwrap_or_else(|| file.to_path_buf());
        format!("{}:{}:{}", full.strip_prefix(root).unwrap_or(&full).display(), span["line_start"], span["column_start"])
    };
    let errors: Vec<&serde_json::Value> = messages
        .iter()
        .filter(|m| m["reason"] == "compiler-message" && m["message"]["level"] == "error" && m["message"]["spans"].as_array().is_some_and(|spans| !spans.is_empty()))
        .collect();
    let mut out = String::new();
    for error in errors.iter().take(ERRORS_SHOWN) {
        let message = &error["message"];
        let spans = message["spans"].as_array().map_or(&[][..], Vec::as_slice);
        let Some(span) = spans.iter().find(|span| span["is_primary"] == true).or(spans.first()) else { continue };
        let code = message["code"]["code"].as_str().unwrap_or("error");
        out.push_str(&format!("{} {code}: {}", place(error, span), message["message"].as_str().unwrap_or_default()));
        if let Some(label) = span["label"].as_str().filter(|label| !label.is_empty()) {
            out.push_str(&format!(" ({label})"));
        }
        out.push('\n');
        for advice in message["children"].as_array().into_iter().flatten().filter(|child| child["level"] == "help").take(2) {
            out.push_str(&format!("  help: {}\n", advice["message"].as_str().unwrap_or_default().lines().next().unwrap_or_default()));
        }
    }
    if errors.len() > ERRORS_SHOWN {
        out.push_str(&format!("and {} more\n", errors.len() - ERRORS_SHOWN));
    }
    let said: String = errors.iter().filter_map(|error| error["message"]["rendered"].as_str()).collect();
    for diagnosis in crate::diagnose::retrieve(&said, Some(root)).report.diagnoses.iter().filter(|d| !d.remediation.is_empty()) {
        out.push_str(&format!("Fix for `{}`: {}\n", diagnosis.id, diagnosis.remediation));
    }
    out
}

/// The routes whose screens can be seen in `rt`.
pub(crate) fn shown_routes(rt: &Runtime, layout: &LayoutEngine) -> Vec<String> {
    routes::shown_routes(rt, layout, &rt.viewport())
}

/// What the audit says against `rt` as it stands, in the viewport it has.
pub(crate) fn audit_now(rt: &Runtime, layout: &LayoutEngine, measurer: &mut MockTextMeasurer) -> Vec<AuditViolation> {
    audit_runtime_tree("now", rt, layout, measurer)
}

/// The app of a project, as a harness needs to know it.
pub(crate) struct ProjectApp {
    /// Its package.
    package: String,
    /// Its library, which has `build_app`.
    lib: String,
    /// The Scion checkout it compiles.
    checkout: PathBuf,
    /// Its directory.
    root: PathBuf,
    /// The directory of its workspace.
    workspace: PathBuf,
    /// Where verifying it keeps things.
    kept_in: PathBuf,
}

/// The app whose root package is at `root`.
fn project_app(root: &Path) -> Result<ProjectApp, String> {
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
        .ok_or_else(|| format!("nothing was audited: the package `{package}` has no library, which is where `build_app` is, so there is no app to open"))?
        .replace('-', "_");
    let scion = app["dependencies"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|d| matches!(d["name"].as_str(), Some("scion" | "scion-framework" | "scion-ui")))
        .ok_or_else(|| format!("package `{package}` does not depend on `scion`"))?;
    let asked = std::env::var("SCION_SRC").ok().filter(|dir| !dir.is_empty());
    let checkout = checkout_of(scion["path"].as_str(), asked.as_deref())?;

    let root = root.canonicalize().map_err(|e| format!("{}: {e}", root.display()))?;
    let workspace = meta["workspace_root"].as_str().and_then(|dir| Path::new(dir).canonicalize().ok()).unwrap_or_else(|| root.clone());
    // Only the `target` of a workspace is ignored by Git, not one inside a member.
    let kept_in = if workspace == root { root.join(PROJECT_HARNESS_DIR) } else { workspace.join(PROJECT_HARNESS_DIR).join(&package) };
    Ok(ProjectApp { package, lib, checkout, root, workspace, kept_in })
}

/// Writes the two files of a generated harness, and leaves alone what is the same: Cargo goes by the time of a file.
fn write_harness(harness: &Path, manifest: &str, main: &str) -> Result<(), String> {
    for (rel, content) in [("Cargo.toml", manifest), ("src/main.rs", main)] {
        let path = harness.join(rel);
        if fs::read_to_string(&path).ok().as_deref() != Some(content) {
            fs::write(&path, content).map_err(|e| format!("{}: {e}", path.display()))?;
        }
    }
    Ok(())
}

/// Gives a harness the versions of `app`: it is looked at in those it is built with. What only the harness needs is as the
/// framework has it. A crate that neither lockfile has is refused: its build script would run here, before the build that
/// refuses it.
fn take_versions(app: &ProjectApp, harness: &Path) -> Result<(), String> {
    crate::lockfile::fit(harness, &[&app.workspace.join("Cargo.lock"), &app.checkout.join("Cargo.lock")])?;
    // For whoever asks what was audited. Nothing reads it again.
    let _ = fs::create_dir_all(&app.kept_in).and_then(|()| fs::copy(harness.join("Cargo.lock"), app.kept_in.join("Cargo.lock")));
    Ok(())
}

#[cfg(test)]
mod harness_slot_tests {
    use super::*;

    /// With what the compiler really says, in the version that is installed.
    #[test]
    fn a_package_without_build_app_is_told_apart_from_an_app_that_does_not_compile() {
        let dir = crate::temp_dir::TempDirGuard::new("no_build_app").unwrap();
        let at = |file: &str| dir.path().join(file);
        let app = |lib: &str| ProjectApp {
            package: "a-server".into(),
            lib: lib.into(),
            checkout: PathBuf::new(),
            root: PathBuf::new(),
            workspace: PathBuf::new(),
            kept_in: PathBuf::new(),
        };
        let said = |source: &str| {
            fs::write(at("lib.rs"), source).unwrap();
            fs::write(at("main.rs"), "fn runs(_: impl Fn(&mut i32) + 'static) {}\nfn main() { runs(a_server::build_app) }\n").unwrap();
            let rustc = |args: &[&str]| Command::new("rustc").args(args).current_dir(dir.path()).output().unwrap();
            let built = rustc(&["--edition=2024", "--crate-type=rlib", "--crate-name=a_server", "lib.rs"]);
            assert!(built.status.success());
            String::from_utf8_lossy(&rustc(&["--edition=2024", "--emit=metadata", "--extern=a_server=liba_server.rlib", "main.rs"]).stderr).into_owned()
        };
        let named = |source: &str| {
            let said = said(source);
            no_build_app(&app("a_server"), &said).unwrap_or_else(|| panic!("`{source}` is left to the compiler, which says:\n{said}"))
        };
        let none = named("pub fn serve() {}");
        assert!(none.contains("`a-server` has no `build_app`") && none.starts_with("nothing was audited"), "{none}");
        let private = named("fn build_app(_: &mut i32) {}");
        assert!(private.contains("not `pub`"), "{private}");
        // Another mistake stays the compiler's to explain, and a `build_app` that is there is no finding.
        let wrong = said("pub fn build_app(_: &mut u8) {}");
        assert!(wrong.contains("error") && no_build_app(&app("a_server"), &wrong).is_none(), "{wrong}");
        assert_eq!(no_build_app(&app("a_server"), &said("pub fn build_app(_: &mut i32) {}")), None);
    }

    #[test]
    fn runs_at_the_same_time_get_their_own_harness_and_later_ones_reuse_it() {
        let root = std::env::temp_dir().join(format!("scion-harness-slot-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let first = HarnessSlot::take(&root).unwrap();
        let second = HarnessSlot::take(&root).unwrap();
        assert_ne!(first.dir, second.dir);
        let reused = first.dir.clone();

        // A child another thread is starting holds a copy of the open file until its `exec`, which
        // is what used to keep the slot taken after its holder was gone. Hold one here, so this
        // needs no luck: dropping the slot unlocks the open file itself, so the copy does not keep
        // it. This asserted on the next attempt only after retrying for five seconds, which passed
        // whether or not the lock was released properly.
        let as_a_starting_child = first._lock.inherited();
        drop(first);
        assert_eq!(
            HarnessSlot::take(&root).unwrap().dir,
            reused,
            "the slot is free the moment its holder is dropped, even while a starting child shares \
             the open file"
        );
        drop(as_a_starting_child);

        drop(second);
        fs::remove_dir_all(&root).unwrap();
    }
}

#[cfg(test)]
mod contrast_tests {
    use super::*;
    use scion_core::{Align, Dimension, Gradient};

    /// Builds and lays out as a host does, so that the frames are the ones a check gets. Set by hand they once counted from the
    /// parent in these tests and in the check, and from the window everywhere else.
    fn laid_out(build: impl FnOnce(&mut scion_core::UiContext<'_>) -> NodeId) -> (Runtime, NodeId) {
        let mut rt = Runtime::with_viewport(Viewport { width: 300.0, height: 600.0, ..Viewport::default() });
        let mut words = NodeId::default();
        rt.build(|cx| {
            cx.screen(|cx| {
                // What is asked about never lies at the top of the window.
                cx.view(|_| {}).height(Dimension::Px(200.0)).flex_shrink(0.0);
                words = build(cx);
            });
        });
        rt.flush_mutations();
        let _ = LayoutEngine::new().compute(&mut rt, &mut MockTextMeasurer::new());
        (rt, words)
    }

    #[test]
    fn text_is_judged_by_the_part_of_a_gradient_behind_it() {
        let behind = |top: u32, y: f32| {
            let (rt, label) = laid_out(|cx| {
                let mut label = NodeId::default();
                cx.vstack(|cx| {
                    cx.view(|_| {}).height(Dimension::Px(y)).flex_shrink(0.0);
                    label = cx.text("Total").height(Dimension::Px(10.0)).flex_shrink(0.0).id();
                })
                .width(Dimension::Px(200.0))
                .height(Dimension::Px(100.0))
                .background(0xFFFF_FFFF)
                .gradient(Gradient::linear(90.0, [top, 0x0000_00FF]));
                label
            });
            opaque_backgrounds(&rt, label).into_iter().max()
        };
        assert_eq!(behind(0xFFFF_FFFF, 0.0), Some(0xFFFF_FFFF));
        assert_eq!(behind(0xFFFF_FFFF, 90.0), Some(0x1A1A_1AFF));
        assert_eq!(behind(0xFFFF_FF00, 0.0), None, "a scrim lies over something unseen");
    }

    /// White words on a page of a light colour, in a box at the end of a card 200 points high, filled with `fill`. The card shows a
    /// picture that is `picture` points high.
    fn words_in_a_box(fill: u32, picture: f32) -> f32 {
        let (rt, label) = laid_out(|cx| {
            let mut label = NodeId::default();
            cx.zstack(|cx| {
                cx.image(scion_core::ImageSource::Asset("photo".into())).width(Dimension::Percent(100.0)).height(Dimension::Px(picture));
                cx.zstack(|cx| {
                    cx.vstack(|cx| label = cx.text("Kyoto").text_color(0xFFFF_FFFF).id()).background(fill).width(Dimension::Percent(100.0));
                })
                .align_self(Align::End);
            })
            .height(Dimension::Px(200.0))
            .flex_shrink(0.0)
            .background(0xF9F6_F2FF);
            label
        });
        let node = rt.get_node(label).expect("the words");
        contrast_of(&rt, label, node, &Viewport::default()).flatten().expect("a judgement").ratio
    }

    #[test]
    fn a_veil_over_a_picture_is_judged_by_the_worst_the_picture_can_show() {
        let (strong, weak) = (words_in_a_box(0x0000_00B3, 200.0), words_in_a_box(0x0000_0040, 200.0));
        assert!(strong > 4.5, "70% black is enough on white too: {strong}");
        assert!(weak < 2.0, "25% black is not, and this has to be said: {weak}");
    }

    #[test]
    fn a_veil_with_no_picture_under_it_is_judged_by_what_is_opaque_behind_it() {
        // Its own tint does not count there. That is stricter than what is seen for this one, and it can be milder for another.
        let beside = words_in_a_box(0x0000_00B3, 60.0);
        assert!(beside < 1.2, "the picture ends above the words: {beside}");
    }
}
