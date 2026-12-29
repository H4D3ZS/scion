//! App Store and Google Play submission audits that need neither Xcode nor Gradle: they read the
//! manifests and binaries `scion ship` produces and report what the stores would reject.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use plist::{Dictionary, Value};
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use crate::plugin::PluginManifest;
use crate::ship::verify_elf_16kb_alignment;

/// Oldest Android API level the bundled runner supports.
pub const MIN_ANDROID_SDK: u32 = 24;
/// Oldest `targetSdkVersion` Google Play accepts, since 2026-08-31. Play raises it every August.
pub const MIN_ANDROID_TARGET_SDK: u32 = 36;
/// Oldest iOS version the runtime works on, and the only place that says so: every build path, plist
/// and audit reads it from here. The host sets `CADisplayLink.preferredFrameRateRange` on every start,
/// and that is new in iOS 15; so are its sheets and its image downsampling. Whatever the host calls
/// that is newer than this has to be looked up first.
pub const MIN_IOS_VERSION: &str = "15.0";

/// Every required-reason API category Apple defines, with the reasons it accepts for each.
const PRIVACY_CATEGORIES: &[(&str, &[&str])] = &[
    (
        "NSPrivacyAccessedAPICategoryActiveKeyboards",
        &["3EC4.1", "54BD.1"],
    ),
    (
        "NSPrivacyAccessedAPICategoryDiskSpace",
        &["85F4.1", "E174.1", "7D9E.1", "B728.1"],
    ),
    (
        "NSPrivacyAccessedAPICategoryFileTimestamp",
        &["DDA9.1", "C617.1", "3B52.1", "0A2A.1"],
    ),
    (
        "NSPrivacyAccessedAPICategorySystemBootTime",
        &["35F9.1", "8FFB.1", "3D61.1"],
    ),
    (
        "NSPrivacyAccessedAPICategoryUserDefaults",
        &["CA92.1", "1C8F.1", "C56D.1", "AC6B.1"],
    ),
];

/// Required-reason APIs that the Rust standard library and the Scion runtime always reach.
const RUNTIME_PRIVACY_APIS: &[(&str, &str)] = &[
    ("NSPrivacyAccessedAPICategoryFileTimestamp", "C617.1"),
    ("NSPrivacyAccessedAPICategorySystemBootTime", "35F9.1"),
    ("NSPrivacyAccessedAPICategoryDiskSpace", "E174.1"),
];

const APP_GROUPS_ENTITLEMENT: &str = "com.apple.security.application-groups";

/// Problems found by one audit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Audit {
    /// Problems the store rejects.
    pub errors: Vec<String>,
    /// Problems worth a look that do not block submission.
    pub warnings: Vec<String>,
}

impl Audit {
    /// Returns `true` when nothing blocks submission.
    pub fn passed(&self) -> bool {
        self.errors.is_empty()
    }

    fn error(&mut self, message: impl Into<String>) {
        self.errors.push(message.into());
    }
}

/// Maps each required-reason API category the app uses to the reason it declares: the runtime's
/// own, then those of `plugins`.
pub fn required_privacy_apis(plugins: &[PluginManifest]) -> BTreeMap<String, BTreeSet<String>> {
    let mut apis: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut require = |category: &str, reason: &str| {
        apis.entry(category.to_string())
            .or_default()
            .insert(reason.to_string());
    };
    for (category, reason) in RUNTIME_PRIVACY_APIS {
        require(category, reason);
    }
    for plugin in plugins {
        for declared in &plugin.ios.privacy_api_types {
            let (category, reason) = declared.split_once('=').unwrap_or((declared, ""));
            require(category.trim(), reason.trim());
        }
        // App groups share data through `UserDefaults`.
        if plugin.ios.entitlements.contains_key(APP_GROUPS_ENTITLEMENT) {
            require("NSPrivacyAccessedAPICategoryUserDefaults", "1C8F.1");
        }
    }
    apis
}

/// Checks a `PrivacyInfo.xcprivacy` against the required-reason APIs and capabilities of `plugins`.
pub fn audit_privacy_manifest(xml: &str, plugins: &[PluginManifest]) -> Audit {
    let mut audit = Audit::default();
    let Some(manifest) = parse_plist(xml, "PrivacyInfo.xcprivacy", &mut audit) else {
        return audit;
    };

    let mut declared: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for entry in dictionaries(manifest.get("NSPrivacyAccessedAPITypes")) {
        let category = entry
            .get("NSPrivacyAccessedAPIType")
            .and_then(Value::as_string)
            .unwrap_or_default();
        let reasons = strings(entry.get("NSPrivacyAccessedAPITypeReasons"));
        match PRIVACY_CATEGORIES.iter().find(|(name, _)| *name == category) {
            None => audit.error(format!(
                "PrivacyInfo.xcprivacy declares unknown required-reason API '{category}'"
            )),
            Some((_, accepted)) => {
                for reason in reasons.iter().filter(|r| !accepted.contains(*r)) {
                    audit.error(format!(
                        "PrivacyInfo.xcprivacy gives '{reason}' for {category}; Apple accepts {}",
                        accepted.join(", ")
                    ));
                }
            }
        }
        declared.entry(category).or_default().extend(reasons);
    }

    for (category, reasons) in required_privacy_apis(plugins) {
        let given = declared.get(category.as_str());
        if given.is_none_or(BTreeSet::is_empty) {
            audit.error(format!(
                "PrivacyInfo.xcprivacy does not declare {category}, which the app uses"
            ));
            continue;
        }
        for reason in reasons {
            if given.is_some_and(|given| !given.contains(reason.as_str())) {
                audit.error(format!(
                    "PrivacyInfo.xcprivacy does not give reason {reason} for {category}"
                ));
            }
        }
    }

    let tracks = manifest
        .get("NSPrivacyTracking")
        .and_then(Value::as_boolean)
        .unwrap_or_default();
    for plugin in plugins {
        let asks = plugin
            .ios
            .info_plist
            .contains_key("NSUserTrackingUsageDescription");
        if asks && !tracks {
            audit.warnings.push(format!(
                "plugin '{}' asks to track the user, but PrivacyInfo.xcprivacy says the app does not track",
                plugin.name
            ));
        }
    }
    audit
}

/// Checks an `Info.plist` for the identifiers and versions App Store Connect validates.
pub fn audit_info_plist(xml: &str) -> Audit {
    let mut audit = Audit::default();
    let Some(info) = parse_plist(xml, "Info.plist", &mut audit) else {
        return audit;
    };
    let text = |key: &str| info.get(key).and_then(Value::as_string).unwrap_or_default();

    let id = text("CFBundleIdentifier");
    if !is_bundle_identifier(id) {
        audit.error(format!(
            "CFBundleIdentifier '{id}' must be dot-separated letters, digits and hyphens"
        ));
    }
    if text("CFBundleExecutable").is_empty() {
        audit.error("CFBundleExecutable is missing");
    }
    for key in ["CFBundleShortVersionString", "CFBundleVersion"] {
        if parse_version(text(key)).is_none() {
            audit.error(format!(
                "{key} '{}' must be one to three dot-separated numbers",
                text(key)
            ));
        }
    }
    let minimum = text("MinimumOSVersion");
    match parse_version(minimum) {
        None => audit.error(format!("MinimumOSVersion '{minimum}' is not a version")),
        Some(version) if Some(version) < parse_version(MIN_IOS_VERSION) => audit.error(format!(
            "MinimumOSVersion {minimum} is older than iOS {MIN_IOS_VERSION}, which the runtime needs"
        )),
        Some(_) => {}
    }
    for (key, value) in &info {
        let explained = value.as_string().is_some_and(|s| !s.trim().is_empty());
        if key.ends_with("UsageDescription") && !explained {
            audit.error(format!("{key} must explain why the app needs access"));
        }
    }
    audit
}

/// Checks that an entitlements file is a well-formed property list.
pub fn audit_entitlements(xml: &str) -> Audit {
    let mut audit = Audit::default();
    let Some(entitlements) = parse_plist(xml, "entitlements", &mut audit) else {
        return audit;
    };
    for (key, value) in &entitlements {
        let dotted = key.split('.').all(|part| {
            !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        });
        if !dotted {
            audit.error(format!("'{key}' is not a valid entitlement name"));
        }
        let valid = match value {
            Value::Boolean(_) => true,
            Value::String(text) => !text.is_empty(),
            Value::Array(items) => {
                !items.is_empty()
                    && items
                        .iter()
                        .all(|item| item.as_string().is_some_and(|s| !s.is_empty()))
            }
            Value::Dictionary(_) => true,
            _ => false,
        };
        if !valid {
            audit.error(format!("entitlement '{key}' has an empty or unsupported value"));
        }
    }
    audit
}

/// Checks an `AndroidManifest.xml` for explicit `android:exported` and supported SDK levels.
pub fn audit_android_manifest(xml: &str) -> Audit {
    let mut audit = Audit::default();
    if let Err(e) = check_well_formed(xml) {
        audit.error(format!("AndroidManifest.xml is not well-formed XML: {e}"));
        return audit;
    }
    let mut reader = Reader::from_str(xml);
    // Innermost open component: its tag, name, whether it sets `exported`, and whether it filters
    // intents.
    let mut component: Option<(String, String, bool, bool)> = None;
    let mut saw_manifest = false;
    let mut saw_sdk = false;

    loop {
        let (element, is_empty) = match reader.read_event() {
            Ok(Event::Start(element)) => (element, false),
            Ok(Event::Empty(element)) => (element, true),
            Ok(Event::End(element)) => {
                let ended = element.name();
                if component
                    .as_ref()
                    .is_some_and(|(tag, ..)| tag == ended.as_ref())
                    && let Some((tag, name, exported, filters)) = component.take()
                    && filters
                    && !exported
                {
                    audit.error(format!(
                        "<{tag} android:name=\"{name}\"> has an <intent-filter> but no android:exported"
                    ));
                }
                continue;
            }
            Ok(Event::Eof) | Err(_) => break,
            Ok(_) => continue,
        };

        let tag = element.name().as_ref().to_string();
        match tag.as_str() {
            "manifest" => saw_manifest = true,
            "uses-sdk" => {
                saw_sdk = true;
                audit_sdk_levels(&element, &mut audit);
            }
            "application" => {
                for flag in ["android:debuggable", "android:testOnly"] {
                    if attribute(&element, flag).as_deref() == Some("true") {
                        audit.error(format!("<application> sets {flag}, which no store takes"));
                    }
                }
            }
            "activity" | "activity-alias" | "service" | "receiver" => {
                let name = attribute(&element, "android:name").unwrap_or_default();
                let exported = attribute(&element, "android:exported");
                if exported
                    .as_deref()
                    .is_some_and(|value| !matches!(value, "true" | "false") && !value.starts_with('@'))
                {
                    audit.error(format!(
                        "<{tag} android:name=\"{name}\"> must set android:exported to true or false"
                    ));
                }
                // An element with no content cannot hold an <intent-filter>.
                if !is_empty {
                    component = Some((tag, name, exported.is_some(), false));
                }
            }
            "intent-filter" => {
                if let Some((.., filters)) = component.as_mut() {
                    *filters = true;
                }
            }
            _ => {}
        }
    }
    if !saw_manifest {
        audit.error("AndroidManifest.xml has no <manifest> element");
    } else if !saw_sdk {
        audit.error("AndroidManifest.xml has no <uses-sdk>, so it would target a 2008 device");
    }
    audit
}

fn audit_sdk_levels(uses_sdk: &BytesStart<'_>, audit: &mut Audit) {
    let mut level = |name: &str| {
        let parsed = attribute(uses_sdk, name).and_then(|value| value.parse::<u32>().ok());
        if parsed.is_none() {
            audit.error(format!("<uses-sdk> must set {name} to an API level"));
        }
        parsed
    };
    let min = level("android:minSdkVersion");
    let target = level("android:targetSdkVersion");
    if let Some(min) = min
        && min < MIN_ANDROID_SDK
    {
        audit.error(format!(
            "minSdkVersion {min} is below {MIN_ANDROID_SDK}, the oldest the runner supports"
        ));
    }
    if let Some(target) = target
        && target < MIN_ANDROID_TARGET_SDK
    {
        audit.error(format!(
            "targetSdkVersion {target} is below {MIN_ANDROID_TARGET_SDK}, which Google Play requires"
        ));
    }
    if let (Some(min), Some(target)) = (min, target)
        && min > target
    {
        audit.error(format!("minSdkVersion {min} exceeds targetSdkVersion {target}"));
    }
}

/// Checks a native Android library for 16 KB page alignment. 32-bit libraries are exempt.
pub fn audit_elf(path: &Path) -> Audit {
    let mut audit = Audit::default();
    match fs::read(path) {
        Err(e) => audit.error(format!("cannot read {}: {e}", path.display())),
        Ok(bytes) => {
            const ELF_CLASS_32: u8 = 1;
            let exempt = bytes.starts_with(b"\x7fELF") && bytes.get(4) == Some(&ELF_CLASS_32);
            if !exempt && let Err(e) = verify_elf_16kb_alignment(&bytes) {
                audit.error(format!("{}: {e}", path.display()));
            }
        }
    }
    audit
}

/// Checks that every architecture of an iOS executable was built for devices running `min_os`.
pub fn audit_macho(bytes: &[u8], min_os: &str) -> Audit {
    const PLATFORM_IOS: u32 = 2;
    let mut audit = Audit::default();
    let builds = match macho_build_versions(bytes) {
        Ok(builds) => builds,
        Err(e) => {
            audit.error(e);
            return audit;
        }
    };
    for build in builds {
        let Some(build) = build else {
            audit.error("iOS executable has no LC_BUILD_VERSION load command");
            continue;
        };
        if build.platform != PLATFORM_IOS {
            audit.error(format!(
                "executable is built for Mach-O platform {}, not iOS devices ({PLATFORM_IOS})",
                build.platform
            ));
        }
        if Some(build.min_os) > parse_version(min_os) {
            let (major, minor, patch) = build.min_os;
            audit.error(format!(
                "executable needs iOS {major}.{minor}.{patch}, newer than MinimumOSVersion {min_os}"
            ));
        }
    }
    audit
}

/// The `LC_BUILD_VERSION` of one architecture in a Mach-O executable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MachoBuild {
    /// Mach-O platform number: 2 for iOS devices, 7 for the iOS Simulator.
    pub platform: u32,
    /// Oldest OS version it runs on.
    pub min_os: (u32, u32, u32),
}

/// Reads the `LC_BUILD_VERSION` of each architecture in a 64-bit Mach-O executable, or `None` for
/// an architecture without one.
pub fn macho_build_versions(bytes: &[u8]) -> Result<Vec<Option<MachoBuild>>, String> {
    const MACH_O_64: u32 = 0xfeed_facf;
    const FAT: u32 = 0xcafe_babe;
    const LC_BUILD_VERSION: u32 = 0x32;
    const HEADER_LEN: usize = 32;
    const FAT_ARCH_LEN: usize = 20;

    let truncated = || "truncated Mach-O file".to_string();
    let word = |bytes: &[u8], offset: usize| -> Option<[u8; 4]> {
        bytes.get(offset..)?.first_chunk::<4>().copied()
    };
    let le = |bytes: &[u8], offset: usize| word(bytes, offset).map(u32::from_le_bytes);
    let be = |offset: usize| {
        word(bytes, offset)
            .map(u32::from_be_bytes)
            .ok_or_else(truncated)
    };

    if be(0)? == FAT {
        let mut builds = Vec::new();
        for arch in 0..be(4)? as usize {
            let entry = 8 + arch * FAT_ARCH_LEN;
            let (offset, size) = (be(entry + 8)? as usize, be(entry + 12)? as usize);
            let slice = bytes
                .get(offset..)
                .and_then(|rest| rest.get(..size))
                .filter(|slice| !slice.starts_with(&FAT.to_be_bytes()))
                .ok_or_else(truncated)?;
            builds.extend(macho_build_versions(slice)?);
        }
        return Ok(builds);
    }

    if le(bytes, 0) != Some(MACH_O_64) {
        return Err("not a 64-bit Mach-O executable".to_string());
    }
    let commands = le(bytes, 16).ok_or_else(truncated)?;
    let mut rest = bytes.get(HEADER_LEN..).ok_or_else(truncated)?;
    for _ in 0..commands {
        let kind = le(rest, 0).ok_or_else(truncated)?;
        let size = le(rest, 4).ok_or_else(truncated)? as usize;
        if kind == LC_BUILD_VERSION {
            let platform = le(rest, 8).ok_or_else(truncated)?;
            let packed = le(rest, 12).ok_or_else(truncated)?;
            return Ok(vec![Some(MachoBuild {
                platform,
                min_os: (packed >> 16, (packed >> 8) & 0xff, packed & 0xff),
            })]);
        }
        // Every load command holds at least its own kind and size.
        rest = (size >= 8)
            .then(|| rest.get(size..))
            .flatten()
            .ok_or_else(truncated)?;
    }
    Ok(vec![None])
}

/// Finds the prebuilt Android libraries under `root`: `.so` files in a directory named for an Android
/// ABI, as in `jniLibs/arm64-v8a`. Build output and hidden directories are skipped, except Scion's.
pub fn find_native_libraries(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            // `file_type` does not follow links, so a link cycle cannot loop forever.
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                let hidden = name.starts_with('.') && name != ".scion";
                if !hidden && !matches!(name.as_ref(), "target" | "node_modules") {
                    pending.push(path);
                }
            } else if path.extension().is_some_and(|ext| ext == "so") && in_abi_dir(&path) {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

fn in_abi_dir(path: &Path) -> bool {
    const ABIS: [&str; 4] = ["arm64-v8a", "armeabi-v7a", "x86_64", "x86"];
    let dir = path.parent().and_then(Path::file_name);
    dir.is_some_and(|dir| ABIS.iter().any(|abi| dir == *abi))
}

/// Checks that every element is closed, to the end of the file.
fn check_well_formed(xml: &str) -> Result<(), String> {
    let mut reader = Reader::from_str(xml);
    let mut depth = 0usize;
    loop {
        match reader.read_event() {
            Ok(Event::Start(_)) => depth += 1,
            // The reader itself rejects an end that matches no start.
            Ok(Event::End(_)) => depth = depth.saturating_sub(1),
            Ok(Event::Eof) if depth == 0 => return Ok(()),
            Ok(Event::Eof) => return Err("an element is never closed".to_string()),
            Ok(_) => {}
            Err(e) => return Err(e.to_string()),
        }
    }
}

fn parse_plist(xml: &str, file: &str, audit: &mut Audit) -> Option<Dictionary> {
    // The property list parser stops at the end of the first value.
    if let Err(e) = check_well_formed(xml) {
        audit.error(format!("{file} is not a valid property list: {e}"));
        return None;
    }
    match Value::from_reader_xml(xml.as_bytes()).map(Value::into_dictionary) {
        Ok(Some(dictionary)) => Some(dictionary),
        Ok(None) => {
            audit.error(format!("{file} is not a dictionary"));
            None
        }
        Err(e) => {
            audit.error(format!("{file} is not a valid property list: {e}"));
            None
        }
    }
}

fn dictionaries(value: Option<&Value>) -> impl Iterator<Item = &Dictionary> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_dictionary)
}

fn strings(value: Option<&Value>) -> Vec<&str> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_string)
        .collect()
}

fn attribute(element: &BytesStart<'_>, name: &str) -> Option<String> {
    let attribute = element.try_get_attribute(name).ok().flatten()?;
    Some(attribute.value.into_owned())
}

fn is_bundle_identifier(id: &str) -> bool {
    id.contains('.')
        && id.split('.').all(|part| {
            !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        })
}

/// Parses one to three dot-separated numbers, filling missing ones with zero.
pub(crate) fn parse_version(version: &str) -> Option<(u32, u32, u32)> {
    let mut parts = version.split('.').map(str::parse::<u32>);
    let major = parts.next()?.ok()?;
    let minor = parts.next().unwrap_or(Ok(0)).ok()?;
    let patch = parts.next().unwrap_or(Ok(0)).ok()?;
    parts.next().is_none().then_some((major, minor, patch))
}
