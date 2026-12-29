//! Who an app is: the `[app]` table of `scion.toml`, which `scion dev`, `deploy` and `ship` all give
//! the packages they make.
//!
//! ```toml
//! [app]
//! name = "Trail Notes"
//! bundle_id = "com.example.trailnotes"
//! version = "1.2.0"
//! build = 7
//! icon = "icon.png"
//! splash_background = "#FFFFFF"
//! splash_dark_background = "#101418"
//! ```

use std::path::{Path, PathBuf};

use crate::scion_toml::ScionToml;
use crate::ship::{ShipOptions, ShipPlatform};

/// The largest version code Google Play takes.
const MAX_BUILD: u32 = 2_100_000_000;

const KEYS: [&str; 7] =
    ["name", "bundle_id", "version", "build", "icon", "splash_background", "splash_dark_background"];

/// The colour behind an app while it starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Splash {
    /// Red, green and blue in light mode.
    pub light: [u8; 3],
    /// Red, green and blue in dark mode.
    pub dark: [u8; 3],
}

/// The `[app]` table. What it leaves out is `None`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppIdentity {
    /// The name under the icon.
    pub name: Option<String>,
    /// Bundle identifier on iOS and application ID on Android.
    pub bundle_id: Option<String>,
    /// Marketing version.
    pub version: Option<String>,
    /// Build number, or version code on Android.
    pub build: Option<u32>,
    /// A square PNG of at least 1024 pixels.
    pub icon: Option<PathBuf>,
    /// The colour behind the app while it starts.
    pub splash: Option<Splash>,
}

impl AppIdentity {
    /// Reads `[app]` from the `scion.toml` in `project_root` for a package for `platform`. The errors
    /// name the setting that has to change.
    pub fn load(project_root: &Path, platform: ShipPlatform) -> Result<Self, String> {
        Self::from_toml(&ScionToml::load(project_root)?, project_root, platform)
            .map_err(|e| format!("{}: {e}", project_root.join("scion.toml").display()))
    }

    fn from_toml(config: &ScionToml, project_root: &Path, platform: ShipPlatform) -> Result<Self, String> {
        if let Some(unknown) = config.keys("app").find(|key| !KEYS.contains(key)) {
            return Err(format!("[app] has no setting `{unknown}`: it takes {}", KEYS.join(", ")));
        }
        let get = |key: &str| config.get(&format!("app.{key}"));
        let colour = |key: &str| get(key).map(|value| parse_colour(key, &value)).transpose();

        let bundle_id = get("bundle_id");
        if let Some(id) = &bundle_id {
            check_bundle_id(id, platform).map_err(|e| format!("[app] bundle_id: {e}"))?;
        }
        let version = get("version");
        if let Some(version) = &version {
            check_version(version, platform).map_err(|e| format!("[app] version: {e}"))?;
        }
        let build = get("build")
            .map(|value| {
                value.parse().ok().filter(|build| (1..=MAX_BUILD).contains(build)).ok_or_else(|| {
                    format!("[app] build: `{value}` has to be a whole number from 1 to {MAX_BUILD}")
                })
            })
            .transpose()?;
        let icon = get("icon").map(|path| project_root.join(path));
        if let Some(icon) = icon.as_ref().filter(|icon| !icon.is_file()) {
            return Err(format!("[app] icon: there is no file {}", icon.display()));
        }
        let splash = match (colour("splash_background")?, colour("splash_dark_background")?) {
            (Some(light), dark) => Some(Splash { light, dark: dark.unwrap_or(light) }),
            (None, Some(_)) => {
                return Err("[app] splash_dark_background needs a splash_background for light mode".to_string());
            }
            (None, None) => None,
        };
        Ok(Self { name: get("name"), bundle_id, version, build, icon, splash })
    }

    /// Gives `opts` everything that is set here.
    pub fn apply(self, opts: &mut ShipOptions) {
        opts.app_name = self.name.or(opts.app_name.take());
        opts.bundle_id = self.bundle_id.or(opts.bundle_id.take());
        opts.version = self.version.unwrap_or_else(|| std::mem::take(&mut opts.version));
        opts.build_number = self.build.unwrap_or(opts.build_number);
        opts.icon = self.icon.or(opts.icon.take());
        opts.splash = self.splash.or(opts.splash);
    }
}

/// Says what is wrong with `id` as the identifier of an app for `platform`.
pub fn check_bundle_id(id: &str, platform: ShipPlatform) -> Result<(), String> {
    let segments: Vec<&str> = id.split('.').collect();
    let fits = |segment: &&str| match platform {
        ShipPlatform::Ios => {
            !segment.is_empty() && segment.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        }
        ShipPlatform::Android => {
            segment.starts_with(|c: char| c.is_ascii_alphabetic())
                && segment.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        }
    };
    if segments.len() >= 2 && segments.iter().all(fits) {
        return Ok(());
    }
    let rule = match platform {
        ShipPlatform::Ios => "iOS takes letters, digits and hyphens",
        ShipPlatform::Android => "Android takes letters, digits and underscores, starting with a letter",
    };
    Err(format!(
        "`{id}` is not an app identifier: {rule}, in two or more parts with dots between them, such as \
         `com.example.trailnotes`"
    ))
}

fn check_version(version: &str, platform: ShipPlatform) -> Result<(), String> {
    let parts: Vec<&str> = version.split('.').collect();
    let is_number = |part: &&str| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit());
    // Android shows whatever it is given.
    if platform == ShipPlatform::Android || (parts.len() <= 3 && parts.iter().all(is_number)) {
        return Ok(());
    }
    Err(format!("the App Store takes up to three numbers with dots between them, such as 1.2.0, not `{version}`"))
}

fn parse_colour(key: &str, value: &str) -> Result<[u8; 3], String> {
    value
        .strip_prefix('#')
        .filter(|hex| hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()))
        .and_then(|hex| u32::from_str_radix(hex, 16).ok())
        .map(|rgb| {
            let [_, r, g, b] = rgb.to_be_bytes();
            [r, g, b]
        })
        .ok_or_else(|| format!("[app] {key}: `{value}` has to be a colour such as #1A7F5A"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(toml: &str, platform: ShipPlatform) -> Result<AppIdentity, String> {
        AppIdentity::from_toml(&ScionToml::parse(toml), Path::new(env!("CARGO_MANIFEST_DIR")), platform)
    }

    #[test]
    fn the_app_table_overrides_the_defaults_and_leaves_the_rest() {
        let toml = "[app]\nname = \"Trail Notes\"\nbundle_id = \"com.example.trails\"\nversion = \"1.2.0\"\n\
                    build = 7\nicon = \"Cargo.toml\"\nsplash_background = \"#1a7F5a\"\n";
        let mut opts = ShipOptions::new(ShipPlatform::Android, "trail-notes", PathBuf::from("."));
        parse(toml, ShipPlatform::Android).unwrap().apply(&mut opts);
        assert_eq!(opts.app_label(), "Trail Notes");
        assert_eq!(opts.resolved_bundle_id(), "com.example.trails");
        assert_eq!((opts.version.as_str(), opts.build_number), ("1.2.0", 7));
        assert!(opts.icon.is_some_and(|icon| icon.ends_with("Cargo.toml")));
        assert_eq!(opts.splash, Some(Splash { light: [0x1a, 0x7f, 0x5a], dark: [0x1a, 0x7f, 0x5a] }));

        let mut opts = ShipOptions::new(ShipPlatform::Android, "trail-notes", PathBuf::from("."));
        parse("[ota]\nx = 1\n", ShipPlatform::Android).unwrap().apply(&mut opts);
        assert_eq!(opts.app_label(), "TrailNotes");
        assert_eq!(opts.resolved_bundle_id(), "com.scion.trail_notes");
        assert_eq!((opts.version.as_str(), opts.build_number), ("0.1.0", 1));
    }

    #[test]
    fn a_setting_that_cannot_work_is_named() {
        use ShipPlatform::{Android, Ios};
        for (setting, platform, says) in [
            ("bundle_id = \"trails\"", Ios, "bundle_id"),
            ("bundle_id = \"com.example.trail-notes\"", Android, "underscores"),
            ("bundle_id = \"com.example.trail_notes\"", Ios, "hyphens"),
            ("version = \"1.0-beta\"", Ios, "1.0-beta"),
            ("build = 0", Android, "build"),
            ("build = \"one\"", Android, "build"),
            ("icon = \"nowhere.png\"", Ios, "nowhere.png"),
            ("splash_background = \"white\"", Ios, "white"),
            ("splash_dark_background = \"#000000\"", Ios, "splash_background"),
            ("title = \"Trails\"", Ios, "title"),
        ] {
            let error = parse(&format!("[app]\n{setting}\n"), platform).expect_err(setting);
            assert!(error.contains(says), "{setting}: {error}");
        }
        assert!(parse("[app]\nversion = \"1.0-beta\"\n", Android).is_ok());
    }
}
