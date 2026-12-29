//! App extensions: targets of their own in the host project, inside the app.
//!
//! An extension is a program that iOS starts by itself, also while the app is closed. It has its own
//! bundle ID, profile and entitlements, and none of the app's code: its sources are Swift, in
//! `native/ios/extensions/<name>/` of a crate whose `scion-plugin.toml` has `[plugin] native = ["ios"]`.
//! `scion.toml` turns it on:
//!
//! ```toml
//! [ios.extensions.notify]
//! kind = "notification-service"
//! app_groups = ["group.com.example.app"]   # optional: what it shares with the app
//! ```

use std::fs;
use std::path::{Path, PathBuf};

use super::{Objects, Reference, list, quote, write_file};
use crate::plugin::{PluginManifest, has_native_half, merge_ios_entitlements};
use crate::release::ReleaseSettings;
use crate::scion_toml::ScionToml;
use crate::ship::{ShipOptions, generate_ios_privacy_manifest_for, xml_escape};

/// Where an extension's sources are, in the crate they belong to.
const SOURCES: &str = "native/ios/extensions";
const APP_GROUPS: &str = "com.apple.security.application-groups";
const PRIVACY: &str = "PrivacyInfo.xcprivacy";

/// A kind of extension that a target can be generated for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExtensionKind {
    /// `UNNotificationServiceExtension`: may change a push before it is shown.
    NotificationService,
}

impl ExtensionKind {
    /// Every kind there is.
    pub const ALL: [Self; 1] = [Self::NotificationService];

    /// What `kind =` calls it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::NotificationService => "notification-service",
        }
    }

    fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }

    /// What iOS calls the place it plugs into.
    const fn point(self) -> &'static str {
        match self {
            Self::NotificationService => "com.apple.usernotifications.service",
        }
    }

    /// The Swift class that iOS makes an instance of. The sources have to have it.
    const fn principal_class(self) -> &'static str {
        match self {
            Self::NotificationService => "NotificationService",
        }
    }

    const fn frameworks(self) -> &'static [&'static str] {
        match self {
            Self::NotificationService => &["UserNotifications"],
        }
    }

    /// The sources to begin with, which do nothing yet and do it right.
    const fn stub(self) -> &'static str {
        match self {
            Self::NotificationService => NOTIFICATION_SERVICE,
        }
    }
}

const NOTIFICATION_SERVICE: &str = r#"import UserNotifications

/// iOS starts this for a push that has an alert and `"mutable-content": 1`, also while the app is
/// closed, and shows what it hands over. It has about 30 seconds and much less memory than an app. If it
/// fails, the push is shown as it was sent, so that text has to be fit to be seen.
final class NotificationService: UNNotificationServiceExtension {
    private var deliver: ((UNNotificationContent) -> Void)?
    private var original: UNNotificationContent?

    override func didReceive(
        _ request: UNNotificationRequest,
        withContentHandler contentHandler: @escaping (UNNotificationContent) -> Void
    ) {
        deliver = contentHandler
        original = request.content
        guard let content = request.content.mutableCopy() as? UNMutableNotificationContent else {
            return finish(with: request.content)
        }
        // Change `content` here: decrypt its text, or attach a picture it names. Then:
        finish(with: content)
    }

    /// The time is up: the push goes out as it came.
    override func serviceExtensionTimeWillExpire() {
        if let original {
            finish(with: original)
        }
    }

    private func finish(with content: UNNotificationContent) {
        deliver?(content)
        deliver = nil
    }
}
"#;

/// One `[ios.extensions.<name>]` of an app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Extension {
    /// Its name: that of its target and product, and the last part of its bundle ID.
    pub name: String,
    /// What it is.
    pub kind: ExtensionKind,
    /// The App Groups it shares with the app.
    pub app_groups: Vec<String>,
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
    names.into_iter().map(|name| read(root, package, &config, name)).collect()
}

fn read(root: &Path, package: &str, config: &ScionToml, name: &str) -> Result<Extension, String> {
    let table = format!("ios.extensions.{name}");
    let fail = |why: String| format!("scion.toml [{table}]: {why}");
    check_name(name, package).map_err(&fail)?;
    if let Some(unknown) = config.keys(&table).find(|key| !["kind", "app_groups", "sources"].contains(key)) {
        return Err(fail(format!("unknown setting '{unknown}' (it takes kind, app_groups and sources)")));
    }
    let kind = config.get(&format!("{table}.kind")).unwrap_or_default();
    let kind = ExtensionKind::parse(&kind)
        .ok_or_else(|| fail(format!("kind '{kind}' is unsupported; the one there is, is notification-service")))?;
    let app_groups = config.list(&format!("{table}.app_groups"));
    if let Some(group) = app_groups.iter().find(|group| !group.starts_with("group.")) {
        return Err(fail(format!("app group '{group}' has to start with 'group.'")));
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
    Ok(Extension { name: name.to_string(), kind, app_groups, sources, privacy })
}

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
        None => Ok(()),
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
    Ok((!names.is_empty()).then(|| {
        format!("not in this build: app extension {}. Only a build with Xcode has it: `scion open ios`", names.join(", "))
    }))
}

/// `plugins`, and the App Groups that `extensions` share with the app: a group works only if both are
/// signed for it.
pub(super) fn with_app_groups(mut plugins: Vec<PluginManifest>, extensions: &[Extension]) -> Vec<PluginManifest> {
    plugins.extend(extensions.iter().filter(|extension| !extension.app_groups.is_empty()).map(Extension::manifest));
    plugins
}

/// Writes the first source of a notification service called `name`, and what turns it on. Nothing that is
/// there is written over.
pub fn create(root: &Path, package: &str, name: &str) -> Result<PathBuf, String> {
    check_name(name, package)?;
    let kind = ExtensionKind::NotificationService;
    let config = ScionToml::load(root)?;
    let dir = root.join(SOURCES).join(name);
    if dir.exists() || config.keys(&format!("ios.extensions.{name}")).next().is_some() {
        return Err(format!("there is an extension '{name}' already"));
    }
    let marker = root.join("scion-plugin.toml");
    if !marker.is_file() {
        let text = format!("[plugin]\nname = \"{package}-native\"\nversion = \"0.1.0\"\nnative = [\"ios\"]\n");
        write_file(&marker, text.as_bytes())?;
    } else if !has_native_half(root, "ios") {
        return Err(no_native_half(root));
    }
    let source = dir.join(format!("{}.swift", kind.principal_class()));
    write_file(&source, kind.stub().as_bytes())?;
    let manifest = root.join("scion.toml");
    let current = match fs::read_to_string(&manifest) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("failed to read {}: {e}", manifest.display())),
    };
    let gap = if current.is_empty() { "" } else if current.ends_with('\n') { "\n" } else { "\n\n" };
    let table = format!("{current}{gap}[ios.extensions.{name}]\nkind = \"{}\"\n", kind.name());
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
        }
        manifest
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
        <string>{point}</string>
        <key>NSExtensionPrincipalClass</key>
        <string>$(PRODUCT_MODULE_NAME).{class}</string>
    </dict>
</dict>
</plist>
"#,
            label = xml_escape(&opts.app_label()),
            version = xml_escape(&opts.version),
            build = opts.build_number,
            point = self.kind.point(),
            class = self.kind.principal_class(),
        )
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
        let proxy = objects.add(
            &own("proxy"),
            "PBXContainerItemProxy",
            &format!(
                "containerPortal = {}; proxyType = 1; remoteGlobalIDString = {target}; remoteInfo = {quoted};",
                super::object_id("project")
            ),
        );
        let dependency =
            objects.add(&own("dependency"), "PBXTargetDependency", &format!("target = {target}; targetProxy = {proxy};"));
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
