//! `scion ui eject`: every template compiles against `scion-ui` (each is included below as a
//! real module), and ejection writes, registers and protects files correctly.

use std::path::PathBuf;

use scion_cli::eject::{COMPONENTS, EjectError, app_facade, eject, ejected_source, resolve};

// Compile gate: these are the exact template sources `scion ui eject` copies. An ejected file is
// its template minus the `#[cfg(test)]` module, so each compiling here (tests included) means
// the ejected copy compiles against scion-ui too.
#[allow(dead_code, unused_imports)]
#[path = "../../scion-ui/src/kit/accordion.rs"]
mod tpl_accordion;
#[allow(dead_code, unused_imports)]
#[path = "../../scion-ui/src/kit/breadcrumb.rs"]
mod tpl_breadcrumb;
#[allow(dead_code, unused_imports)]
#[path = "../src/eject_templates/button.rs"]
mod tpl_button;
#[allow(dead_code, unused_imports)]
#[path = "../../scion-ui/src/kit/command_palette.rs"]
mod tpl_command_palette;
#[allow(dead_code, unused_imports)]
#[path = "../../scion-ui/src/kit/data_table.rs"]
mod tpl_data_table;
#[allow(dead_code, unused_imports)]
#[path = "../../scion-ui/src/kit/navigation_bar.rs"]
mod tpl_navigation_bar;
#[allow(dead_code, unused_imports)]
#[path = "../../scion-ui/src/kit/popover.rs"]
mod tpl_popover;
#[allow(dead_code, unused_imports)]
#[path = "../src/eject_templates/product_card.rs"]
mod tpl_product_card;

fn project() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("scion-eject-{}-{:?}", std::process::id(), std::thread::current().id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("src/main.rs"), "fn main() {}\n").unwrap();
    dir
}

#[test]
fn every_registered_component_has_a_compiled_template() {
    let names: Vec<&str> = COMPONENTS.iter().map(|(n, _)| *n).collect();
    assert_eq!(
        names,
        ["accordion", "breadcrumb", "button", "command_palette", "data_table", "navigation_bar", "popover", "product_card"],
        "add new components to the `templates` compile gate above"
    );
}

#[test]
fn ejected_templates_render_with_the_public_api() {
    let theme = scion_ui::prelude::Theme::material3(0x6750_A4FF);
    let mut rt = scion_ui::prelude::Runtime::new();
    let favorite = rt.create_signal(false);
    rt.build(|cx| {
        tpl_button::button(cx, "Save", tpl_button::Variant::Primary, theme);
        let product = tpl_product_card::Product { title: "Pegasus".into(), price: "$89".into(), was: Some("$129".into()), ..Default::default() };
        tpl_product_card::product_card(cx, &product, favorite, theme, || {}, || {});
    });
    assert!(rt.node_count() > 10);
}

#[test]
fn eject_writes_registers_and_hints() {
    let root = project();
    let done = eject(&root, "command-palette", false).expect("ejects");
    assert_eq!(done.component, "command_palette");
    let source = std::fs::read_to_string(&done.file).unwrap();
    assert!(source.starts_with("//! `CommandPalette`"));
    assert!(source.contains("Ejected from scion "));
    assert!(source.contains("use scion::prelude::*;"), "apps without a manifest get the umbrella crate");
    assert!(source.contains("pub fn command_palette<'a>("));
    assert!(!source.contains("#[cfg(test)]"), "test module stripped");
    assert!(done.registered && done.needs_mod_ui);
    let mod_rs = std::fs::read_to_string(root.join("src/ui/mod.rs")).unwrap();
    assert!(mod_rs.contains("pub mod command_palette;"));

    // A second component joins mod.rs once; `mod ui;` in main.rs clears the hint.
    std::fs::write(root.join("src/main.rs"), "mod ui;\nfn main() {}\n").unwrap();
    let second = eject(&root, "DataTable", false).unwrap();
    assert!(!second.needs_mod_ui);
    let again = eject(&root, "table", true).unwrap();
    assert!(!again.registered, "already registered");
    let mod_rs = std::fs::read_to_string(root.join("src/ui/mod.rs")).unwrap();
    assert_eq!(mod_rs.matches("pub mod data_table;").count(), 1);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn eject_protects_edits_and_rejects_unknown_names() {
    let root = project();
    eject(&root, "button", false).unwrap();
    assert!(matches!(eject(&root, "button", false), Err(EjectError::Exists(_))));
    assert!(eject(&root, "button", true).is_ok());
    let err = eject(&root, "carousel3000", false).unwrap_err();
    assert!(err.to_string().contains("available: accordion"));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn names_and_aliases_resolve() {
    assert_eq!(resolve("dropdown_menu"), Some("popover"));
    assert_eq!(resolve("ProductCard"), Some("product_card"));
    assert_eq!(resolve("navigation-bar"), Some("navigation_bar"));
    assert_eq!(resolve("nope"), None);
    let src = "//! Title.\n//! Body.\n\nuse scion_ui::prelude::*;\nfn a() {}\n\n#[cfg(test)]\nmod tests {}\n";
    let out = ejected_source("x", src, "scion");
    assert!(out.starts_with("//! Title.\n//!\n//! Ejected"));
    assert!(out.contains("fn a() {}") && !out.contains("mod tests"));
    assert!(out.contains("use scion::prelude::*;") && !out.contains("scion_ui::"));
    assert!(ejected_source("x", src, "scion_ui").contains("use scion_ui::prelude::*;"));
}

#[test]
fn ejected_code_imports_through_the_apps_own_scion_dependency() {
    let root = std::env::temp_dir().join(format!("scion-eject-facade-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("Cargo.toml"), "[dependencies]\nscion = { path = \"../scion/crates/scion\" }\n").unwrap();
    assert_eq!(app_facade(&root), "scion");
    let done = eject(&root, "accordion", false).expect("eject");
    let code = std::fs::read_to_string(done.file).unwrap();
    assert!(code.contains("use scion::prelude::*;"), "{code}");
    std::fs::write(root.join("Cargo.toml"), "[dependencies]\nscion-ui = { path = \"x\" }\n").unwrap();
    assert_eq!(app_facade(&root), "scion_ui");
    let _ = std::fs::remove_dir_all(root);
}
