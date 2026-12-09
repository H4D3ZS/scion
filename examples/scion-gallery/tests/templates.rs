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
