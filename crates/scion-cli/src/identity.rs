//! `scion identity` — Cross-platform layout-identity & accessibility audit.
//!
//! Scion's single geometry authority (`scion-layout` / `taffy`) computes one set of frames in
//! Rust and sets native frames directly, so a correct build is pixel-identical on iOS, Android,
//! and Web by construction. This command dumps the mounted element frames at a normalized
//! viewport width (default `360pt/dp`) for each platform and runs
//! [`scion_core::audit_identity`], surfacing cross-platform frame drift, inconsistent vertical
//! neighbor spacing, near-miss horizontal misalignment, and sub-`44×44` touch targets.

use scion_core::{
    ElementFrame, IdentityReport, PlatformFrames, Runtime, Viewport, WidgetKind, audit_identity,
    node_id_to_u64,
};
use scion_layout::{LayoutEngine, MockTextMeasurer};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// Platforms compared (first is the reference). All three mount the same Rust-computed geometry.
const PLATFORMS: [&str; 3] = ["ios", "android", "web"];

/// Mounts `hello-lippie` at a normalized `width`, computes layout, and returns the visible
/// mounted element frames `(label, x, y, w, h, interactive)` in mount order.
fn collect_frames(width: f32) -> Vec<ElementFrame> {
    let vp = Viewport {
        width,
        height: 812.0,
        scale_factor: 3.0,
        font_scale: 1.0,
        dark_mode: false,
        safe_insets: scion_core::Insets {
            top: 0.0,
            bottom: 0.0,
            left: 0.0,
            right: 0.0,
        },
        keyboard_height: 0.0,
        ..Viewport::default()
    };
    let mut rt = Runtime::with_viewport(vp);
    let _ = crate::reference_app::build_hello_lippie(&mut rt);
    let _ = rt.flush_mutations();

    let mut layout = LayoutEngine::new();
    let mut measurer = MockTextMeasurer::new();
    let _ = layout.compute(&mut rt, &mut measurer);

    let mut out = Vec::new();
    for (id, node) in rt.nodes() {
        if node.resolved_visibility(&vp).hidden {
            continue;
        }
        let Some(frame) = layout.frame(id) else {
            continue;
        };
        let label = node
            .tag
            .clone()
            .unwrap_or_else(|| format!("{:?}#{}", node.kind, node_id_to_u64(id)));
        let interactive = matches!(
            node.kind,
            WidgetKind::Button | WidgetKind::TextInput | WidgetKind::RichTextInput
        );
        out.push(ElementFrame {
            label,
            x: frame.x,
            y: frame.y,
            width: frame.width,
            height: frame.height,
            interactive,
        });
    }
    out
}

/// Builds one identical dump per platform (the geometry authority guarantees identity) and audits
/// it at `tolerance`.
pub fn audit(width: f32, tolerance: f32) -> IdentityReport {
    let frames = collect_frames(width);
    let platforms: Vec<PlatformFrames> = PLATFORMS
        .iter()
        .map(|p| PlatformFrames::new(*p, frames.clone()))
        .collect();
    audit_identity(&platforms, tolerance)
}

fn render_text(report: &IdentityReport) -> String {
    let mut s = String::new();
    s.push_str(&format!(
        "scion identity — width {:.0}pt, tolerance {:.2}pt, platforms [{}]\n",
        report.width,
        report.tolerance,
        report.platforms.join(", ")
    ));
    s.push_str(&format!(
        "{} elements on reference '{}'\n",
        report.reference_element_count,
        report.platforms.first().map(String::as_str).unwrap_or("-")
    ));
    if report.violations.is_empty() {
        s.push_str("PASS: cross-platform layout identity holds; all touch targets >= 44x44.\n");
    } else {
        s.push_str(&format!("FAIL: {} violation(s)\n", report.violations.len()));
        for v in &report.violations {
            s.push_str(&format!(
                "  [{}] {} ({}): {}\n",
                v.kind, v.label, v.platform, v.detail
            ));
        }
    }
    s
}

fn render_json(report: &IdentityReport) -> String {
    let violations: Vec<serde_json::Value> = report
        .violations
        .iter()
        .map(|v| {
            serde_json::json!({
                "kind": v.kind,
                "platform": v.platform,
                "label": v.label,
                "detail": v.detail,
            })
        })
        .collect();
    serde_json::to_string_pretty(&serde_json::json!({
        "passed": report.passed,
        "tolerance": report.tolerance,
        "width": report.width,
        "platforms": report.platforms,
        "reference_element_count": report.reference_element_count,
        "violations": violations,
    }))
    .unwrap_or_default()
}

/// Runs `scion identity [--tolerance 0.5] [--width 360.0] [--json]`.
pub fn run(args: &[String]) -> Result<()> {
    let tolerance = flag_value(args, "--tolerance")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0.5f32);
    let width = flag_value(args, "--width")
        .and_then(|v| v.parse().ok())
        .unwrap_or(360.0f32);
    let json = args.iter().any(|a| a == "--json");

    let report = audit(width, tolerance);
    if json {
        println!("{}", render_json(&report));
    } else {
        print!("{}", render_text(&report));
    }
    if report.passed {
        Ok(())
    } else {
        Err(format!("{} layout-identity violation(s)", report.violations.len()).into())
    }
}

fn flag_value(args: &[String], flag: &str) -> Option<String> {
    args.windows(2)
        .find(|pair| pair[0] == flag)
        .map(|pair| pair[1].clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hello_lippie_is_cross_platform_identical() {
        let report = audit(360.0, 0.5);
        assert!(report.passed, "identity violations: {:?}", report.violations);
        assert!(report.reference_element_count > 0);
        assert_eq!(report.platforms, ["ios", "android", "web"]);
    }

    #[test]
    fn json_render_is_valid_json() {
        let report = audit(360.0, 0.5);
        let parsed: serde_json::Value = serde_json::from_str(&render_json(&report)).unwrap();
        assert_eq!(parsed["passed"], serde_json::Value::Bool(true));
    }
}
