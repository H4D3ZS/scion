//! Compiles and runs the recipe `widgets` of the guide. It is `rust,ignore` there because a doctest cannot ask for
//! the feature it needs.
#![cfg(all(not(target_arch = "wasm32"), feature = "sdk-app-group"))]
#![allow(missing_docs, reason = "the recipe is shown to readers as written")]

// recipe
use scion::prelude::*;
use scion::sdk::app_group;

/// What the widget shows.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub struct NextDelivery {
    /// The first line.
    pub title: String,
    /// The second line.
    pub detail: String,
    /// Where a tap leads: a deep link of the app.
    pub link: Option<String>,
}

/// Gives the widget what it shows from now on. `Failure::Unsupported` on Android.
pub fn show_next_delivery(order: u32, when: &str) -> Result<(), Failure> {
    let next = NextDelivery {
        title: format!("Order {order}"),
        detail: format!("Arrives {when}"),
        link: Some(format!("shop://order/{order}")),
    };
    app_group::show("next-delivery", &next)
}
// end of recipe

#[test]
fn the_guide_shows_this_recipe() {
    let source = include_str!("widget_recipe.rs");
    let recipe = source.split_once("// recipe\n").and_then(|(_, rest)| rest.split_once("// end of recipe")).map(|(recipe, _)| recipe).unwrap();
    let guide = include_str!("../bundled/SKILL.md");
    assert!(guide.contains(&format!("```rust,ignore\n{recipe}```")), "the guide and this file differ");
}

#[test]
fn where_there_is_no_widget_the_app_hears_it() {
    assert!(show_next_delivery(42, "at 18:00").is_err());
}
