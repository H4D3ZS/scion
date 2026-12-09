//! Invariants of the embedded 150-entry plugin catalog.

use std::collections::{BTreeMap, BTreeSet};

use scion_plugin::catalog::{OperationKind, PlistValue};
use scion_plugin::{Category, PluginCatalog, PluginEntry, PluginTier};

fn catalog() -> &'static PluginCatalog {
    PluginCatalog::builtin().expect("embedded catalog parses")
}

fn entry(slug: &str) -> &'static PluginEntry {
    catalog().get(slug).unwrap_or_else(|| panic!("no '{slug}'"))
}

fn slugs(entries: &[&PluginEntry]) -> Vec<String> {
    entries.iter().map(|e| e.slug.clone()).collect()
}

#[test]
fn catalog_holds_150_unique_slugs_in_the_agreed_categories_and_tiers() {
    // (category, "slug:tier ...") exactly as the catalog was specified.
    let expected = [
        ("payments", "revenuecat:B stripe:C storekit2:B play-billing:B adapty:B superwall:C qonversion:B paypal-braintree:C adyen:C square-inapp:C razorpay:C paymongo:A xendit:A lemon-squeezy:A plaid:C paystack:A"),
        ("auth", "apple-auth:B google-auth:B passkeys:B clerk:A auth0:B firebase-auth:C supabase-auth:A cognito:A oidc-appauth:B stytch:A facebook-login:C oauth-social:B twilio-verify:A kyc-persona:C"),
        ("backend", "supabase:A firestore:C firebase-rtdb:C appwrite:A pocketbase:A convex:A powersync:C electricsql:A sqlite-local:B sqlcipher:C aws-amplify:C graphql-client:A socketio:A pusher-ably:A"),
        ("messaging", "apns:B fcm:C onesignal:B expo-push:A braze:C customerio:A clevertap:C knock-novu:A local-notifications:B live-activities:B"),
        ("analytics", "sentry:A crashlytics:C bugsnag:C datadog-rum:C newrelic-mobile:C posthog:A mixpanel:A amplitude:A segment:A rudderstack:A firebase-analytics:C statsig:A launchdarkly:A growthbook:A remote-config:A opentelemetry:A"),
        ("maps", "apple-mapkit:B google-maps:C mapbox:C maplibre:C geolocation:B geofencing:B places-autocomplete:A radar:C hypertrack:C turn-by-turn:C what3words:A compass-motion:B"),
        ("media", "camera:B qr-scanner:B photo-picker:B image-editor:B video-player:B mux-video:A cloudflare-stream:A audio-io:B background-audio:B lottie:C rive:C pdf-kit:B doc-scanner:B screen-capture:B ar-view:B cloudinary:A tus-upload:A ffmpeg-lite:C"),
        ("ai", "llama-cpp:C apple-fm:B coreml:B litert:C onnx-runtime:C mediapipe:C vision-ocr:B mlkit-ocr:C speech-to-text:B text-to-speech:B whisper-cpp:C face-liveness:B device-translate:B sqlite-vec:C"),
        ("rtc", "livekit:C daily-webrtc:C agora:C twilio-rtc:C stream-chat:A sendbird:A callkit:B pushkit-voip:B"),
        ("growth", "universal-links:B branch:C appsflyer:C adjust:C singular:C rating-prompt:B app-update:B share-sheet:B"),
        ("hardware", "biometrics:B secure-storage:B ble:B nfc:B healthkit:B health-connect:C contacts:B calendar:B file-picker:B haptics:B network-info:B device-power:B background-tasks:B home-widgets:B"),
        ("compliance", "admob:C applovin-max:C unity-levelplay:C app-tracking:B gdpr-consent:C device-attestation:B"),
    ];
    let mut actual: BTreeMap<String, String> = BTreeMap::new();
    for e in catalog().entries() {
        actual.insert(e.slug.clone(), format!("{}:{}", e.category, e.tier));
    }
    let mut wanted: BTreeMap<String, String> = BTreeMap::new();
    for (category, list) in expected {
        for item in list.split(' ') {
            let (slug, tier) = item.split_once(':').unwrap();
            let previous = wanted.insert(slug.to_string(), format!("{category}:{tier}"));
            assert!(previous.is_none(), "duplicate slug {slug}");
        }
    }
    assert_eq!(actual, wanted);
    assert_eq!(catalog().entries().len(), 150);
    assert_eq!(actual.len(), 150);
}

#[test]
fn every_entry_is_internally_consistent() {
    const RESERVED: &[&str] = &[
        "new", "linked", "configure", "from_secure_storage", "with_base_url", "with_header",
        "open_queue", "flush", "build", "as", "async", "await", "box", "break", "const",
        "continue", "do", "else", "enum", "extern", "fn", "for", "if", "impl", "in", "let",
        "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "self", "static", "struct",
        "super", "trait", "try", "type", "unsafe", "use", "where", "while", "yield",
    ];
    let snake = |s: &str| {
        s.starts_with(|c: char| c.is_ascii_lowercase())
            && s.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    };
    for e in catalog().entries() {
        let slug = &e.slug;
        assert!(!e.summary.ends_with('.'), "{slug}: summary is a phrase");
        assert!(e.platforms.ios || e.platforms.android, "{slug}: no platform");
        assert!(!e.operations.is_empty(), "{slug}: no operations");

        let mut names = BTreeSet::new();
        for op in &e.operations {
            assert!(names.insert(&op.name), "{slug}: duplicate {}", op.name);
            assert!(snake(&op.name), "{slug}: {} is not snake_case", op.name);
            assert!(!RESERVED.contains(&op.name.as_str()), "{slug}: {}", op.name);
        }
        for secret in &e.env_secrets {
            assert!(
                secret
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_'),
                "{slug}: {secret}"
            );
        }
        assert_eq!(
            e.env_secrets.iter().collect::<BTreeSet<_>>().len(),
            e.env_secrets.len(),
            "{slug}: duplicate secret"
        );
        for permission in &e.android_permissions {
            let qualified = permission.contains(".permission.") || permission.starts_with("com.");
            assert!(qualified, "{slug}: {permission}");
        }
        for dep in &e.android_maven_deps {
            assert_eq!(dep.split(':').count(), 3, "{slug}: {dep}");
        }

        if !e.platforms.ios {
            assert!(e.ios_frameworks.is_empty(), "{slug}");
            assert!(e.ios_plist_keys.is_empty(), "{slug}");
            assert!(e.ios_entitlements.is_empty(), "{slug}");
        }
        if !e.platforms.android {
            assert!(e.android_permissions.is_empty(), "{slug}");
            assert!(e.android_maven_deps.is_empty(), "{slug}");
        }
        match e.tier {
            PluginTier::TierA => {
                assert!(!e.env_secrets.is_empty(), "{slug}: no credential");
                assert!(e.base_url.is_empty() || e.base_url.starts_with("https://"));
                assert!(e.ios_frameworks.is_empty() && e.android_maven_deps.is_empty());
                assert!(e.quickstart_snippet.contains("from_secure_storage"));
                assert_eq!(
                    e.base_url.is_empty(),
                    e.quickstart_snippet.contains("with_base_url"),
                    "{slug}"
                );
            }
            PluginTier::TierB | PluginTier::TierC => {
                assert!(!e.platforms.web, "{slug}: native plugins have no web build");
                assert!(e.quickstart_snippet.contains("linked()"), "{slug}");
            }
        }
        if e.tier == PluginTier::TierC && slug != "llama-cpp" {
            assert!(
                !e.ios_frameworks.is_empty() || !e.android_maven_deps.is_empty(),
                "{slug}: a Tier C plugin names its native artifact"
            );
        }
        let use_line = format!("use scion_plugin_{}::", slug.replace('-', "_"));
        assert!(e.quickstart_snippet.contains(&use_line), "{slug}");
    }
}

#[test]
fn exactly_the_telemetry_plugins_queue_events_offline() {
    let queued: BTreeSet<&str> = catalog()
        .entries()
        .iter()
        .filter(|e| {
            e.operations
                .iter()
                .any(|op| matches!(op.kind, OperationKind::Http { queued: true, .. }))
        })
        .map(|e| e.slug.as_str())
        .collect();
    let expected = [
        "posthog", "mixpanel", "amplitude", "segment", "rudderstack", "sentry", "opentelemetry",
    ];
    assert_eq!(queued, BTreeSet::from(expected));
}

#[test]
fn sign_in_plugins_start_without_the_token_they_obtain() {
    for slug in ["clerk", "pocketbase", "stytch", "twilio-verify"] {
        assert_eq!(entry(slug).required_secrets().count(), 0, "{slug}");
    }
    assert_eq!(entry("supabase").required_secrets().collect::<Vec<_>>(), ["SUPABASE_ANON_KEY"]);
    for e in catalog().entries() {
        for secret in &e.optional_secrets {
            assert!(e.env_secrets.contains(secret), "{}: {secret}", e.slug);
        }
    }
}

#[test]
fn usage_descriptions_are_complete_sentences() {
    let mut seen = 0;
    for e in catalog().entries() {
        for plist in &e.ios_plist_keys {
            if !plist.key.ends_with("UsageDescription") {
                continue;
            }
            seen += 1;
            let PlistValue::Text(text) = &plist.value else {
                panic!("{}: {} must be a string", e.slug, plist.key);
            };
            // App Review rejects empty, placeholder and terse purpose strings.
            assert!(text.len() >= 30 && text.ends_with('.'), "{}: {text}", e.slug);
            assert!(!text.contains("REPLACE"), "{}: {text}", e.slug);
        }
    }
    assert!(seen > 40, "only {seen} usage descriptions found");
}

#[test]
fn privacy_sensitive_plugins_declare_their_usage_descriptions_and_permissions() {
    const CAMERA: &str = "NSCameraUsageDescription";
    const MIC: &str = "NSMicrophoneUsageDescription";
    const LOCATION: &str = "NSLocationWhenInUseUsageDescription";
    const TRACKING: &str = "NSUserTrackingUsageDescription";
    let ios: &[(&str, &[&str])] = &[
        (CAMERA, &[
            "camera", "qr-scanner", "doc-scanner", "ar-view", "face-liveness", "vision-ocr",
            "mlkit-ocr", "mediapipe", "kyc-persona", "livekit", "daily-webrtc", "agora",
            "twilio-rtc",
        ]),
        (MIC, &[
            "camera", "audio-io", "speech-to-text", "whisper-cpp", "screen-capture", "callkit",
            "livekit", "daily-webrtc", "agora", "twilio-rtc",
        ]),
        ("NSSpeechRecognitionUsageDescription", &["speech-to-text"]),
        ("NSFaceIDUsageDescription", &["biometrics", "secure-storage"]),
        (LOCATION, &[
            "geolocation", "geofencing", "apple-mapkit", "google-maps", "mapbox", "maplibre",
            "radar", "hypertrack", "turn-by-turn",
        ]),
        ("NSLocationAlwaysAndWhenInUseUsageDescription", &["geofencing", "radar", "hypertrack"]),
        ("NSBluetoothAlwaysUsageDescription", &["ble"]),
        ("NFCReaderUsageDescription", &["nfc"]),
        ("NSHealthShareUsageDescription", &["healthkit"]),
        ("NSHealthUpdateUsageDescription", &["healthkit"]),
        ("NSContactsUsageDescription", &["contacts"]),
        ("NSCalendarsFullAccessUsageDescription", &["calendar"]),
        // Scion apps run on iOS 15 and 16, which still read the older key.
        ("NSCalendarsUsageDescription", &["calendar"]),
        ("NSRemindersUsageDescription", &["calendar"]),
        ("NSMotionUsageDescription", &["compass-motion"]),
        (TRACKING, &[
            "app-tracking", "admob", "applovin-max", "unity-levelplay", "branch", "appsflyer",
            "adjust", "singular",
        ]),
    ];
    for (key, plugins) in ios {
        for slug in *plugins {
            assert!(
                entry(slug).ios_plist_keys.iter().any(|p| p.key == *key),
                "{slug} must declare {key}"
            );
        }
    }

    let android: &[(&str, &[&str])] = &[
        ("android.permission.CAMERA", &["camera", "qr-scanner", "ar-view", "face-liveness", "livekit"]),
        ("android.permission.RECORD_AUDIO", &["audio-io", "speech-to-text", "livekit"]),
        ("android.permission.ACCESS_FINE_LOCATION", &["geolocation", "geofencing", "mapbox"]),
        ("android.permission.ACCESS_BACKGROUND_LOCATION", &["geofencing"]),
        ("android.permission.USE_BIOMETRIC", &["biometrics"]),
        // Scion apps run on Android 7 and later, where pre-12 devices need the older permissions.
        ("android.permission.BLUETOOTH", &["ble"]),
        ("android.permission.BLUETOOTH_ADMIN", &["ble"]),
        ("android.permission.USE_FINGERPRINT", &["biometrics"]),
        ("android.permission.BLUETOOTH_SCAN", &["ble"]),
        ("android.permission.BLUETOOTH_CONNECT", &["ble"]),
        ("android.permission.NFC", &["nfc"]),
        ("android.permission.READ_CONTACTS", &["contacts"]),
        ("android.permission.READ_CALENDAR", &["calendar"]),
        ("android.permission.POST_NOTIFICATIONS", &["fcm", "onesignal", "local-notifications"]),
        ("android.permission.health.READ_STEPS", &["health-connect"]),
        ("com.google.android.gms.permission.AD_ID", &["admob", "appsflyer"]),
    ];
    for (permission, plugins) in android {
        for slug in *plugins {
            assert!(
                entry(slug).android_permissions.iter().any(|p| p == permission),
                "{slug} must declare {permission}"
            );
        }
    }

    let entitlements: &[(&str, &str)] = &[
        ("apple-auth", "com.apple.developer.applesignin"),
        ("apns", "aps-environment"),
        ("nfc", "com.apple.developer.nfc.readersession.formats"),
        ("healthkit", "com.apple.developer.healthkit"),
        ("device-attestation", "com.apple.developer.devicecheck.appattest-environment"),
        ("universal-links", "com.apple.developer.associated-domains"),
    ];
    for (slug, key) in entitlements {
        assert!(
            entry(slug).ios_entitlements.iter().any(|e| e.key == *key),
            "{slug} must declare {key}"
        );
    }
}

#[test]
fn search_filters_and_ranks() {
    let catalog = catalog();
    assert_eq!(catalog.search("").len(), 150);
    assert_eq!(catalog.search("   ").len(), 150);
    assert!(catalog.search("no-such-plugin-anywhere").is_empty());

    // An exact slug outranks other mentions of the word.
    assert_eq!(catalog.search("stripe")[0].slug, "stripe");
    assert_eq!(catalog.search("sentry")[0].slug, "sentry");
    assert_eq!(catalog.search("supabase")[0].slug, "supabase");
    assert!(slugs(&catalog.search("supabase")).contains(&"supabase-auth".into()));

    // Case-insensitive; every word must match; keywords reach frameworks and permissions.
    assert_eq!(catalog.search("FACE id")[0].slug, "biometrics");
    assert!(slugs(&catalog.search("CoreBluetooth")).contains(&"ble".into()));
    assert!(slugs(&catalog.search("bluetooth_scan")).contains(&"ble".into()));
    assert!(catalog.search("stripe bluetooth").is_empty());
    assert!(catalog.search("payments").len() >= 16);

    let compliance = catalog.by_category(Category::Compliance);
    assert_eq!(
        slugs(&compliance),
        ["admob", "applovin-max", "unity-levelplay", "app-tracking", "gdpr-consent", "device-attestation"]
    );
    let total: usize = Category::ALL
        .into_iter()
        .map(|c| catalog.by_category(c).len())
        .sum();
    assert_eq!(total, 150);
    let counts = [PluginTier::TierA, PluginTier::TierB, PluginTier::TierC]
        .map(|tier| catalog.by_tier(tier).len());
    assert_eq!(counts, [39, 59, 52]);
    assert!(catalog.get("paymongo").is_some());
    assert!(catalog.get("PayMongo").is_none());
}
