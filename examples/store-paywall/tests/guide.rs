//! Compiles and runs the recipe `purchases` of the guide. It is `rust,ignore` there because the crate of the
//! guide's doctests does not depend on the store.
#![allow(missing_docs, reason = "the recipe is shown to readers as written")]

// recipe
use scion::prelude::*;
use scion_plugin_store::{Paywall, Store};

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Shadcn.resolve(cx);
        // Once, at the top, and not in the paywall: a purchase of yesterday arrives when the app starts.
        let store = Store::selling(cx, include_str!("../scion.toml"));
        PageScaffold::new(theme).mount(cx, move |cx| {
            Paywall::new("pro", theme)
                .title("Free delivery on every order")
                .link("Terms", || { /* sdk::browser::open("https://example.com/terms", BrowserOptions::default()) */ })
                .link("Privacy", || { /* the same */ })
                .mount(cx, &store);
        });
    });
}
// end of recipe

#[test]
fn the_guide_shows_this_recipe() {
    let source = include_str!("guide.rs");
    let recipe = source.split_once("// recipe\n").and_then(|(_, rest)| rest.split_once("// end of recipe")).map(|(recipe, _)| recipe).unwrap();
    let guide = include_str!("../../../ai/SKILL.md");
    assert!(guide.contains(&format!("```rust,ignore\n{recipe}```")), "the guide and this file differ");
}

/// The paywall opens with what it sells, or says why it cannot. It is never an empty screen.
#[test]
fn the_paywall_of_the_recipe_shows_its_title() {
    let mut rt = Runtime::new();
    build_app(&mut rt);
    for _ in 0..4 {
        rt.flush_mutations();
    }
    assert!(rt.nodes().any(|(_, node)| node.text.as_deref() == Some("Free delivery on every order")));
}
