//! Cross-platform layout-identity & accessibility diffing primitives.
//!
//! Project Scion's single geometry authority (`scion-layout` / `taffy`) computes one set of
//! `(x, y, width, height)` rectangles in Rust and sets native frames directly, so a correct build
//! is pixel-identical on iOS, Android, and Web by construction. These primitives turn that
//! invariant into an auditable report: given each platform's mounted element frame dump at a
//! normalized viewport width, [`audit_identity`] detects cross-platform frame drift, inconsistent
//! vertical neighbor spacing, near-miss horizontal misalignment, and accessibility touch targets
//! smaller than [`MIN_TOUCH_TARGET`] × [`MIN_TOUCH_TARGET`].
//!
//! The engine is pure (no layout or platform dependencies): callers supply the dumps and it
//! returns a [`IdentityReport`]. `scion-cli`'s `scion identity` command feeds the real mounted
//! layout; tests feed synthetic dumps to exercise pass/fail detection.

/// Apple HIG / Material minimum accessible touch target edge, in points/dp.
pub const MIN_TOUCH_TARGET: f32 = 44.0;

/// A single mounted element's normalized frame as reported by a platform view mounter.
#[derive(Clone, Debug, PartialEq)]
pub struct ElementFrame {
    /// Stable element label (node tag, else `"Kind#id"`) used to match the same element
    /// across platform dumps.
    pub label: String,
    /// Left edge in points/dp.
    pub x: f32,
    /// Top edge in points/dp.
    pub y: f32,
    /// Width in points/dp.
    pub width: f32,
    /// Height in points/dp.
    pub height: f32,
    /// Whether this element is an interactive control (`Button` / `TextInput`) subject to the
    /// minimum touch-target rule.
    pub interactive: bool,
}

impl ElementFrame {
    /// Builds a non-interactive element frame.
    pub fn new(label: impl Into<String>, x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            label: label.into(),
            x,
            y,
            width,
            height,
            interactive: false,
        }
    }

    /// Marks this element as an interactive control for touch-target auditing.
    pub fn interactive(mut self) -> Self {
        self.interactive = true;
        self
    }
}

/// One platform's full frame dump at the audited viewport width.
#[derive(Clone, Debug, PartialEq)]
pub struct PlatformFrames {
    /// Platform identifier (`"ios"`, `"android"`, `"web"`).
    pub platform: String,
    /// Mounted elements in mount order (top to bottom).
    pub elements: Vec<ElementFrame>,
}

impl PlatformFrames {
    /// Builds a platform dump from a label and its mounted elements.
    pub fn new(platform: impl Into<String>, elements: Vec<ElementFrame>) -> Self {
        Self {
            platform: platform.into(),
            elements,
        }
    }

    fn find(&self, label: &str) -> Option<&ElementFrame> {
        self.elements.iter().find(|e| e.label == label)
    }
}

/// A single detected layout-identity or accessibility defect.
#[derive(Clone, Debug, PartialEq)]
pub struct IdentityViolation {
    /// Machine-readable defect kind: `"parity_drift"`, `"spacing_drift"`, `"alignment_drift"`,
    /// `"small_touch_target"`, or `"missing_element"`.
    pub kind: String,
    /// Platform the defect was observed on (the reference platform for cross-platform drift).
    pub platform: String,
    /// Element label the defect concerns.
    pub label: String,
    /// Human-readable detail including the offending measurements.
    pub detail: String,
}

/// Structured result of an [`audit_identity`] pass.
#[derive(Clone, Debug, PartialEq)]
pub struct IdentityReport {
    /// `true` when zero violations were detected.
    pub passed: bool,
    /// Per-axis tolerance (points/dp) used for the comparison.
    pub tolerance: f32,
    /// Normalized viewport width the dumps were captured at.
    pub width: f32,
    /// Platform identifiers compared (first entry is the reference platform).
    pub platforms: Vec<String>,
    /// Number of elements on the reference platform.
    pub reference_element_count: usize,
    /// All detected violations.
    pub violations: Vec<IdentityViolation>,
}

/// Audits cross-platform layout identity and accessibility across `platforms` with a per-axis
/// `tolerance` (in points/dp).
///
/// The first platform in `platforms` is the reference. Detected defects:
/// - `parity_drift`: an element's `(x, y, width, height)` on another platform differs from the
///   reference by more than `tolerance` on any axis (or `missing_element` if absent).
/// - `spacing_drift`: the vertical gap between two consecutive reference elements differs on
///   another platform by more than `tolerance`.
/// - `alignment_drift`: within any platform, an element's left edge sits within `2 × tolerance`
///   of the first element's left edge but not within `tolerance` — a near-miss that reads as
///   aligned but is not (ignored once past `2 × tolerance`, which is an intentionally distinct
///   column).
/// - `small_touch_target`: an interactive element is narrower or shorter than
///   [`MIN_TOUCH_TARGET`] on any platform.
///
/// An empty `platforms` slice, or a tolerance `<= 0`, yields a failing report describing why.
pub fn audit_identity(platforms: &[PlatformFrames], tolerance: f32) -> IdentityReport {
    let names: Vec<String> = platforms.iter().map(|p| p.platform.clone()).collect();
    let width = platforms
        .iter()
        .flat_map(|p| p.elements.iter())
        .map(|e| e.x + e.width)
        .fold(0.0f32, f32::max);

    let mut violations = Vec::new();

    if platforms.is_empty() {
        return IdentityReport {
            passed: false,
            tolerance,
            width,
            platforms: names,
            reference_element_count: 0,
            violations: vec![IdentityViolation {
                kind: "parity_drift".to_string(),
                platform: String::new(),
                label: String::new(),
                detail: "no platform frame dumps supplied".to_string(),
            }],
        };
    }
    if tolerance <= 0.0 {
        violations.push(IdentityViolation {
            kind: "parity_drift".to_string(),
            platform: names[0].clone(),
            label: String::new(),
            detail: format!("tolerance must be positive (got {tolerance})"),
        });
    }

    let reference = &platforms[0];

    // 1. Cross-platform frame parity + missing elements.
    for other in &platforms[1..] {
        for re in &reference.elements {
            match other.find(&re.label) {
                None => violations.push(IdentityViolation {
                    kind: "missing_element".to_string(),
                    platform: other.platform.clone(),
                    label: re.label.clone(),
                    detail: format!(
                        "element '{}' present on '{}' is absent on '{}'",
                        re.label, reference.platform, other.platform
                    ),
                }),
                Some(oe) => {
                    let dx = (oe.x - re.x).abs();
                    let dy = (oe.y - re.y).abs();
                    let dw = (oe.width - re.width).abs();
                    let dh = (oe.height - re.height).abs();
                    if dx > tolerance || dy > tolerance || dw > tolerance || dh > tolerance {
                        violations.push(IdentityViolation {
                            kind: "parity_drift".to_string(),
                            platform: other.platform.clone(),
                            label: re.label.clone(),
                            detail: format!(
                                "'{}' frame ({:.1},{:.1},{:.1},{:.1}) drifts from '{}' ({:.1},{:.1},{:.1},{:.1}) by (dx={:.1},dy={:.1},dw={:.1},dh={:.1}) > tol {:.1}",
                                other.platform, oe.x, oe.y, oe.width, oe.height,
                                reference.platform, re.x, re.y, re.width, re.height,
                                dx, dy, dw, dh, tolerance
                            ),
                        });
                    }
                }
            }
        }
    }

    // 2. Vertical neighbor spacing parity (reference neighbor gaps vs each other platform).
    if tolerance > 0.0 {
        for pair in reference.elements.windows(2) {
            let (a, b) = (&pair[0], &pair[1]);
            let ref_gap = b.y - a.y;
            for other in &platforms[1..] {
                if let (Some(oa), Some(ob)) = (other.find(&a.label), other.find(&b.label)) {
                    let other_gap = ob.y - oa.y;
                    if (other_gap - ref_gap).abs() > tolerance {
                        violations.push(IdentityViolation {
                            kind: "spacing_drift".to_string(),
                            platform: other.platform.clone(),
                            label: format!("{} -> {}", a.label, b.label),
                            detail: format!(
                                "vertical gap {:.1} on '{}' drifts from {:.1} on '{}' > tol {:.1}",
                                other_gap, other.platform, ref_gap, reference.platform, tolerance
                            ),
                        });
                    }
                }
            }
        }
    }

    // 3. Near-miss horizontal alignment within each platform (relative to its first element).
    if tolerance > 0.0 {
        for p in platforms {
            let Some(first) = p.elements.first() else {
                continue;
            };
            let ref_x = first.x;
            for e in &p.elements[1..] {
                let d = (e.x - ref_x).abs();
                if d > tolerance && d <= 2.0 * tolerance {
                    violations.push(IdentityViolation {
                        kind: "alignment_drift".to_string(),
                        platform: p.platform.clone(),
                        label: e.label.clone(),
                        detail: format!(
                            "left edge x={:.1} is {:.1} off the first element's x={:.1} (within 2x tol {:.1}): reads as aligned but is not",
                            e.x, d, ref_x, tolerance
                        ),
                    });
                }
            }
        }
    }

    // 4. Minimum accessible touch targets on interactive controls (every platform).
    for p in platforms {
        for e in &p.elements {
            if e.interactive && (e.width < MIN_TOUCH_TARGET || e.height < MIN_TOUCH_TARGET) {
                violations.push(IdentityViolation {
                    kind: "small_touch_target".to_string(),
                    platform: p.platform.clone(),
                    label: e.label.clone(),
                    detail: format!(
                        "interactive control is {:.1}x{:.1}, below the {:.0}x{:.0} minimum",
                        e.width, e.height, MIN_TOUCH_TARGET, MIN_TOUCH_TARGET
                    ),
                });
            }
        }
    }

    IdentityReport {
        passed: violations.is_empty(),
        tolerance,
        width,
        platforms: names,
        reference_element_count: reference.elements.len(),
        violations,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(label: &str, x: f32, y: f32, w: f32, h: f32) -> ElementFrame {
        ElementFrame::new(label, x, y, w, h)
    }

    #[test]
    fn identical_platforms_pass() {
        let els = vec![
            frame("title", 16.0, 0.0, 328.0, 30.0),
            frame("row", 16.0, 50.0, 328.0, 80.0),
        ];
        let report = audit_identity(
            &[
                PlatformFrames::new("ios", els.clone()),
                PlatformFrames::new("android", els.clone()),
                PlatformFrames::new("web", els),
            ],
            0.5,
        );
        assert!(report.passed, "{:?}", report.violations);
        assert_eq!(report.reference_element_count, 2);
        assert_eq!(report.platforms, ["ios", "android", "web"]);
    }

    #[test]
    fn detects_parity_drift() {
        let ios = vec![frame("title", 16.0, 0.0, 328.0, 30.0)];
        let android = vec![frame("title", 24.0, 0.0, 328.0, 30.0)]; // x drift 8pt
        let report = audit_identity(
            &[
                PlatformFrames::new("ios", ios),
                PlatformFrames::new("android", android),
            ],
            0.5,
        );
        assert!(!report.passed);
        assert!(report.violations.iter().any(|v| v.kind == "parity_drift"));
    }

    #[test]
    fn detects_missing_element() {
        let report = audit_identity(
            &[
                PlatformFrames::new("ios", vec![frame("cta", 16.0, 0.0, 100.0, 50.0)]),
                PlatformFrames::new("android", vec![]),
            ],
            0.5,
        );
        assert!(report.violations.iter().any(|v| v.kind == "missing_element"));
    }

    #[test]
    fn detects_spacing_drift() {
        let ios = vec![
            frame("a", 16.0, 0.0, 100.0, 40.0),
            frame("b", 16.0, 60.0, 100.0, 40.0), // gap 60
        ];
        let android = vec![
            frame("a", 16.0, 0.0, 100.0, 40.0),
            frame("b", 16.0, 80.0, 100.0, 40.0), // gap 80 -> drift 20
        ];
        let report = audit_identity(
            &[
                PlatformFrames::new("ios", ios),
                PlatformFrames::new("android", android),
            ],
            0.5,
        );
        assert!(report.violations.iter().any(|v| v.kind == "spacing_drift"));
    }

    #[test]
    fn detects_alignment_drift_near_miss() {
        // Second element 0.8pt off the first: within 2x tol (1.0) but past tol (0.5).
        let els = vec![
            frame("first", 16.0, 0.0, 100.0, 40.0),
            frame("second", 16.8, 50.0, 100.0, 40.0),
        ];
        let report = audit_identity(&[PlatformFrames::new("ios", els)], 0.5);
        assert!(report.violations.iter().any(|v| v.kind == "alignment_drift"));
    }

    #[test]
    fn intentional_distinct_column_is_not_flagged() {
        // 40pt indent is a deliberate column, far past 2x tol: no alignment_drift.
        let els = vec![
            frame("first", 16.0, 0.0, 100.0, 40.0),
            frame("indented", 56.0, 50.0, 100.0, 40.0),
        ];
        let report = audit_identity(&[PlatformFrames::new("ios", els)], 0.5);
        assert!(!report.violations.iter().any(|v| v.kind == "alignment_drift"));
    }

    #[test]
    fn detects_small_touch_target() {
        let els = vec![frame("tap", 16.0, 0.0, 40.0, 30.0).interactive()];
        let report = audit_identity(&[PlatformFrames::new("ios", els)], 0.5);
        assert!(
            report
                .violations
                .iter()
                .any(|v| v.kind == "small_touch_target")
        );
    }

    #[test]
    fn empty_platforms_fail_cleanly() {
        let report = audit_identity(&[], 0.5);
        assert!(!report.passed);
        assert_eq!(report.reference_element_count, 0);
    }
}
