//! Wave 1 of the Scion native SDK suite (`scion::sdk::*`): the module registry that drives
//! `scion add <module...>` and the manifest/privacy generation.
//!
//! Each module maps to a Cargo feature plus the native capabilities it requires: the iOS
//! frameworks it links, the `Info.plist` usage strings and entitlements it needs, the Apple
//! Required-Reason API categories it declares in `PrivacyInfo.xcprivacy`, and the Android
//! `<uses-permission>` / `<queries>` entries. The generators consume only the modules a project
//! has **enabled** in `scion.toml`'s `[sdk]` block, so a project with no `[sdk]` entries links no
//! optional framework, emits no usage description, and requests no permission — the strict
//! feature-isolation guarantee.
//!
//! This module is pure data and pure functions, fully unit-tested on the host with no device.

use std::collections::BTreeMap;
use std::path::Path;

use crate::plugin::{AndroidPluginConfig, IosPluginConfig, PluginManifest};
use crate::scion_toml::ScionToml;

/// One Required-Reason API declaration: an Apple `NSPrivacyAccessedAPICategory*` type and the
/// standard reason code justifying it (as stored in `IosPluginConfig::privacy_api_types`, joined
/// by `=`).
#[derive(Clone, Copy, Debug)]
pub struct PrivacyApi {
    /// The `NSPrivacyAccessedAPIType` value (e.g. `NSPrivacyAccessedAPICategoryFileTimestamp`).
    pub category: &'static str,
    /// The Apple reason code (e.g. `C617.1`).
    pub reason: &'static str,
}

/// One `Info.plist` entry a module requires: a usage string, or a list written as a JSON array.
#[derive(Clone, Copy, Debug)]
pub struct UsageString {
    /// The plist key (e.g. `NSCameraUsageDescription`).
    pub key: &'static str,
    /// A clear default purpose string (an app may override it in `scion.toml`).
    pub default: &'static str,
}

/// A declarative description of one Wave 1 SDK module's native requirements.
#[derive(Clone, Copy, Debug)]
pub struct SdkModule {
    /// Canonical module name used by `scion add <name>` and the `[sdk]` block.
    pub name: &'static str,
    /// The Cargo feature that compiles this module's runtime (`scion/sdk-<slug>`).
    pub feature: &'static str,
    /// One-line description for `scion add --list`.
    pub summary: &'static str,
    /// iOS system frameworks this module links (only when enabled).
    pub ios_frameworks: &'static [&'static str],
    /// `Info.plist` usage strings this module requires.
    pub ios_usage: &'static [UsageString],
    /// iOS entitlement `key=value` pairs this module needs. That a build is signed with `aps-environment` is
    /// the module's to ask for; which service it names follows from the signature
    /// (`signing::app_entitlements`, and Xcode when it exports), so `development` is where it starts.
    pub ios_entitlements: &'static [&'static str],
    /// Apple Required-Reason APIs this module declares in `PrivacyInfo.xcprivacy`.
    pub privacy_apis: &'static [PrivacyApi],
    /// Android `<uses-permission android:name="..."/>` values (bare permission names).
    pub android_permissions: &'static [&'static str],
    /// Android `<queries>` `<intent>`/`<package>` fragments merged into the manifest.
    pub android_queries: &'static [&'static str],
    /// Android `<service>`/`<receiver>` components merged into `<application>`, for a module whose
    /// backend the system starts without an activity.
    pub android_components: &'static [&'static str],
}

impl SdkModule {
    /// The Cargo feature slug without the `sdk-` prefix (e.g. `secure-store`).
    #[must_use]
    pub fn slug(&self) -> &str {
        self.feature.strip_prefix("sdk-").unwrap_or(self.feature)
    }

    /// The modules that are part of this one: its Cargo feature turns theirs on, and what it declares has everything that
    /// they need. An app that lists this one need not list them.
    #[must_use]
    pub fn brings(&self) -> &'static [&'static str] {
        match self.name {
            "push" => &["notifications"],
            "background-push" => &["push", "notifications"],
            _ => &[],
        }
    }
}

const FILE_TIMESTAMP: PrivacyApi = PrivacyApi {
    category: "NSPrivacyAccessedAPICategoryFileTimestamp",
    reason: "C617.1",
};
const DISK_SPACE: PrivacyApi = PrivacyApi {
    category: "NSPrivacyAccessedAPICategoryDiskSpace",
    reason: "E174.1",
};
const SYSTEM_BOOT_TIME: PrivacyApi = PrivacyApi {
    category: "NSPrivacyAccessedAPICategorySystemBootTime",
    reason: "35F9.1",
};
const USER_DEFAULTS: PrivacyApi = PrivacyApi {
    category: "NSPrivacyAccessedAPICategoryUserDefaults",
    reason: "CA92.1",
};

/// Android forgets what an app asked it to do later when the phone restarts, and tells an app that has this.
const BOOT: &str = "android.permission.RECEIVE_BOOT_COMPLETED";

/// Not exported: the system's broadcasts reach it all the same, and no other app's do.
const NOTIFICATION_RECEIVER: &str = r#"<receiver android:name="dev.scion.runner.ScionNotificationReceiver" android:exported="false"><intent-filter><action android:name="android.intent.action.BOOT_COMPLETED" /><action android:name="android.intent.action.MY_PACKAGE_REPLACED" /><action android:name="android.intent.action.TIME_SET" /><action android:name="android.intent.action.TIMEZONE_CHANGED" /></intent-filter></receiver>"#;

/// The complete Wave 1 module registry. Names are stable; `scion add` only accepts these.
pub const WAVE1_MODULES: &[SdkModule] = &[
    SdkModule {
        name: "permissions",
        feature: "sdk-permissions",
        summary: "Unified runtime permission status and request flow across iOS and Android.",
        ios_frameworks: &[],
        ios_usage: &[],
        ios_entitlements: &[],
        privacy_apis: &[],
        android_permissions: &[],
        android_queries: &[],
        android_components: &[],
    },
    SdkModule {
        name: "notifications",
        feature: "sdk-notifications",
        summary: "Notifications that the phone shows by itself, at once or later, with buttons, typed answers and pictures (`sdk::push`). They need no entitlement and no profile.",
        ios_frameworks: &["UserNotifications"],
        ios_usage: &[],
        ios_entitlements: &[],
        privacy_apis: &[],
        android_permissions: &["android.permission.POST_NOTIFICATIONS", BOOT],
        android_queries: &[],
        android_components: &[NOTIFICATION_RECEIVER],
    },
    SdkModule {
        name: "push",
        feature: "sdk-push",
        summary: "Notifications from a server, beside those of `notifications`, which it brings along. Apple's push service on iOS; Android needs the `fcm` plugin.",
        ios_frameworks: &["UserNotifications"],
        ios_usage: &[],
        ios_entitlements: &["aps-environment=development"],
        privacy_apis: &[],
        android_permissions: &["android.permission.POST_NOTIFICATIONS", BOOT],
        android_queries: &[],
        // The system starts it for a notification that is due, for a button of one, and after a restart of the phone.
        android_components: &[NOTIFICATION_RECEIVER],
    },
    SdkModule {
        name: "background-push",
        feature: "sdk-background-push",
        summary: "Silent pushes that start the app in the background, beside `push`, which it brings along.",
        ios_frameworks: &["UserNotifications"],
        ios_usage: &[UsageString { key: "UIBackgroundModes", default: r#"["remote-notification"]"# }],
        ios_entitlements: &["aps-environment=development"],
        privacy_apis: &[],
        android_permissions: &["android.permission.POST_NOTIFICATIONS", BOOT],
        android_queries: &[],
        android_components: &[NOTIFICATION_RECEIVER],
    },
    SdkModule {
        name: "camera",
        feature: "sdk-camera",
        summary: "Live camera preview, photo capture, torch, zoom and QR scanning; video capture on iOS only.",
        ios_frameworks: &["AVFoundation"],
        ios_usage: &[UsageString {
            key: "NSCameraUsageDescription",
            default: "Capture photos and video, and scan QR codes.",
        }],
        ios_entitlements: &[],
        privacy_apis: &[],
        android_permissions: &["android.permission.CAMERA"],
        android_queries: &[],
        android_components: &[],
    },
    SdkModule {
        name: "photos",
        feature: "sdk-photos",
        summary: "System photo picker (PHPickerViewController / ACTION_GET_CONTENT).",
        ios_frameworks: &["PhotosUI", "Photos"],
        ios_usage: &[UsageString {
            key: "NSPhotoLibraryUsageDescription",
            default: "Select photos and videos to use in the app.",
        }],
        ios_entitlements: &[],
        privacy_apis: &[],
        android_permissions: &[
            "android.permission.READ_MEDIA_IMAGES",
            "android.permission.READ_EXTERNAL_STORAGE",
        ],
        android_queries: &[],
        android_components: &[],
    },
    SdkModule {
        name: "media-library",
        feature: "sdk-media-library",
        summary: "Save images and video to the device library (PHPhotoLibrary / MediaStore).",
        ios_frameworks: &["Photos"],
        ios_usage: &[UsageString {
            key: "NSPhotoLibraryAddUsageDescription",
            default: "Save photos and videos you create to your library.",
        }],
        ios_entitlements: &[],
        privacy_apis: &[],
        android_permissions: &[
            "android.permission.READ_MEDIA_IMAGES",
            "android.permission.READ_MEDIA_VIDEO",
            "android.permission.READ_EXTERNAL_STORAGE",
            "android.permission.WRITE_EXTERNAL_STORAGE",
        ],
        android_queries: &[],
        android_components: &[],
    },
    SdkModule {
        name: "audio",
        feature: "sdk-audio",
        summary: "Audio playback and recording (AVAudioPlayer/Recorder / MediaPlayer).",
        ios_frameworks: &["AVFoundation"],
        ios_usage: &[UsageString {
            key: "NSMicrophoneUsageDescription",
            default: "Record audio.",
        }],
        ios_entitlements: &[],
        privacy_apis: &[],
        android_permissions: &["android.permission.RECORD_AUDIO"],
        android_queries: &[],
        android_components: &[],
    },
    SdkModule {
        name: "video",
        feature: "sdk-video",
        summary: "Video playback surface (AVPlayerLayer / VideoView).",
        ios_frameworks: &["AVFoundation", "AVKit"],
        ios_usage: &[],
        ios_entitlements: &[],
        privacy_apis: &[],
        android_permissions: &[],
        android_queries: &[],
        android_components: &[],
    },
    SdkModule {
        name: "secure-store",
        feature: "sdk-secure-store",
        summary: "Encrypted key/value store (Keychain / AndroidKeyStore).",
        ios_frameworks: &["Security"],
        ios_usage: &[],
        ios_entitlements: &[],
        privacy_apis: &[],
        android_permissions: &[],
        android_queries: &[],
        android_components: &[],
    },
    SdkModule {
        name: "sqlite",
        feature: "sdk-sqlite",
        summary: "Embedded SQLite rooted in the app data directory.",
        ios_frameworks: &[],
        ios_usage: &[],
        ios_entitlements: &[],
        privacy_apis: &[FILE_TIMESTAMP],
        android_permissions: &[],
        android_queries: &[],
        android_components: &[],
    },
    SdkModule {
        name: "filesystem",
        feature: "sdk-filesystem",
        summary: "Standard document/cache/temp paths and file I/O.",
        ios_frameworks: &[],
        ios_usage: &[],
        ios_entitlements: &[],
        privacy_apis: &[FILE_TIMESTAMP, DISK_SPACE],
        android_permissions: &[],
        android_queries: &[],
        android_components: &[],
    },
    SdkModule {
        name: "document-picker",
        feature: "sdk-document-picker",
        summary: "System document picker (UIDocumentPickerViewController / ACTION_OPEN_DOCUMENT).",
        ios_frameworks: &["UniformTypeIdentifiers"],
        ios_usage: &[],
        ios_entitlements: &[],
        privacy_apis: &[],
        android_permissions: &[],
        android_queries: &[],
        android_components: &[],
    },
    SdkModule {
        name: "biometrics",
        feature: "sdk-biometrics",
        summary: "Face ID / Touch ID / BiometricPrompt; passcode fallback needs Android API 30.",
        ios_frameworks: &["LocalAuthentication"],
        ios_usage: &[UsageString {
            key: "NSFaceIDUsageDescription",
            default: "Authenticate with Face ID.",
        }],
        ios_entitlements: &[],
        privacy_apis: &[],
        android_permissions: &["android.permission.USE_BIOMETRIC"],
        android_queries: &[],
        android_components: &[],
    },
    SdkModule {
        name: "location",
        feature: "sdk-location",
        summary: "Current position and position watching (CoreLocation / LocationManager).",
        ios_frameworks: &["CoreLocation"],
        ios_usage: &[
            UsageString {
                key: "NSLocationWhenInUseUsageDescription",
                default: "Use your location while the app is open.",
            },
            UsageString {
                key: "NSLocationAlwaysAndWhenInUseUsageDescription",
                default: "Use your location to provide location-aware features.",
            },
        ],
        ios_entitlements: &[],
        privacy_apis: &[],
        android_permissions: &[
            "android.permission.ACCESS_FINE_LOCATION",
            "android.permission.ACCESS_COARSE_LOCATION",
        ],
        android_queries: &[],
        android_components: &[],
    },
    SdkModule {
        name: "haptics",
        feature: "sdk-haptics",
        summary: "Impact / notification / selection haptic feedback.",
        ios_frameworks: &["CoreHaptics"],
        ios_usage: &[],
        ios_entitlements: &[],
        privacy_apis: &[],
        android_permissions: &["android.permission.VIBRATE"],
        android_queries: &[],
        android_components: &[],
    },
    SdkModule {
        name: "share",
        feature: "sdk-share",
        summary: "System share sheet for a text, an address or a file (UIActivityViewController / ACTION_SEND).",
        ios_frameworks: &[],
        ios_usage: &[],
        ios_entitlements: &[],
        privacy_apis: &[],
        android_permissions: &[],
        android_queries: &[],
        // Gives the one file to the app that the user chose, and has nothing for any other.
        android_components: &[
            r#"<provider android:name="dev.scion.runner.ScionFiles" android:authorities="${applicationId}.scion.files" android:exported="false" android:grantUriPermissions="true" />"#,
        ],
    },
    SdkModule {
        name: "clipboard",
        feature: "sdk-clipboard",
        summary: "Read and write the system clipboard (UIPasteboard / ClipboardManager).",
        ios_frameworks: &[],
        ios_usage: &[],
        ios_entitlements: &[],
        privacy_apis: &[],
        android_permissions: &[],
        android_queries: &[],
        android_components: &[],
    },
    SdkModule {
        name: "browser",
        feature: "sdk-browser",
        summary: "In-app browser (SFSafariViewController); on Android, the default browser.",
        ios_frameworks: &["SafariServices"],
        ios_usage: &[],
        ios_entitlements: &[],
        privacy_apis: &[],
        android_permissions: &[],
        // `startActivity` needs no package visibility to open a URL, and the host handles a device
        // without a browser: https://developer.android.com/training/package-visibility/use-cases
        android_queries: &[],
        android_components: &[],
    },
    SdkModule {
        name: "device",
        feature: "sdk-device",
        summary: "Device model, OS version, battery and thermal telemetry.",
        ios_frameworks: &[],
        ios_usage: &[],
        ios_entitlements: &[],
        privacy_apis: &[SYSTEM_BOOT_TIME, DISK_SPACE],
        android_permissions: &[],
        android_queries: &[],
        android_components: &[],
    },
    SdkModule {
        name: "network",
        feature: "sdk-network",
        summary: "Network reachability (NWPathMonitor / ConnectivityManager).",
        ios_frameworks: &["Network"],
        ios_usage: &[],
        ios_entitlements: &[],
        privacy_apis: &[],
        android_permissions: &["android.permission.ACCESS_NETWORK_STATE"],
        android_queries: &[],
        android_components: &[],
    },
    SdkModule {
        name: "system-ui",
        feature: "sdk-system-ui",
        summary: "Status bar style, orientation lock, keep-awake and brightness.",
        ios_frameworks: &[],
        ios_usage: &[],
        ios_entitlements: &[],
        privacy_apis: &[USER_DEFAULTS],
        android_permissions: &[],
        android_queries: &[],
        android_components: &[],
    },
    SdkModule {
        name: "transfers",
        feature: "sdk-transfers",
        summary: "Downloads and uploads that the system carries on while the app is closed (URLSession / JobScheduler).",
        ios_frameworks: &[],
        ios_usage: &[],
        ios_entitlements: &[],
        privacy_apis: &[],
        // A job that wants a network needs the first, and one that a restart must not forget the second.
        android_permissions: &["android.permission.ACCESS_NETWORK_STATE", BOOT],
        android_queries: &[],
        android_components: &[
            r#"<service android:name="dev.scion.runner.ScionTransfers" android:permission="android.permission.BIND_JOB_SERVICE" android:exported="false" />"#,
        ],
    },
    SdkModule {
        name: "app-group",
        feature: "sdk-app-group",
        summary: "What other apps share with this one, on both; and the folder an iOS app shares with its widgets.",
        ios_frameworks: &[],
        ios_usage: &[],
        // The group is the app's own, and comes from `app_groups` of the extension.
        ios_entitlements: &[],
        privacy_apis: &[],
        android_permissions: &[],
        android_queries: &[],
        android_components: &[],
    },
    SdkModule {
        name: "background-tasks",
        feature: "sdk-background-tasks",
        summary: "Work the system starts while the app is closed (BGTaskScheduler / JobScheduler); an Android phone keeps the requests over a restart.",
        ios_frameworks: &["BackgroundTasks"],
        ios_usage: &[
            UsageString { key: "UIBackgroundModes", default: r#"["fetch","processing"]"# },
            // Only the app knows its identifiers, and iOS refuses a task that is not listed.
            UsageString { key: "BGTaskSchedulerPermittedIdentifiers", default: "[]" },
        ],
        ios_entitlements: &[],
        privacy_apis: &[],
        android_permissions: &[BOOT],
        android_queries: &[],
        // The system starts it by this name, and only the system may.
        android_components: &[
            r#"<service android:name="dev.scion.runner.ScionJobService" android:permission="android.permission.BIND_JOB_SERVICE" android:exported="false" />"#,
        ],
    },
];

/// Looks up a module by its canonical name.
#[must_use]
pub fn module(name: &str) -> Option<&'static SdkModule> {
    let name = name.trim();
    WAVE1_MODULES.iter().find(|m| m.name == name)
}

/// Every module name, for `--list` and error messages.
#[must_use]
pub fn module_names() -> Vec<&'static str> {
    WAVE1_MODULES.iter().map(|m| m.name).collect()
}

/// Converts a set of enabled module names into synthetic [`PluginManifest`]s so the enabled SDKs
/// flow through the same `Info.plist` / `AndroidManifest.xml` / `PrivacyInfo.xcprivacy` generators
/// as real plugins. Unknown names are skipped (validated separately by [`validate_modules`]).
///
/// `usage_overrides` maps a plist key to an app-supplied purpose string (from `scion.toml`),
/// replacing the module default.
#[must_use]
pub fn manifests_for(
    enabled: &[String],
    usage_overrides: &BTreeMap<String, String>,
) -> Vec<PluginManifest> {
    let mut out = Vec::new();
    for name in enabled {
        let Some(m) = module(name) else { continue };
        let mut info_plist = BTreeMap::new();
        for usage in m.ios_usage {
            let value = usage_overrides
                .get(usage.key)
                .cloned()
                .unwrap_or_else(|| usage.default.to_string());
            info_plist.insert(usage.key.to_string(), value);
        }
        let mut entitlements = BTreeMap::new();
        for pair in m.ios_entitlements {
            if let Some((k, v)) = pair.split_once('=') {
                entitlements.insert(k.to_string(), v.to_string());
            }
        }
        let privacy_api_types = m
            .privacy_apis
            .iter()
            .map(|api| format!("{}={}", api.category, api.reason))
            .collect();
        out.push(PluginManifest {
            name: format!("scion-sdk-{}", m.slug()),
            version: env!("CARGO_PKG_VERSION").to_string(),
            // A module of the framework has its native half in the hosts, not in a crate of its own.
            native: Vec::new(),
            ios: IosPluginConfig {
                info_plist,
                entitlements,
                privacy_api_types,
                // Cargo links those of a module.
                frameworks: Vec::new(),
                swift_packages: Vec::new(),
                xcframework_url: None,
                xcframework_sha256: None,
            },
            android: AndroidPluginConfig {
                permissions: m.android_permissions.iter().map(|s| s.to_string()).collect(),
                activities: m.android_components.iter().map(|s| s.to_string()).collect(),
                queries: m.android_queries.iter().map(|s| s.to_string()).collect(),
                maven: Vec::new(),
                min_sdk: None,
                aar_url: None,
                aar_sha256: None,
            },
        });
    }
    out
}

/// Partitions requested module names into (known, unknown).
#[must_use]
pub fn validate_modules(requested: &[String]) -> (Vec<String>, Vec<String>) {
    let mut known = Vec::new();
    let mut unknown = Vec::new();
    for name in requested {
        if module(name).is_some() {
            if !known.iter().any(|k| k == name) {
                known.push(name.clone());
            }
        } else if !unknown.iter().any(|u| u == name) {
            unknown.push(name.clone());
        }
    }
    (known, unknown)
}

/// The union of all `Info.plist` usage keys any Wave 1 module can introduce, so `scion check` can
/// flag a usage key present without an enabling module.
#[must_use]
pub fn all_usage_keys() -> Vec<&'static str> {
    let mut keys: Vec<&str> = WAVE1_MODULES
        .iter()
        .flat_map(|m| m.ios_usage.iter().map(|u| u.key))
        .collect();
    keys.sort_unstable();
    keys.dedup();
    keys
}

/// The set of `Info.plist` usage keys the given enabled modules legitimately introduce.
#[must_use]
pub fn enabled_usage_keys(enabled: &[String]) -> Vec<&'static str> {
    let mut keys: Vec<&str> = enabled
        .iter()
        .filter_map(|n| module(n))
        .flat_map(|m| m.ios_usage.iter().map(|u| u.key))
        .collect();
    keys.sort_unstable();
    keys.dedup();
    keys
}

/// Reads an app's enabled `[sdk]` modules (`enabled = [...]`) from `scion.toml`.
#[must_use]
pub fn enabled_modules(project_root: &Path) -> Vec<String> {
    ScionToml::load(project_root)
        .map(|t| t.list("sdk.enabled"))
        .unwrap_or_default()
}

/// Reads per-key `Info.plist` usage overrides from `scion.toml`'s `[sdk.usage]` table.
#[must_use]
pub fn usage_overrides(project_root: &Path) -> BTreeMap<String, String> {
    let Ok(toml) = ScionToml::load(project_root) else {
        return BTreeMap::new();
    };
    all_usage_keys()
        .into_iter()
        .filter_map(|key| {
            let path = format!("sdk.usage.{key}");
            let list = || Some(toml.list(&path)).filter(|items| !items.is_empty()).map(|items| serde_json::json!(items).to_string());
            toml.get(&path).or_else(list).map(|value| (key.to_string(), value))
        })
        .collect()
}

/// The synthetic [`PluginManifest`]s for an app's enabled `[sdk]` modules, so enabled SDKs flow
/// through the same manifest/privacy generators as real plugins. Empty when `[sdk]` is empty.
#[must_use]
pub fn sdk_manifests(project_root: &Path) -> Vec<PluginManifest> {
    app_sdk_manifests(project_root, None)
}

/// [`sdk_manifests`] of an app in `member`, a directory of the workspace at `workspace`. Both have a say,
/// as SCION021 has it: either list enables a module, and where both word an entry the app's own counts.
#[must_use]
pub fn app_sdk_manifests(workspace: &Path, member: Option<&Path>) -> Vec<PluginManifest> {
    let mut enabled = enabled_modules(workspace);
    let mut overrides = usage_overrides(workspace);
    if let Some(member) = member {
        for name in enabled_modules(member) {
            if !enabled.contains(&name) {
                enabled.push(name);
            }
        }
        overrides.extend(usage_overrides(member));
    }
    if enabled.is_empty() { Vec::new() } else { manifests_for(&enabled, &overrides) }
}

/// Rewrites `scion.toml`'s `[sdk]` block so `enabled` is exactly `modules` (sorted, deduped),
/// preserving every other section and the `[sdk.usage]` table. Creates the file / block if absent.
fn write_enabled_block(existing: &str, modules: &[String]) -> String {
    let mut list: Vec<&str> = modules.iter().map(String::as_str).collect();
    list.sort_unstable();
    list.dedup();
    let rendered = list
        .iter()
        .map(|m| format!("\"{m}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let enabled_line = format!("enabled = [{rendered}]");

    let lines: Vec<&str> = existing.lines().collect();
    let mut out: Vec<String> = Vec::new();
    let mut in_sdk = false;
    let mut wrote_enabled = false;
    let mut saw_sdk = false;
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();
        let is_header = trimmed.starts_with('[') && trimmed.ends_with(']');
        if is_header {
            // Leaving the [sdk] table: make sure the enabled line was written.
            if in_sdk && !wrote_enabled {
                out.push(enabled_line.clone());
                wrote_enabled = true;
            }
            in_sdk = trimmed == "[sdk]";
            if in_sdk {
                saw_sdk = true;
            }
            out.push(line.to_string());
            i += 1;
            continue;
        }
        if in_sdk && trimmed.starts_with("enabled") && trimmed[7..].trim_start().starts_with('=') {
            // Replace the existing enabled assignment, skipping a multi-line array body.
            out.push(enabled_line.clone());
            wrote_enabled = true;
            let mut rest = trimmed.to_string();
            while !rest.contains(']') && i + 1 < lines.len() {
                i += 1;
                rest = lines[i].trim().to_string();
            }
            i += 1;
            continue;
        }
        out.push(line.to_string());
        i += 1;
    }
    if in_sdk && !wrote_enabled {
        out.push(enabled_line.clone());
    }
    let mut text = out.join("\n");
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    if !saw_sdk {
        if !text.is_empty() && !text.ends_with("\n\n") {
            text.push('\n');
        }
        text.push_str("[sdk]\n");
        text.push_str(&enabled_line);
        text.push('\n');
    }
    text
}

/// `cargo` with `features` turned on in the line the whole app has Scion from: the one of `[workspace.dependencies]`, or that of a
/// package without a workspace. `None` when there is no such line that can be read as one.
fn switch_on(cargo: &str, features: &[&str]) -> Option<String> {
    let of_table = |table: &str| {
        let mut current = None;
        let mut offset = 0;
        for line in cargo.split_inclusive('\n') {
            let at = offset;
            offset += line.len();
            if let Some(header) = crate::plugin::table_header(line) {
                current = Some(header);
            } else if current == Some(table)
                && line.split_once('=').is_some_and(|(key, value)| key.trim() == "scion" && value.trim_start().starts_with('{'))
                && crate::plugin::strip_toml_comment(line).trim_end().ends_with('}')
            {
                return Some((at, line));
            }
        }
        None
    };
    let (at, line) = of_table("workspace.dependencies").or_else(|| of_table("dependencies"))?;
    let missing: Vec<String> = features.iter().map(|f| format!("\"{f}\"")).filter(|f| !line.contains(f.as_str())).collect();
    if missing.is_empty() {
        return Some(cargo.to_string());
    }
    let missing = missing.join(", ");
    let changed = match line.split_once("features = [") {
        Some((before, rest)) => {
            let (own, after) = rest.split_once(']')?;
            let own = own.trim().trim_end_matches(',');
            let between = if own.is_empty() { "" } else { ", " };
            format!("{before}features = [{own}{between}{missing}]{after}")
        }
        None => {
            let end = line.rfind('}')?;
            format!("{}, features = [{missing}] {}", line[..end].trim_end(), &line[end..])
        }
    };
    Some(format!("{}{changed}{}", &cargo[..at], &cargo[at + line.len()..]))
}

/// Runs `scion add <module...>` / `scion add --list`.
///
/// Enables each named Wave 1 module: unions it into `scion.toml`'s `[sdk] enabled` list and prints
/// the Cargo feature to turn on plus the native frameworks, permissions, usage strings and
/// Required-Reason privacy APIs the module introduces.
///
/// # Errors
/// On unknown module names (listing the valid ones) or when `scion.toml` cannot be written.
pub fn run(args: &[String]) -> Result<(), String> {
    if args.iter().any(|a| a == "--list") || args.is_empty() {
        println!("Wave 1 SDK modules (scion add <module...>):\n");
        for m in WAVE1_MODULES {
            println!("  {:<16} {}", m.name, m.summary);
        }
        return Ok(());
    }

    let requested: Vec<String> = args.iter().filter(|a| !a.starts_with('-')).cloned().collect();
    if requested.is_empty() {
        return Err("usage: scion add <module...>  (see `scion add --list`)".to_string());
    }
    let (known, unknown) = validate_modules(&requested);
    if !unknown.is_empty() {
        return Err(format!(
            "unknown SDK module(s): {}. Valid modules: {}",
            unknown.join(", "),
            module_names().join(", ")
        ));
    }

    let project_root = std::env::current_dir().map_err(|e| e.to_string())?;
    let toml_path = project_root.join("scion.toml");
    let existing = match std::fs::read_to_string(&toml_path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("failed to read {}: {e}", toml_path.display())),
    };

    let mut union = enabled_modules(&project_root);
    let mut added = Vec::new();
    for m in &known {
        if !union.iter().any(|u| u == m) {
            union.push(m.clone());
            added.push(m.clone());
        }
    }
    let updated = write_enabled_block(&existing, &union);
    std::fs::write(&toml_path, &updated).map_err(|e| format!("failed to write {}: {e}", toml_path.display()))?;

    if added.is_empty() {
        println!("Already enabled: {}", known.join(", "));
    } else {
        println!("Enabled SDK module(s): {}", added.join(", "));
    }
    let features: Vec<&str> = known.iter().filter_map(|m| module(m)).map(|module| module.feature).collect();
    let cargo_path = project_root.join("Cargo.toml");
    let cargo = std::fs::read_to_string(&cargo_path).unwrap_or_default();
    match switch_on(&cargo, &features) {
        Some(changed) => {
            if changed != cargo {
                std::fs::write(&cargo_path, changed).map_err(|e| format!("failed to write {}: {e}", cargo_path.display()))?;
            }
            println!("Turned on in Cargo.toml, for every crate of the app that has `scion.workspace = true`: {}", features.join(", "));
        }
        None => {
            println!("\nAdd these Cargo features to your app crate (scion = {{ ..., features = [...] }}):");
            for feature in &features {
                println!("  scion/{feature}");
            }
        }
    }
    for m in &known {
        println!("Call it as `scion::sdk::{}::..`", m.replace('-', "_"));
    }
    for m in &known {
        let Some(module) = module(m) else { continue };
        println!("\n[{}]", module.name);
        if !module.ios_frameworks.is_empty() {
            println!("  iOS frameworks   : {}", module.ios_frameworks.join(", "));
        }
        for u in module.ios_usage {
            println!("  Info.plist       : {} = \"{}\"", u.key, u.default);
        }
        for e in module.ios_entitlements {
            println!("  Entitlement      : {e}");
        }
        for p in module.privacy_apis {
            println!("  Privacy API      : {} ({})", p.category, p.reason);
        }
        for p in module.android_permissions {
            println!("  Android perm     : {p}");
        }
        for c in module.android_components {
            println!("  Android manifest : {c}");
        }
    }
    println!(
        "\nGenerated into Info.plist / AndroidManifest.xml / PrivacyInfo.xcprivacy on the next \
         `scion build` / `scion ship`. Override a usage string under [sdk.usage] in scion.toml."
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The code of a module and its permission are two switches, and a person used to throw the first by hand in the right crate.
    #[test]
    fn a_module_is_turned_on_where_the_whole_app_has_scion_from() {
        let on = |cargo: &str| switch_on(cargo, &["sdk-photos", "sdk-push"]);
        let made = "[workspace.dependencies]\nscion = { package = \"scion-framework\", path = \"../crates/scion\" }\nhome = { path = \"home\" }\n\n[dependencies]\nscion.workspace = true\n";
        let once = on(made).unwrap();
        assert_eq!(once, made.replace("crates/scion\" }", "crates/scion\", features = [\"sdk-photos\", \"sdk-push\"] }"));
        assert_eq!(on(&once).unwrap(), once, "a second time changes nothing");
        let one = "[dependencies]\nscion = { workspace = true, features = [\"sdk-photos\"] } # ours\n";
        assert_eq!(on(one).unwrap(), "[dependencies]\nscion = { workspace = true, features = [\"sdk-photos\", \"sdk-push\"] } # ours\n");
        assert_eq!(on("[dependencies]\nscion = { path = \"x\", features = [] }\n").unwrap(), "[dependencies]\nscion = { path = \"x\", features = [\"sdk-photos\", \"sdk-push\"] }\n");
        // What it cannot read is left alone, and the person is told what to write.
        for other in ["", "[dependencies]\nscion = \"0.1\"\n", "[dependencies]\nscion.workspace = true\n", "[dependencies]\nscion = { path = \"x\",\n features = [] }\n", "[package.metadata]\nscion = { a = 1 }\n"] {
            assert_eq!(on(other), None, "{other}");
        }
    }

    #[test]
    fn registry_is_complete_and_well_formed() {
        assert_eq!(WAVE1_MODULES.len(), 25, "Wave 1 has 20 modules; background-tasks, background-push, app-group, transfers and notifications came after it");
        for m in WAVE1_MODULES {
            assert!(m.feature.starts_with("sdk-"), "{} feature must be sdk-*", m.name);
            assert_eq!(m.slug(), m.name.trim_start_matches(""), "slug derives from feature");
            assert!(!m.summary.is_empty());
            // Android permission names are fully qualified.
            for p in m.android_permissions {
                assert!(p.starts_with("android.permission."), "{p} must be fully qualified");
            }
            // Privacy reasons look like Apple codes (XXXX.N).
            for api in m.privacy_apis {
                assert!(api.category.starts_with("NSPrivacyAccessedAPICategory"));
                assert!(api.reason.contains('.'));
            }
        }
        // Names are unique.
        let mut names = module_names();
        let before = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), before, "module names are unique");
    }

    #[test]
    fn empty_enabled_set_contributes_nothing() {
        let manifests = manifests_for(&[], &BTreeMap::new());
        assert!(manifests.is_empty(), "no [sdk] entries => no manifest contributions");
        assert!(enabled_usage_keys(&[]).is_empty());
    }

    #[test]
    fn camera_module_maps_to_framework_permission_and_usage() {
        let enabled = vec!["camera".to_string()];
        let manifests = manifests_for(&enabled, &BTreeMap::new());
        assert_eq!(manifests.len(), 1);
        let cam = &manifests[0];
        assert_eq!(cam.name, "scion-sdk-camera");
        assert_eq!(
            cam.ios.info_plist.get("NSCameraUsageDescription").map(String::as_str),
            Some("Capture photos and video, and scan QR codes.")
        );
        assert!(cam.android.permissions.iter().any(|p| p == "android.permission.CAMERA"));
        assert_eq!(enabled_usage_keys(&enabled), ["NSCameraUsageDescription"]);
    }

    #[test]
    fn usage_override_replaces_the_default_string() {
        let mut overrides = BTreeMap::new();
        overrides.insert(
            "NSCameraUsageDescription".to_string(),
            "Scan product barcodes at checkout.".to_string(),
        );
        let manifests = manifests_for(&["camera".to_string()], &overrides);
        assert_eq!(
            manifests[0].ios.info_plist.get("NSCameraUsageDescription").map(String::as_str),
            Some("Scan product barcodes at checkout.")
        );
    }

    #[test]
    fn push_adds_aps_entitlement_and_post_notifications_permission() {
        let manifests = manifests_for(&["push".to_string()], &BTreeMap::new());
        let push = &manifests[0];
        assert_eq!(push.ios.entitlements.get("aps-environment").map(String::as_str), Some("development"));
        assert!(push.android.permissions.iter().any(|p| p == "android.permission.POST_NOTIFICATIONS"));
        // Push needs no Info.plist usage string.
        assert!(push.ios.info_plist.is_empty());
    }

    /// An app that only reminds the user asked for Apple's push service, and could not be shipped without a profile for it.
    #[test]
    fn what_the_phone_shows_by_itself_needs_no_entitlement() {
        let of = |name: &str| manifests_for(&[name.to_string()], &BTreeMap::new()).remove(0);
        let (own, push) = (of("notifications"), of("push"));
        assert!(own.ios.entitlements.is_empty() && !own.android.activities.is_empty());
        assert!(crate::signing::refuse_profile_without_push(b"no profile that anybody could read", std::slice::from_ref(&own)).is_ok());
        assert_eq!((&own.android.permissions, &own.android.activities), (&push.android.permissions, &push.android.activities));
        // What a module brings is in its own declaration, so that an app may list the one and leave out the others.
        for module in WAVE1_MODULES {
            for brought in module.brings().iter().map(|name| super::module(name).unwrap()) {
                assert!(brought.android_permissions.iter().all(|it| module.android_permissions.contains(it)), "{}", module.name);
                assert!(brought.android_components.iter().all(|it| module.android_components.contains(it)), "{}", module.name);
                assert!(brought.ios_entitlements.iter().all(|it| module.ios_entitlements.contains(it)), "{}", module.name);
            }
        }
    }

    /// What Google allows below `<queries>` and `<application>`: `aapt2` refuses anything else there.
    #[test]
    fn every_android_fragment_belongs_where_it_is_merged() {
        let element = |fragment: &str| -> String {
            fragment.trim_start_matches('<').chars().take_while(|c| c.is_ascii_alphabetic() || *c == '-').collect()
        };
        let in_application = ["activity", "activity-alias", "service", "receiver", "provider", "meta-data"];
        for m in WAVE1_MODULES {
            for fragment in m.android_queries {
                assert!(["package", "intent", "provider"].contains(&element(fragment).as_str()), "{}: {fragment}", m.name);
            }
            for fragment in m.android_components {
                assert!(in_application.contains(&element(fragment).as_str()), "{}: {fragment}", m.name);
            }
        }
        let names: Vec<String> = module_names().iter().map(|name| name.to_string()).collect();
        for manifest in manifests_for(&names, &BTreeMap::new()) {
            for fragment in &manifest.android.activities {
                assert!(in_application.contains(&element(fragment).as_str()), "{}: {fragment}", manifest.name);
            }
        }
    }

    /// Android starts the task by the class that the manifest names, so the two have to agree.
    #[test]
    fn background_tasks_declare_their_service_inside_the_application() {
        let bearers: Vec<&str> = WAVE1_MODULES.iter().filter(|m| !m.android_components.is_empty()).map(|m| m.name).collect();
        assert_eq!(bearers, ["notifications", "push", "background-push", "share", "transfers", "background-tasks"]);
        let base = "<manifest>\n    <application>\n    </application>\n</manifest>\n";
        let merged = crate::plugin::merge_android_manifest(base, &manifests_for(&["background-tasks".to_string()], &BTreeMap::new()));
        let (_, application) = merged.split_once("<application>").unwrap();
        let service = &application[application.find("<service").unwrap()..application.find("</application>").unwrap()];
        assert!(service.contains("android:permission=\"android.permission.BIND_JOB_SERVICE\"") && service.contains("android:exported=\"false\""));
        let class = service.split('"').nth(1).unwrap();
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../../templates/android-runner/src/{}.java", class.replace('.', "/")));
        assert!(std::fs::read_to_string(source).unwrap().contains(" extends JobService"), "{class}");
    }

    /// `scion check` lets an app of a workspace declare its modules in its own `scion.toml`, so a package
    /// built from the workspace has to read it. It read the root's alone, and the calls failed on the device.
    #[test]
    fn a_workspace_app_is_packaged_with_the_modules_of_its_own_scion_toml() {
        let root = crate::ship::TempDirGuard::new("workspace_sdk").unwrap();
        let write = |path: &str, text: &str| {
            let path = root.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write("Cargo.toml", "[workspace]\nresolver = \"2\"\nmembers = [\"apps/one\", \"apps/two\"]\n");
        for app in ["one", "two"] {
            write(&format!("apps/{app}/Cargo.toml"), &format!("[package]\nname = \"{app}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"));
            write(&format!("apps/{app}/src/lib.rs"), "");
        }
        write("scion.toml", "[sdk]\nenabled = [\"haptics\", \"camera\"]\n[sdk.usage]\nNSCameraUsageDescription = \"Everyone.\"\n");
        write("apps/one/scion.toml", "[sdk]\nenabled = [\"camera\", \"background-tasks\"]\n[sdk.usage]\nNSCameraUsageDescription = \"One.\"\n");
        let manifests = |app: &str| crate::plugin::discover_app_plugins(root.path(), app).unwrap();
        let named = |found: &[PluginManifest]| found.iter().map(|m| m.name.clone()).collect::<Vec<_>>();
        let one = manifests("one");
        assert_eq!(named(&one), ["scion-sdk-haptics", "scion-sdk-camera", "scion-sdk-background-tasks"], "each once");
        assert_eq!(one[1].ios.info_plist["NSCameraUsageDescription"], "One.");
        assert!(one[2].android.activities[0].contains("ScionJobService"));
        assert_eq!(named(&manifests("two")), ["scion-sdk-haptics", "scion-sdk-camera"], "the other app's are not its own");
    }

    #[test]
    fn ios_background_tasks_get_their_modes_and_the_identifiers_of_the_app() {
        let app = crate::ship::TempDirGuard::new("background_identifiers").unwrap();
        let toml = "[sdk]\nenabled = [\"background-tasks\"]\n[sdk.usage]\nBGTaskSchedulerPermittedIdentifiers = [\"com.example.a\", \"com.example.b\"]\n";
        std::fs::write(app.path().join("scion.toml"), toml).unwrap();
        let plist = crate::plugin::merge_ios_plist("<dict>\n</dict>\n", &sdk_manifests(app.path()));
        let flat: String = plist.split_whitespace().collect();
        for (key, items) in [("UIBackgroundModes", ["fetch", "processing"]), ("BGTaskSchedulerPermittedIdentifiers", ["com.example.a", "com.example.b"])] {
            let want = format!("<key>{key}</key><array><string>{}</string><string>{}</string></array>", items[0], items[1]);
            assert!(flat.contains(&want), "{plist}");
        }
    }

    /// The same question put to the tool that has the last word.
    #[test]
    fn aapt2_links_the_manifest_of_every_module() {
        use crate::android_sdk::{platform_jar, tool};
        use crate::paths::find_android_sdk;
        use crate::ship::{AndroidReleaseSpec, TempDirGuard, generate_android_release_manifest};
        let tools = find_android_sdk()
            .and_then(|sdk| Some((tool(&sdk, "aapt2").ok()?, platform_jar(&sdk).ok()?)));
        let Some((aapt2, platform)) = tools else {
            eprintln!("not executed: no Android SDK with aapt2 and a platform");
            return;
        };
        let base: String = generate_android_release_manifest(&AndroidReleaseSpec {
            package_id: "com.scion.modules".into(),
            app_label: "Modules".into(),
            native_lib: "modules".into(),
            version_name: "0.1.0".into(),
            version_code: 1,
        })
        .lines()
        // They name resources, and there are none here.
        .filter(|line| !line.contains("=\"@"))
        .map(|line| format!("{line}\n"))
        .collect();
        let dir = TempDirGuard::new("module_manifests").unwrap();
        let every: Vec<String> = module_names().iter().map(|name| name.to_string()).collect();
        for enabled in every.iter().map(std::slice::from_ref).chain([every.as_slice()]) {
            let merged = crate::plugin::merge_android_manifest(&base, &manifests_for(enabled, &BTreeMap::new()));
            let manifest = dir.path().join("AndroidManifest.xml");
            std::fs::write(&manifest, &merged).unwrap();
            let linked = std::process::Command::new(&aapt2)
                .args(["link", "-I"])
                .arg(&platform)
                .arg("--manifest")
                .arg(&manifest)
                .arg("-o")
                .arg(dir.path().join("out.apk"))
                .output()
                .unwrap();
            assert!(linked.status.success(), "{enabled:?}: {}\n{merged}", String::from_utf8_lossy(&linked.stderr));
        }
    }

    #[test]
    fn filesystem_declares_required_reason_privacy_apis() {
        let manifests = manifests_for(&["filesystem".to_string()], &BTreeMap::new());
        let apis = &manifests[0].ios.privacy_api_types;
        assert!(apis.iter().any(|a| a.starts_with("NSPrivacyAccessedAPICategoryFileTimestamp=")));
        assert!(apis.iter().any(|a| a.starts_with("NSPrivacyAccessedAPICategoryDiskSpace=")));
    }

    #[test]
    fn write_block_creates_appends_and_replaces_preserving_other_sections() {
        // Create in an empty file.
        let created = write_enabled_block("", &["camera".to_string(), "push".to_string()]);
        assert!(created.contains("[sdk]"));
        assert!(created.contains(r#"enabled = ["camera", "push"]"#));

        // Append [sdk] to a file that has other sections, untouched.
        let existing = "[ios]\nteam_id = \"ABC\"\n\n[android]\npackage = \"com.x\"\n";
        let appended = write_enabled_block(existing, &["haptics".to_string()]);
        assert!(appended.contains("[ios]"));
        assert!(appended.contains("team_id = \"ABC\""));
        assert!(appended.contains("[android]"));
        assert!(appended.contains("[sdk]"));
        assert!(appended.contains(r#"enabled = ["haptics"]"#));

        // Replace a single-line enabled array inside an existing [sdk], preserving usage overrides.
        let with_sdk = "[sdk]\nenabled = [\"camera\"]\n[sdk.usage]\nNSCameraUsageDescription = \"Scan.\"\n";
        let replaced = write_enabled_block(with_sdk, &["camera".to_string(), "location".to_string()]);
        assert!(replaced.contains(r#"enabled = ["camera", "location"]"#));
        assert!(replaced.contains("[sdk.usage]"));
        assert!(replaced.contains("NSCameraUsageDescription = \"Scan.\""));
        assert_eq!(replaced.matches("enabled = ").count(), 1, "exactly one enabled line");

        // Replace a multi-line enabled array.
        let multiline = "[sdk]\nenabled = [\n  \"camera\",\n  \"push\",\n]\nother = 1\n";
        let flattened = write_enabled_block(multiline, &["device".to_string()]);
        assert!(flattened.contains(r#"enabled = ["device"]"#));
        assert!(flattened.contains("other = 1"));
        assert!(!flattened.contains("\"camera\","), "old multi-line body removed");
    }

    #[test]
    fn write_block_is_idempotent_and_sorted() {
        let once = write_enabled_block("", &["push".to_string(), "camera".to_string()]);
        let twice = write_enabled_block(&once, &["camera".to_string(), "push".to_string()]);
        assert_eq!(once, twice);
        // Sorted regardless of input order.
        assert!(once.contains(r#"enabled = ["camera", "push"]"#));
    }

    #[test]
    fn validate_dedups_known_and_collects_unknown() {
        let (known, unknown) = validate_modules(&[
            "camera".to_string(),
            "camera".to_string(),
            "teleport".to_string(),
        ]);
        assert_eq!(known, ["camera"]);
        assert_eq!(unknown, ["teleport"]);
    }
}
