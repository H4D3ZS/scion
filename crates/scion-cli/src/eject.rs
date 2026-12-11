//! `scion ui eject <component>`: copies a component's full source into the app as
//! `src/ui/<component>.rs` (registered in `src/ui/mod.rs`) so it can be edited directly.
//!
//! Templates are the real component sources: the kit components are the very files `scion-ui`
//! compiles (written only against the public prelude), and `button` / `product_card` are
//! standalone ports. Ejecting strips the template's test module and stamps an ownership note.

use std::fmt;
use std::path::{Path, PathBuf};

/// `(name, source)` for every ejectable component.
pub const COMPONENTS: &[(&str, &str)] = &[
    ("accordion", include_str!("../bundled/kit/accordion.rs")),
    ("breadcrumb", include_str!("../bundled/kit/breadcrumb.rs")),
    ("button", include_str!("eject_templates/button.rs")),
    ("command_palette", include_str!("../bundled/kit/command_palette.rs")),
    ("data_table", include_str!("../bundled/kit/data_table.rs")),
    ("navigation_bar", include_str!("../bundled/kit/navigation_bar.rs")),
    ("popover", include_str!("../bundled/kit/popover.rs")),
    ("product_card", include_str!("eject_templates/product_card.rs")),
];

/// Alternative names accepted by [`eject`].
const ALIASES: &[(&str, &str)] = &[("dropdown_menu", "popover"), ("command", "command_palette"), ("table", "data_table"), ("nav_bar", "navigation_bar")];

/// Why an ejection failed.
#[derive(Debug, PartialEq, Eq)]
pub enum EjectError {
    /// No component by that name.
    Unknown(String),
    /// The target file exists and `force` was not set.
    Exists(PathBuf),
    /// A filesystem error.
    Io(String),
}

impl fmt::Display for EjectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown(name) => {
                let names: Vec<&str> = COMPONENTS.iter().map(|(n, _)| *n).collect();
                write!(f, "unknown component `{name}`; available: {}", names.join(", "))
            }
            Self::Exists(path) => write!(f, "{} already exists (pass --force to overwrite)", path.display()),
            Self::Io(e) => write!(f, "{e}"),
        }
    }
}

/// What [`eject`] wrote.
#[derive(Debug, PartialEq, Eq)]
pub struct Ejected {
    /// Canonical component name.
    pub component: String,
    /// The written source file.
    pub file: PathBuf,
    /// Whether `src/ui/mod.rs` gained a `pub mod` line.
    pub registered: bool,
    /// Whether the crate root still needs `mod ui;`.
    pub needs_mod_ui: bool,
}

/// Normalizes `name` (`command-palette`, `CommandPalette` → `command_palette`) and resolves aliases.
#[must_use]
pub fn resolve(name: &str) -> Option<&'static str> {
    let mut snake = String::new();
    for (i, ch) in name.trim().chars().enumerate() {
        if ch.is_ascii_uppercase() {
            if i > 0 && !snake.ends_with('_') {
                snake.push('_');
            }
            snake.push(ch.to_ascii_lowercase());
        } else if ch == '-' || ch == ' ' {
            snake.push('_');
        } else {
            snake.push(ch);
        }
    }
    let snake = ALIASES.iter().find(|(a, _)| *a == snake).map_or(snake.as_str(), |(_, t)| t).to_string();
    COMPONENTS.iter().find(|(n, _)| *n == snake).map(|(n, _)| *n)
}

/// The ejected source for `component`: the template without its test module, with an
/// ownership note after the title line, importing from `facade` (`"scion"` or `"scion_ui"`).
#[must_use]
pub fn ejected_source(component: &str, source: &str, facade: &str) -> String {
    let body = source.find("\n#[cfg(test)]").map_or(source, |i| &source[..=i]);
    let mut lines = body.lines();
    let title = lines.next().unwrap_or_default();
    let rest = lines.collect::<Vec<_>>().join("\n").replace("scion_ui::", &format!("{facade}::"));
    format!(
        "{title}\n//!\n//! Ejected from scion {} by `scion ui eject {component}`: this file is yours now; edit it\n//! freely. It only uses the public `{facade}` API, so library upgrades will not overwrite it.\n{}\n",
        env!("CARGO_PKG_VERSION"),
        rest.trim_end()
    )
}

/// The crate an app at `root` imports Scion through: the umbrella `scion` crate unless its
/// manifest only names the `scion-ui` facade.
#[must_use]
pub fn app_facade(root: &Path) -> &'static str {
    let manifest = std::fs::read_to_string(root.join("Cargo.toml")).unwrap_or_default();
    let umbrella = manifest.lines().any(|l| {
        let l = l.trim_start();
        l.starts_with("scion =")
            || l.starts_with("scion.")
            || l == "[dependencies.scion]"
            || l.starts_with("scion-framework =")
            || l.starts_with("scion-framework.")
            || l == "[dependencies.scion-framework]"
    });
    if !umbrella && manifest.contains("scion-ui") { "scion_ui" } else { "scion" }
}

/// Ejects `name` into the Cargo project at `root`.
///
/// # Errors
/// [`EjectError`] for an unknown component, an existing file without `force`, or I/O failure.
pub fn eject(root: &Path, name: &str, force: bool) -> Result<Ejected, EjectError> {
    let component = resolve(name).ok_or_else(|| EjectError::Unknown(name.to_string()))?;
    let source = COMPONENTS.iter().find(|(n, _)| *n == component).map(|(_, s)| *s).unwrap_or_default();
    let ui_dir = root.join("src").join("ui");
    let file = ui_dir.join(format!("{component}.rs"));
    if file.exists() && !force {
        return Err(EjectError::Exists(file));
    }
    let io = |e: std::io::Error| EjectError::Io(e.to_string());
    std::fs::create_dir_all(&ui_dir).map_err(io)?;
    std::fs::write(&file, ejected_source(component, source, app_facade(root))).map_err(io)?;
    let mod_rs = ui_dir.join("mod.rs");
    let existing = std::fs::read_to_string(&mod_rs).unwrap_or_else(|_| "//! App-owned UI components (`scion ui eject`).\n".to_string());
    let line = format!("pub mod {component};");
    let registered = !existing.lines().any(|l| l.trim() == line);
    if registered {
        let mut updated = existing.trim_end().to_string();
        updated.push('\n');
        updated.push_str(&line);
        updated.push('\n');
        std::fs::write(&mod_rs, updated).map_err(io)?;
    }
    let declares_ui = ["main.rs", "lib.rs"].iter().any(|f| {
        std::fs::read_to_string(root.join("src").join(f))
            .is_ok_and(|s| s.lines().any(|l| matches!(l.trim(), "mod ui;" | "pub mod ui;")))
    });
    Ok(Ejected { component: component.to_string(), file, registered, needs_mod_ui: !declares_ui })
}

/// `scion ui <list | eject <component> [--force] [--path <dir>]>`; returns the exit code.
#[must_use]
pub fn run(args: &[String]) -> i32 {
    match args.first().map(String::as_str) {
        Some("list") => {
            for (name, _) in COMPONENTS {
                println!("{name}");
            }
            0
        }
        Some("eject") => {
            let Some(name) = args.get(1).filter(|a| !a.starts_with("--")) else {
                eprintln!("usage: scion ui eject <component> [--force] [--path <project>]");
                return 2;
            };
            let force = args.iter().any(|a| a == "--force");
            let root = args
                .iter()
                .position(|a| a == "--path")
                .and_then(|i| args.get(i + 1))
                .map_or_else(|| PathBuf::from("."), PathBuf::from);
            match eject(&root, name, force) {
                Ok(done) => {
                    println!("ejected {} -> {}", done.component, done.file.display());
                    if done.needs_mod_ui {
                        println!("add `mod ui;` to src/main.rs, then `use crate::ui::{0}::*;`", done.component);
                    }
                    0
                }
                Err(e) => {
                    eprintln!("scion ui eject: {e}");
                    1
                }
            }
        }
        _ => {
            eprintln!("usage: scion ui <list | eject <component> [--force] [--path <project>]>");
            2
        }
    }
}
