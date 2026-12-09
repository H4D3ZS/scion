//! `scion new --template <blank|commerce|social|dashboard>` starter templates.
//!
//! Each template is a plain, compile-checked Rust source file under `crates/scion-cli/templates/`
//! wired to `Theme` presets, `PageScaffold`, adaptive navigation, and premade `scion_ui` blocks.
//! The gallery's multi-viewport audit mounts every template at phone and tablet widths, so a
//! freshly scaffolded app is overflow-free, 44pt-accessible, and WCAG-legible on day one.

/// Placeholder replaced with the project name in template sources.
pub const APP_NAME_PLACEHOLDER: &str = "__SCION_APP_NAME__";

/// A `scion new` starter template.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Template {
    /// Clean flagship starter (default): Theme, PageScaffold, TabDock, responsive components.
    #[default]
    Blank,
    /// Editorial storefront: hero carousel, listing grid, bag, order tracking.
    Commerce,
    /// Social feed: composer, stories, posts, inbox, profile.
    Social,
    /// Fintech / SaaS dashboard: KPI cards, ledger, goals, settings.
    Dashboard,
}

impl Template {
    /// Every template, default first.
    pub const ALL: [Self; 4] = [Self::Blank, Self::Commerce, Self::Social, Self::Dashboard];

    /// CLI name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Blank => "blank",
            Self::Commerce => "commerce",
            Self::Social => "social",
            Self::Dashboard => "dashboard",
        }
    }

    /// Parses a CLI name (case-insensitive).
    pub fn parse(name: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|t| t.name().eq_ignore_ascii_case(name))
            .ok_or_else(|| {
                format!(
                    "unknown template '{name}' (expected one of: {})",
                    Self::ALL.map(Self::name).join(", ")
                )
            })
    }

    /// Raw template source (with [`APP_NAME_PLACEHOLDER`]).
    #[must_use]
    pub const fn source(self) -> &'static str {
        match self {
            Self::Blank => include_str!("../templates/blank.rs"),
            Self::Commerce => include_str!("../templates/commerce.rs"),
            Self::Social => include_str!("../templates/social.rs"),
            Self::Dashboard => include_str!("../templates/dashboard.rs"),
        }
    }

    /// The complete `src/lib.rs` for a project called `name`.
    #[must_use]
    pub fn lib_rs(self, name: &str) -> String {
        format!(
            "//! `{name}` — Project Scion application (100% Safe Rust, zero transpilation).\n\
             //! Scaffolded from the `{template}` template.\n\n\
             #![deny(unsafe_code)]\n\n\
             {body}\n\
             scion_ui::android_entry!(build_app);\n",
            template = self.name(),
            body = self.source().replace(APP_NAME_PLACEHOLDER, name),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_renders_every_template() {
        assert_eq!(Template::parse("Commerce"), Ok(Template::Commerce));
        assert!(Template::parse("nope").is_err());
        assert_eq!(Template::default(), Template::Blank);
        for t in Template::ALL {
            let lib = t.lib_rs("acme-app");
            assert!(lib.contains("pub fn build_app(rt: &mut Runtime)"), "{t:?}");
            assert!(lib.contains("android_entry!(build_app)"), "{t:?}");
            assert!(!lib.contains(APP_NAME_PLACEHOLDER), "{t:?}");
            assert!(lib.contains("acme-app"), "{t:?}");
            assert!(!lib.contains("unsafe {"), "{t:?}");
        }
    }
}
