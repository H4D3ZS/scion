//! `scion new <name>` — Minimal Safe Rust project scaffolding with `.mcp.json`.

use std::fs;
use std::path::{Path, PathBuf};

/// Result of scaffolding a new Project Scion application.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScaffoldResult {
    /// Root directory of the newly created project.
    pub root: PathBuf,
    /// List of created relative file paths.
    pub files: Vec<String>,
}

/// Scaffolds a minimal 3-file Safe Rust Project Scion application (`Cargo.toml`,
/// `src/lib.rs`, `src/main.rs`) plus `.mcp.json` pre-wired to `scion mcp`.
///
/// Generates zero Xcode, Gradle, Swift, or Kotlin files.
pub fn scaffold_project(parent_dir: &Path, name: &str) -> Result<ScaffoldResult, String> {
    validate_package_name(name)?;

    let root = parent_dir.join(name);
    if root.exists() {
        return Err(format!("destination '{}' already exists", root.display()));
    }

    let lib_ident = name.replace('-', "_");
    let src_dir = root.join("src");
    fs::create_dir_all(&src_dir)
        .map_err(|e| format!("failed to create {}: {e}", src_dir.display()))?;

    let cargo_toml = format!(
        r#"[package]
name = "{name}"
version = "0.1.0"
edition = "2024"

[lib]
name = "{lib_ident}"
crate-type = ["cdylib", "rlib"]

[dependencies]
scion-ui = "0.1"
"#
    );

    let lib_rs = format!(
        r#"//! `{name}` — Project Scion application (100% Safe Rust, zero transpilation).

#![deny(unsafe_code)]

use scion_ui::prelude::*;

/// Constructs the root UI tree for `{name}` using `Theme`, `PageScaffold`, `TabDock`, and
/// responsive first-party components.
pub fn build_app(rt: &mut Runtime) {{
    let vp = rt.viewport();
    let theme = Theme::for_mode(vp.dark_mode);
    let count = rt.create_signal(0i32);
    let active_tab = rt.create_signal(0usize);
    let filter_tab = rt.create_signal(0usize);
    let query = rt.create_signal(String::new());
    let alerts_enabled = rt.create_signal(true);

    rt.build(move |cx| {{
        PageScaffold::new(theme).mount_with_footer(
            cx,
            move |cx| {{
                // Tab 0: Home dashboard.
                cx.vstack(move |cx| {{
                    app_bar(cx, "{name}", theme, None::<fn()>);

                    StatusBanner::info("Running on authentic OS primitives via scion-ui.", theme)
                        .title("Ready")
                        .mount(cx);

                    ResponsiveGrid::columns(1, 2, 3).gap(theme.m).mount_items(
                        cx,
                        &[
                            ("Status", "Online", "Healthy"),
                            ("Layout", cx.responsive("Compact", "Medium", "Expanded"), "Responsive"),
                        ],
                        |cx, _, (label, value, caption)| {{
                            StatTile::new(*label, *value, theme)
                                .caption(*caption)
                                .mount(cx);
                        }},
                    );

                    card(cx, theme, move |cx| {{
                        cx.reactive_text(move || format!("Taps: {{}}", count.get()))
                            .tag("counter")
                            .font_size(theme.title)
                            .font_weight(700)
                            .text_color(theme.ink);

                        cx.hstack(move |cx| {{
                            button(cx, "Increment (+1)", ButtonVariant::Primary, theme)
                                .tag("increment")
                                .width(Dimension::Auto)
                                .flex_grow(1.0)
                                .min_width(Dimension::Px(0.0))
                                .on_tap(move || count.update(|n| *n += 1));

                            button(cx, "Reset", ButtonVariant::Secondary, theme)
                                .width(Dimension::Auto)
                                .flex_grow(1.0)
                                .min_width(Dimension::Px(0.0))
                                .on_tap(move || count.set(0));
                        }})
                        .gap(theme.s)
                        .width(Dimension::Percent(100.0));
                    }});
                }})
                .gap(theme.m)
                .width(Dimension::Percent(100.0))
                .reactive(move |patch| patch.set_hidden(active_tab.get() != 0));

                // Tab 1: Responsive catalog / explore view.
                cx.vstack(move |cx| {{
                    app_bar(cx, "Explore", theme, None::<fn()>);
                    search_field(cx, "Search items...", query, theme);
                    segmented_control(cx, &["All", "Featured", "New"], filter_tab, theme);

                    ResponsiveGrid::with_min_width(150.0).gap(theme.m).mount_items(
                        cx,
                        &[("Starter Kit", "$0.00"), ("Pro Pack", "$29.00")],
                        |cx, _, (title, price)| {{
                            ProductCard::new(*title, *price, theme)
                                .artwork_symbol("sparkles", theme.accent)
                                .badge("SCION", theme.ink, theme.accent_ink)
                                .mount(cx, || {{}}, |_| {{}}, |_| {{}});
                        }},
                    );
                }})
                .gap(theme.m)
                .width(Dimension::Percent(100.0))
                .reactive(move |patch| patch.set_hidden(active_tab.get() != 1));

                // Tab 2: Settings / profile view.
                cx.vstack(move |cx| {{
                    app_bar(cx, "Profile", theme, None::<fn()>);
                    card(cx, theme, move |cx| {{
                        cx.hstack(move |cx| {{
                            avatar(cx, "S", 48.0, theme);
                            cx.vstack(move |cx| {{
                                cx.text("Scion Developer")
                                    .font_size(theme.body)
                                    .font_weight(700)
                                    .text_color(theme.ink);
                                cx.text("100% Safe Rust")
                                    .font_size(theme.meta)
                                    .text_color(theme.ink_secondary);
                            }})
                            .gap(theme.xs)
                            .flex_grow(1.0);
                        }})
                        .align_items(Align::Center)
                        .gap(theme.m)
                        .width(Dimension::Percent(100.0));

                        divider(cx, theme);
                        toggle_switch(cx, "Push notifications", alerts_enabled, theme);
                    }});
                    list_row(cx, "book.fill", "Documentation", theme).on_tap(|| {{}});
                }})
                .gap(theme.m)
                .width(Dimension::Percent(100.0))
                .reactive(move |patch| patch.set_hidden(active_tab.get() != 2));
            }},
            move |cx| {{
                TabDock::new(
                    &[
                        ("house.fill", "Home"),
                        ("square.grid.2x2.fill", "Explore"),
                        ("person.fill", "Profile"),
                    ],
                    theme,
                )
                .mount(
                    cx,
                    move |i| active_tab.get() == i,
                    move |i| active_tab.set(i),
                );
            }},
        );
    }});
}}

scion_ui::android_entry!(build_app);
"#
    );

    let main_rs = format!(
        r#"//! Executable entry point for iOS and desktop headless preview.

#![forbid(unsafe_code)]

use {lib_ident}::build_app;
use scion_ui::prelude::*;

fn main() {{
    run_app(build_app);
}}
"#
    );

    let mcp_json = r#"{
  "mcpServers": {
    "scion": {
      "command": "scion",
      "args": ["mcp"],
      "env": {
        "CARGO_TARGET_DIR": "~/.scion/cache/target"
      }
    }
  }
}
"#;

    let files = [
        ("Cargo.toml", cargo_toml),
        ("src/lib.rs", lib_rs),
        ("src/main.rs", main_rs),
        (".mcp.json", mcp_json.to_string()),
    ];

    let mut created = Vec::with_capacity(files.len());
    for (rel, content) in files {
        let path = root.join(rel);
        fs::write(&path, content)
            .map_err(|e| format!("failed to write {}: {e}", path.display()))?;
        created.push(rel.to_string());
    }

    Ok(ScaffoldResult {
        root,
        files: created,
    })
}

fn validate_package_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("project name must not be empty".to_string());
    }
    let valid = name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        && name.chars().next().is_some_and(|c| c.is_ascii_alphabetic());
    if !valid {
        return Err(format!(
            "invalid project name '{name}': must start with a letter and contain only [a-zA-Z0-9_-]"
        ));
    }
    Ok(())
}
