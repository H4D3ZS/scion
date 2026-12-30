//! App extensions: targets of their own in the host project, inside the app.
//!
//! An extension is a program that iOS starts by itself, also while the app is closed. It has its own
//! bundle ID, profile and entitlements, and none of the app's code: its sources are Swift, in
//! `native/ios/extensions/<name>/` of a crate whose `scion-plugin.toml` has `[plugin] native = ["ios"]`.
//! `scion.toml` turns it on:
//!
//! ```toml
//! [ios.extensions.notify]
//! kind = "notification-service"            # or widget, live-activity, share
//! app_groups = ["group.com.example.app"]   # what it shares with the app; a widget and a share extension need one
//! state = "src/order.rs::Order"            # a widget and a live activity: the Rust struct they show
//! accepts = ["text", "url", "images"]      # a share extension: also "files"
//! ```
//!
//! The Swift type of `state` is made from the Rust one ([`shape`](super::shape)) whenever the project is written, and
//! so are the few files that every extension of a kind has. What is in `native/ios/extensions/` is the app's own.

use std::fs;
use std::path::{Path, PathBuf};

use super::{Objects, Reference, list, quote, shape, write_file};
use crate::plugin::{PluginManifest, has_native_half, merge_ios_entitlements};
use crate::release::ReleaseSettings;
use crate::scion_toml::ScionToml;
use crate::ship::{ShipOptions, generate_ios_privacy_manifest_for, xml_escape};

/// Where an extension's sources are, in the crate they belong to.
const SOURCES: &str = "native/ios/extensions";
const APP_GROUPS: &str = "com.apple.security.application-groups";
const PRIVACY: &str = "PrivacyInfo.xcprivacy";
/// The key of an `Info.plist` that names the App Group, in the app and in its extensions.
const GROUP_KEY: &str = "ScionAppGroup";

/// A kind of extension that a target can be generated for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExtensionKind {
    /// `UNNotificationServiceExtension`: may change a push before it is shown.
    NotificationService,
    /// A widget for the Home Screen and the Lock Screen.
    Widget,
    /// What draws a Live Activity on the Lock Screen and in the Dynamic Island.
    LiveActivity,
    /// The app in the share sheet of others.
    Share,
}

impl ExtensionKind {
    /// Every kind there is.
    pub const ALL: [Self; 4] = [Self::NotificationService, Self::Widget, Self::LiveActivity, Self::Share];

    /// What `kind =` calls it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::NotificationService => "notification-service",
            Self::Widget => "widget",
            Self::LiveActivity => "live-activity",
            Self::Share => "share",
        }
    }

    /// Reads `kind =`.
    ///
    /// # Errors
    /// With the kinds there are.
    pub fn parse(name: &str) -> Result<Self, String> {
        Self::ALL.into_iter().find(|kind| kind.name() == name).ok_or_else(|| {
            let known = Self::ALL.map(Self::name).join(", ");
            format!("kind '{name}' is unsupported; there are {known}")
        })
    }

    /// What iOS calls the place it plugs into.
    const fn point(self) -> &'static str {
        match self {
            Self::NotificationService => "com.apple.usernotifications.service",
            Self::Widget | Self::LiveActivity => "com.apple.widgetkit-extension",
            Self::Share => "com.apple.share-services",
        }
    }

    /// The Swift class that iOS makes an instance of, which the sources have to have. What is drawn with SwiftUI has
    /// `@main` instead.
    const fn principal_class(self) -> Option<&'static str> {
        match self {
            Self::NotificationService => Some("NotificationService"),
            Self::Share => Some("ShareViewController"),
            Self::Widget | Self::LiveActivity => None,
        }
    }

    /// The oldest iOS that starts it. An older one runs the app without it.
    const fn min_ios(self) -> Option<&'static str> {
        match self {
            Self::LiveActivity => Some("16.1"),
            _ => None,
        }
    }

    /// Whether what it does begins with something the app has put into an App Group, or ends there.
    const fn needs_group(self) -> bool {
        matches!(self, Self::Widget | Self::Share)
    }

    /// Whether it shows a Rust struct.
    const fn has_state(self) -> bool {
        matches!(self, Self::Widget | Self::LiveActivity)
    }

    /// The files that every extension of this kind has, written with the project.
    const fn support(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::NotificationService => &[],
            Self::Widget => &[("ScionShared.swift", SHARED), ("ScionWidget.swift", WIDGET_SUPPORT)],
            Self::LiveActivity => &[("ScionActivity.swift", ACTIVITY)],
            Self::Share => &[("ScionShared.swift", SHARED)],
        }
    }

    const fn frameworks(self) -> &'static [&'static str] {
        match self {
            Self::NotificationService => &["UserNotifications"],
            Self::Widget => &["SwiftUI", "WidgetKit"],
            Self::LiveActivity => &["ActivityKit", "SwiftUI", "WidgetKit"],
            Self::Share => &["UIKit", "UniformTypeIdentifiers"],
        }
    }
}

const SHARED: &str = include_str!("../../templates/extensions/ScionShared.swift");
const WIDGET_SUPPORT: &str = include_str!("../../templates/extensions/ScionWidget.swift");
/// Also in the adapter of the plugin `live-activities`: ActivityKit finds the drawing by the name of the type.
pub const ACTIVITY: &str = include_str!("../../templates/extensions/ScionActivity.swift");
const WIDGET: &str = include_str!("../../templates/extensions/Widget.swift.tmpl");
const LIVE_ACTIVITY: &str = include_str!("../../templates/extensions/LiveActivity.swift.tmpl");
const SHARE: &str = include_str!("../../templates/extensions/ShareViewController.swift");

/// The Rust struct that a new widget or Live Activity begins with.
const STATE: &str = r#"//! What the {{what}} `{{name}}` shows. Scion makes the Swift type from this one, so it has only what Swift reads the
//! same way: text, numbers, bool, `Option`, `Vec`, and structs and plain enums of this file.

use serde::Serialize;

/// What it shows.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct {{State}} {
    /// The first line.
    pub title: String,
    /// The second line.
    pub detail: String,
    /// Where a tap leads: a deep link of the app.
    pub link: Option<String>,
}
"#;

const NOTIFICATION_SERVICE: &str = include_str!("../../templates/extensions/NotificationService.swift");

/// One `[ios.extensions.<name>]` of an app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Extension {
    /// Its name: that of its target and product, and the last part of its bundle ID.
    pub name: String,
    /// What it is.
    pub kind: ExtensionKind,
    /// The App Groups it shares with the app.
    pub app_groups: Vec<String>,
    /// The Swift type of what it shows, made from the Rust one.
    state: Option<String>,
    /// What a share extension takes.
    accepts: Vec<String>,
    /// Its source files.
    pub sources: Vec<PathBuf>,
    /// A privacy manifest of its own beside them, if there is one.
    privacy: Option<PathBuf>,
}

/// The extensions that the app at `root` asks for.
pub fn load(root: &Path, package: &str) -> Result<Vec<Extension>, String> {
    let config = ScionToml::load(root)?;
    let mut names: Vec<&str> = config.keys("ios.extensions").filter_map(|key| Some(key.rsplit_once('.')?.0)).collect();
    names.dedup();
    let found: Vec<Extension> = names.into_iter().map(|name| read(root, package, &config, name)).collect::<Result<_, _>>()?;
    // They share one attributes type, by whose name iOS finds the drawing.
    let mut activities = found.iter().filter(|extension| extension.kind == ExtensionKind::LiveActivity);
    if let (Some(one), Some(other)) = (activities.next(), activities.next()) {
        return Err(format!(
            "scion.toml [ios.extensions.{}]: `{}` draws the app's Live Activities already, and iOS would not know which to \
             take; one extension draws all of them",
            other.name, one.name
        ));
    }
    Ok(found)
}

fn read(root: &Path, package: &str, config: &ScionToml, name: &str) -> Result<Extension, String> {
    let table = format!("ios.extensions.{name}");
    let fail = |why: String| format!("scion.toml [{table}]: {why}");
    check_name(name, package).map_err(&fail)?;
    if let Some(unknown) = config.keys(&table).find(|key| !SETTINGS.contains(key)) {
        return Err(fail(format!("unknown setting '{unknown}' (it takes {})", SETTINGS.join(", "))));
    }
    let kind = config.get(&format!("{table}.kind")).unwrap_or_default();
    let kind = ExtensionKind::parse(&kind).map_err(&fail)?;
    let app_groups = config.list(&format!("{table}.app_groups"));
    if let Some(group) = app_groups.iter().find(|group| !group.starts_with("group.")) {
        return Err(fail(format!("app group '{group}' has to start with 'group.'")));
    }
    if kind.needs_group() && app_groups.is_empty() {
        return Err(fail(format!("a {} shares a folder with the app: app_groups = [\"group.<bundle id>\"]", kind.name())));
    }
    let state = match config.get(&format!("{table}.state")) {
        Some(_) if !kind.has_state() => return Err(fail(format!("a {} shows no state", kind.name()))),
        Some(state) => {
            let (source, file, name) = shape::named(root, &state).map_err(|e| fail(format!("state '{state}': {e}")))?;
            Some(shape::swift(&source, file, name).map_err(&fail)?)
        }
        None if kind.has_state() => {
            return Err(fail(format!("a {} shows a Rust struct: state = \"src/{}.rs::{}\"", kind.name(), name.replace('-', "_"), shape::camel(name, true))));
        }
        None => None,
    };
    let mut accepts = config.list(&format!("{table}.accepts"));
    if kind != ExtensionKind::Share && !accepts.is_empty() {
        return Err(fail(format!("a {} is given nothing to accept", kind.name())));
    }
    if let Some(unknown) = accepts.iter().find(|what| ACCEPTS.iter().all(|(known, _)| known != what)) {
        return Err(fail(format!("accepts '{unknown}': there are {}", ACCEPTS.map(|(known, _)| known).join(", "))));
    }
    if kind == ExtensionKind::Share && accepts.is_empty() {
        accepts = vec!["text".to_string(), "url".to_string()];
    }

    let relative = config.get(&format!("{table}.sources")).unwrap_or_else(|| format!("{SOURCES}/{name}"));
    let dir = std::path::absolute(root.join(&relative)).map_err(|e| fail(e.to_string()))?;
    // `<crate>/native/ios/extensions/<name>`: the one place `scion check` lets Swift be.
    let owner = dir.ancestors().nth(4).filter(|owner| dir.parent() == Some(owner.join(SOURCES).as_path()));
    let owner = owner.ok_or_else(|| fail(format!("sources '{relative}' have to be in a crate's {SOURCES}/")))?;
    if !has_native_half(owner, "ios") {
        return Err(fail(no_native_half(owner)));
    }
    let mut sources: Vec<PathBuf> = fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "swift" || ext == "m"))
        .collect();
    sources.sort();
    if sources.is_empty() {
        return Err(fail(format!("no sources in {}; `scion open ios --new-extension {name}` writes the first", dir.display())));
    }
    let privacy = Some(dir.join(PRIVACY)).filter(|path| path.is_file());
    Ok(Extension { name: name.to_string(), kind, app_groups, state, accepts, sources, privacy })
}

const SETTINGS: [&str; 5] = ["kind", "app_groups", "sources", "state", "accepts"];

/// What a share extension can take, and what iOS calls it with the most of each.
const ACCEPTS: [(&str, &str); 4] = [
    ("text", "<key>NSExtensionActivationSupportsText</key>\n                <true/>"),
    ("url", "<key>NSExtensionActivationSupportsWebURLWithMaxCount</key>\n                <integer>1</integer>"),
    ("images", "<key>NSExtensionActivationSupportsImageWithMaxCount</key>\n                <integer>10</integer>"),
    ("files", "<key>NSExtensionActivationSupportsFileWithMaxCount</key>\n                <integer>10</integer>"),
];

/// Why `scion check` would refuse the sources of an extension in the crate at `owner`.
fn no_native_half(owner: &Path) -> String {
    format!(
        "{} may not hold native sources: its scion-plugin.toml needs `native = [\"ios\"]` under [plugin]",
        owner.display()
    )
}

/// `name` becomes a bundle ID, a file and a target beside those of the app.
fn check_name(name: &str, package: &str) -> Result<(), String> {
    let good = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    if !good {
        return Err(format!("'{name}' may only have letters, digits and '-'"));
    }
    if name == package || name == super::SCHEME {
        return Err(format!("'{name}' is the app itself"));
    }
    Ok(())
}

/// Refuses an app with extensions on a path that would leave them out without a word: Scion's own
/// packager makes one bundle, and signs no other.
pub fn refuse_without_xcode(opts: &ShipOptions) -> Result<(), String> {
    match load(&opts.project_root, &opts.package)?.first() {
        None => super::intents::refuse_without_xcode(&opts.project_root),
        Some(extension) => Err(format!(
            "unsupported: the app extension '{}' is a target of its own, which only Xcode builds and signs; use \
             `scion ship --stage post-dev` with [ios] team_id and no certificate file, or `scion open ios`",
            extension.name
        )),
    }
}

/// What a development build of the app at `root` says when it leaves its extensions out: it is one bundle
/// around one binary, and an app that is being worked on may go on without them.
pub fn left_out(root: &Path, package: &str) -> Result<Option<String>, String> {
    let names: Vec<String> = load(root, package)?.into_iter().map(|extension| extension.name).collect();
    let extensions = (!names.is_empty()).then(|| {
        format!("not in this build: app extension {}. Only a build with Xcode has it: `scion open ios`", names.join(", "))
    });
    let notes: Vec<String> = extensions.into_iter().chain(super::intents::left_out(root)?).collect();
    Ok((!notes.is_empty()).then(|| notes.join("\n")))
}

/// `plugins`, and the App Groups that `extensions` share with the app: a group works only if both are
/// signed for it.
pub(super) fn with_app_groups(mut plugins: Vec<PluginManifest>, extensions: &[Extension]) -> Vec<PluginManifest> {
    plugins.extend(extensions.iter().map(Extension::manifest));
    plugins
}

/// Writes the first source of an extension of `kind` called `name`, and what turns it on. Nothing that is there is
/// written over. `bundle_id` is the app's, for the name of the group they share.
pub fn create(root: &Path, package: &str, name: &str, kind: ExtensionKind, bundle_id: &str) -> Result<PathBuf, String> {
    check_name(name, package)?;
    let config = ScionToml::load(root)?;
    let dir = root.join(SOURCES).join(name);
    if dir.exists() || config.keys(&format!("ios.extensions.{name}")).next().is_some() {
        return Err(format!("there is an extension '{name}' already"));
    }
    let module = name.replace('-', "_").to_ascii_lowercase();
    let state = kind.has_state().then(|| (format!("src/{module}.rs"), shape::camel(name, true)));
    if let Some((file, _)) = state.as_ref().filter(|(file, _)| root.join(file).exists()) {
        return Err(format!("{file} is there already; add the extension by hand with `state = \"{file}::<your struct>\"`"));
    }
    let marker = root.join("scion-plugin.toml");
    if !marker.is_file() {
        let text = format!("[plugin]\nname = \"{package}-native\"\nversion = \"0.1.0\"\nnative = [\"ios\"]\n");
        write_file(&marker, text.as_bytes())?;
    } else if !has_native_half(root, "ios") {
        return Err(no_native_half(root));
    }

    let type_name = shape::camel(name, true);
    let fill = |template: &str| {
        let what = if kind == ExtensionKind::Widget { "widget" } else { "Live Activity" };
        template.replace("{{name}}", name).replace("{{what}}", what).replace("{{State}}", &type_name).replace("{{Type}}", &type_name)
    };
    let (file, text) = match kind {
        ExtensionKind::NotificationService => ("NotificationService.swift".to_string(), NOTIFICATION_SERVICE.to_string()),
        ExtensionKind::Share => ("ShareViewController.swift".to_string(), SHARE.to_string()),
        ExtensionKind::Widget | ExtensionKind::LiveActivity => {
            let (rust, _) = state.as_ref().ok_or("an extension that shows a state has one")?;
            let rust_source = fill(STATE);
            write_file(&root.join(rust), rust_source.as_bytes())?;
            let lines: Vec<String> = shape::fields(&rust_source, rust, &type_name)?
                .into_iter()
                .filter(|(_, is_text)| *is_text)
                .enumerate()
                .map(|(at, (field, _))| {
                    let look = if at == 0 { ".font(.headline)" } else { ".font(.subheadline).foregroundStyle(.secondary)" };
                    format!("                Text(verbatim: state.{field}){look}")
                })
                .collect();
            let template = if kind == ExtensionKind::Widget { WIDGET } else { LIVE_ACTIVITY };
            let text = fill(template)
                .replace("{{label}}", &type_name)
                .replace("{{lines}}", &lines.join("\n"))
                .replace("{{link}}", "state?.link.flatMap(URL.init(string:))")
                .replace("{{first}}", "title");
            (format!("{type_name}{}.swift", if kind == ExtensionKind::Widget { "Widget" } else { "Activity" }), text)
        }
    };
    let source = dir.join(file);
    write_file(&source, text.as_bytes())?;

    let manifest = root.join("scion.toml");
    let current = match fs::read_to_string(&manifest) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("failed to read {}: {e}", manifest.display())),
    };
    let gap = if current.is_empty() { "" } else if current.ends_with('\n') { "\n" } else { "\n\n" };
    let mut table = format!("{current}{gap}[ios.extensions.{name}]\nkind = \"{}\"\n", kind.name());
    if kind.needs_group() {
        table += &format!("app_groups = [\"group.{bundle_id}\"]\n");
    }
    if let Some((file, name)) = state {
        table += &format!("state = \"{file}::{name}\"\n");
    }
    if kind == ExtensionKind::Share {
        table += "accepts = [\"text\", \"url\", \"images\"]\n";
    }
    write_file(&manifest, table.as_bytes())?;
    Ok(source)
}

impl Extension {
    /// Its bundle ID, which has to begin with the app's.
    pub fn bundle_id(&self, opts: &ShipOptions) -> String {
        format!("{}.{}", opts.resolved_bundle_id(), self.name)
    }

    fn manifest(&self) -> PluginManifest {
        let mut manifest = PluginManifest { name: format!("extension {}", self.name), ..PluginManifest::default() };
        if !self.app_groups.is_empty() {
            manifest.ios.entitlements.insert(APP_GROUPS.to_string(), serde_json::json!(self.app_groups).to_string());
            // Where `scion::sdk::app_group` and the extension look it up. A group nobody was signed for has no folder.
            manifest.ios.info_plist.insert(GROUP_KEY.to_string(), self.app_groups[0].clone());
        }
        if self.kind == ExtensionKind::LiveActivity {
            manifest.ios.info_plist.insert("NSSupportsLiveActivities".to_string(), "true".to_string());
        }
        manifest
    }

    /// What iOS is told about it: the class it makes, or what it can be given.
    fn point(&self) -> String {
        let mut keys = String::new();
        if let Some(class) = self.kind.principal_class() {
            // The one with `@objc(Name)` is found by that name alone.
            let module = if self.kind == ExtensionKind::Share { "" } else { "$(PRODUCT_MODULE_NAME)." };
            keys += &format!("\n        <key>NSExtensionPrincipalClass</key>\n        <string>{module}{class}</string>");
        }
        if self.kind == ExtensionKind::Share {
            let rules: Vec<&str> = ACCEPTS.iter().filter(|(what, _)| self.accepts.iter().any(|it| it == what)).map(|(_, rule)| *rule).collect();
            keys += &format!(
                "\n        <key>NSExtensionAttributes</key>\n        <dict>\n            <key>NSExtensionActivationRule</key>\n            \
                 <dict>\n                {}\n            </dict>\n        </dict>",
                rules.join("\n                ")
            );
        }
        keys
    }

    /// Its `Info.plist`. The version is the app's: App Store Connect refuses an extension with another.
    fn info_plist(&self, opts: &ShipOptions) -> String {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleDisplayName</key>
    <string>{label}</string>
    <key>CFBundleExecutable</key>
    <string>$(EXECUTABLE_NAME)</string>
    <key>CFBundleIdentifier</key>
    <string>$(PRODUCT_BUNDLE_IDENTIFIER)</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>$(PRODUCT_NAME)</string>
    <key>CFBundlePackageType</key>
    <string>$(PRODUCT_BUNDLE_PACKAGE_TYPE)</string>
    <key>CFBundleShortVersionString</key>
    <string>{version}</string>
    <key>CFBundleVersion</key>
    <string>{build}</string>
    <key>NSExtension</key>
    <dict>
        <key>NSExtensionPointIdentifier</key>
        <string>{point}</string>{keys}
    </dict>{group}
</dict>
</plist>
"#,
            label = xml_escape(&opts.app_label()),
            version = xml_escape(&opts.version),
            build = opts.build_number,
            point = self.kind.point(),
            keys = self.point(),
            group = self.app_groups.first().map_or_else(String::new, |group| {
                format!("\n    <key>{GROUP_KEY}</key>\n    <string>{}</string>", xml_escape(group))
            }),
        )
    }

    /// The Swift that is written with the project: the type of its state, and what every one of its kind has.
    fn generated(&self) -> impl Iterator<Item = (&'static str, &str)> {
        let state = self.state.as_deref().map(|text| ("ScionState.swift", text));
        self.kind.support().iter().map(|(file, text)| (*file, *text)).chain(state)
    }

    /// Its generated files, relative to the project.
    fn path(&self, file: &str) -> String {
        format!("Extensions/{}/{file}", self.name)
    }

    /// Writes what the project refers to beside the sources.
    pub(super) fn write(&self, project: &Path, opts: &ShipOptions) -> Result<(), String> {
        let entitlements = merge_ios_entitlements(&[self.manifest()]).unwrap_or_else(|| super::EMPTY_ENTITLEMENTS.to_string());
        write_file(&project.join(self.path("Info.plist")), self.info_plist(opts).as_bytes())?;
        write_file(&project.join(self.path("Entitlements.plist")), entitlements.as_bytes())?;
        for (file, text) in self.generated() {
            write_file(&project.join(self.path(file)), text.as_bytes())?;
        }
        let privacy = match &self.privacy {
            Some(own) => fs::read(own).map_err(|e| format!("failed to read {}: {e}", own.display()))?,
            None => generate_ios_privacy_manifest_for(&[]).into_bytes(),
        };
        write_file(&project.join(self.path(PRIVACY)), &privacy)
    }

    /// Adds its target to `objects`, and what the app needs to build and embed it.
    pub(super) fn render(&self, objects: &mut Objects, opts: &ShipOptions, settings: &ReleaseSettings) -> Rendered {
        let name = &self.name;
        let own = |what: &str| format!("extension:{name}:{what}");
        let local = |file: &str, kind| Reference { path: self.path(file), ..Reference::local(file, kind) };

        let mut files = Vec::new();
        let mut compiled = Vec::new();
        for source in &self.sources {
            let swift = source.extension().is_some_and(|ext| ext == "swift");
            let id = objects.file(&Reference::absolute(source, if swift { "sourcecode.swift" } else { "sourcecode.c.objc" }));
            compiled.push(objects.build(&own("sources"), &id, ""));
            files.push(id);
        }
        for (file, _) in self.generated() {
            let id = objects.file(&local(file, "sourcecode.swift"));
            compiled.push(objects.build(&own("sources"), &id, ""));
            files.push(id);
        }
        files.push(objects.file(&local("Info.plist", "text.plist.xml")));
        files.push(objects.file(&local("Entitlements.plist", "text.plist.entitlements")));
        let privacy = objects.file(&local(PRIVACY, "text.xml"));
        let copied = objects.build(&own("resources"), &privacy, "");
        files.push(privacy);
        let mut linked = Vec::new();
        for framework in self.kind.frameworks() {
            let id = objects.file(&Reference::system(framework));
            linked.push(objects.build(&own("link"), &id, ""));
        }
        let phases = [
            objects.phase(&own("sources"), "PBXSourcesBuildPhase", &compiled, ""),
            objects.phase(&own("link"), "PBXFrameworksBuildPhase", &linked, ""),
            objects.phase(&own("resources"), "PBXResourcesBuildPhase", &[copied], ""),
        ];
        let product = objects.add(
            &own("product"),
            "PBXFileReference",
            &format!(
                "explicitFileType = \"wrapper.app-extension\"; includeInIndex = 0; path = {}; sourceTree = BUILT_PRODUCTS_DIR;",
                quote(&format!("{name}.appex"))
            ),
        );

        let mut build = std::collections::BTreeMap::from([
            // What an extension may not call does not compile.
            ("APPLICATION_EXTENSION_API_ONLY", "YES".to_string()),
            ("CODE_SIGN_ENTITLEMENTS", self.path("Entitlements.plist")),
            ("CODE_SIGN_STYLE", "Automatic".to_string()),
            ("GENERATE_INFOPLIST_FILE", "NO".to_string()),
            ("INFOPLIST_FILE", self.path("Info.plist")),
            (
                "LD_RUNPATH_SEARCH_PATHS",
                "$(inherited) @executable_path/Frameworks @executable_path/../../Frameworks".to_string(),
            ),
            ("PRODUCT_BUNDLE_IDENTIFIER", self.bundle_id(opts)),
            ("PRODUCT_NAME", name.clone()),
            // It is in the app, and nowhere else in the archive.
            ("SKIP_INSTALL", "YES".to_string()),
            ("SWIFT_VERSION", "5.0".to_string()),
            ("TARGETED_DEVICE_FAMILY", "1,2".to_string()),
        ]);
        if let Some(version) = self.kind.min_ios() {
            build.insert("IPHONEOS_DEPLOYMENT_TARGET", version.to_string());
        }
        if let Some(team) = &settings.team_id {
            build.insert("DEVELOPMENT_TEAM", team.clone());
        }
        let configurations = objects.configurations(&own("target"), &build);
        let quoted = quote(name);
        let target = objects.add(
            &own("target"),
            "PBXNativeTarget",
            &format!(
                "buildConfigurationList = {configurations}; buildPhases = {}; buildRules = (); dependencies = (); name = {quoted}; productName = {quoted}; productReference = {product}; productType = \"com.apple.product-type.app-extension\";",
                list(&phases)
            ),
        );
        let dependency = objects.depend(&own(""), &target, &quoted);
        let embed = objects.build("extensions", &product, "settings = {ATTRIBUTES = (RemoveHeadersOnCopy, ); };");
        let group = objects.group(&format!("Extension {name}"), &files);
        Rendered { target, dependency, embed, group, product }
    }
}

/// The objects of an extension that the rest of the project refers to.
pub(super) struct Rendered {
    pub(super) target: String,
    pub(super) dependency: String,
    pub(super) embed: String,
    pub(super) group: String,
    pub(super) product: String,
}
