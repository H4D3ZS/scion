//! Every `scion new --template` starter passes the same gate as the gallery: zero overflow,
//! named controls of at least 44pt, and WCAG text contrast, on every tab, light and dark, at
//! 320 / 375 / 430 / 768pt. The template sources are included verbatim from `crates/scion-cli/templates/`.

mod common;

use common::{Harness, WIDTHS, viewport};
use scion_ui::prelude::*;

mod blank {
    include!("../../../crates/scion-cli/templates/blank.rs");
}
mod commerce {
    include!("../../../crates/scion-cli/templates/commerce.rs");
}
mod social {
    include!("../../../crates/scion-cli/templates/social.rs");
}
mod dashboard {
    include!("../../../crates/scion-cli/templates/dashboard.rs");
}

/// What `scion verify` calls `word_broken`, which it fails a new app for.
fn broken_words(h: &Harness) -> Vec<String> {
    let vp = h.rt.viewport();
    let mut measurer = MockTextMeasurer::new();
    let mut broken = Vec::new();
    for (id, node) in h.rt.nodes().filter(|(id, n)| matches!(n.kind, WidgetKind::Text | WidgetKind::Button) && !h.hidden(*id)) {
        let (Some(text), Some(frame)) = (node.text.as_deref(), h.layout.frame(id)) else { continue };
        let traits = TextTraits::parse(node.text_style.font_family.as_deref());
        if traits.max_lines == 1 || traits.rich || frame.width <= 0.0 {
            continue;
        }
        let size = node.resolved_font_size(&vp) * traits.effective_font_scale(vp.font_scale);
        for word in text.split_whitespace().filter(|word| !word.contains(['-', '/', '@', '_'])) {
            let wide = measurer.measure_with_traits(word, size, node.text_style.weight, traits, None).0;
            if wide > frame.width + 0.5 && wide <= vp.usable_width() - 32.0 {
                broken.push(format!("`{word}` of {text:?} needs {wide:.0} and has {:.0}", frame.width));
            }
        }
    }
    broken
}

fn audit(name: &str, build: fn(&mut Runtime), canvas: fn(bool) -> u32, tabs: &[&str]) {
    let mut violations = Vec::new();
    for dark in [false, true] {
        for width in WIDTHS {
            let mut h = Harness::mount(viewport(width, dark), canvas(dark), build);
            for tab in tabs {
                assert!(
                    h.tap(tab, A11yRole::Tab),
                    "{name}: no `{tab}` tab at {width}pt (dark={dark})"
                );
                violations.extend(h.audit(&format!(
                    "{name}/{}/{width}pt/{tab}",
                    if dark { "dark" } else { "light" }
                )));
            }
        }
    }
    for (width, font_scale) in [(320.0, 1.0), (320.0, 1.5), (320.0, 2.0), (393.0, 3.1), (834.0, 2.0)] {
        let mut h = Harness::mount(Viewport { font_scale, ..viewport(width, false) }, canvas(false), build);
        for tab in tabs {
            assert!(h.tap(tab, A11yRole::Tab), "{name}: no `{tab}` tab at {width}pt, {font_scale}x");
            violations.extend(broken_words(&h).into_iter().map(|word| format!("{name}/{width}pt/{font_scale}x/{tab}: {word}")));
        }
    }
    let n = violations.len();
    violations.truncate(30);
    assert!(n == 0, "{n} violations:\n{}", violations.join("\n"));
}

#[test]
fn blank_template_is_clean() {
    audit("blank", blank::build_app, |d| Theme::for_mode(d).surface, &["Home", "Explore", "Profile"]);
}

#[test]
fn commerce_template_is_clean() {
    audit(
        "commerce",
        commerce::build_app,
        |d| Preset::Editorial.theme(d).surface,
        &["Shop", "Search", "Bag", "Account"],
    );
}

#[test]
fn social_template_is_clean() {
    audit(
        "social",
        social::build_app,
        |d| Preset::Social.theme(d).surface,
        &["Feed", "Explore", "Inbox", "Profile"],
    );
}

#[test]
fn dashboard_template_is_clean() {
    audit(
        "dashboard",
        dashboard::build_app,
        |d| Preset::Fintech.theme(d).surface,
        &["Overview", "Activity", "Accounts", "Settings"],
    );
}
