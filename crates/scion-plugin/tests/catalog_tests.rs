//! Invariants of the embedded 151-entry plugin catalog.

use std::collections::{BTreeMap, BTreeSet};

use scion_plugin::catalog::{OperationKind, PlistValue};
use scion_plugin::{Category, Defect, Phone, Place, PluginCatalog, PluginEntry, PluginTier, Run, Standing};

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
fn catalog_holds_151_unique_slugs_in_the_agreed_categories_and_tiers() {
    // (category, "slug:tier ...") as the catalog was specified, but for four that are a vendor's SDK and were
    // listed as if the operating system had them: revenuecat, adapty, qonversion and onesignal are tier C.
    let expected = [
        ("payments", "revenuecat:C stripe:C storekit2:B play-billing:B adapty:C superwall:C qonversion:C paypal-braintree:C adyen:C square-inapp:C razorpay:C paymongo:A xendit:A lemon-squeezy:A plaid:C paystack:A"),
        ("auth", "apple-auth:B google-auth:B passkeys:B clerk:A auth0:B firebase-auth:C supabase-auth:A cognito:A oidc-appauth:B stytch:A facebook-login:C oauth-social:B twilio-verify:A kyc-persona:C"),
        ("backend", "supabase:A firestore:C firebase-rtdb:C appwrite:A pocketbase:A convex:A powersync:C electricsql:A sqlite-local:B sqlcipher:C aws-amplify:C graphql-client:A socketio:A pusher-ably:A"),
        ("messaging", "apns:B fcm:C onesignal:C expo-push:A braze:C customerio:A clevertap:C knock-novu:A local-notifications:B live-activities:B"),
        ("analytics", "sentry:A crashlytics:C bugsnag:C datadog-rum:C newrelic-mobile:C posthog:A mixpanel:A amplitude:A segment:A rudderstack:A firebase-analytics:C statsig:A launchdarkly:A growthbook:A remote-config:A opentelemetry:A"),
        ("maps", "apple-mapkit:B google-maps:C mapbox:C maplibre:C geolocation:B geofencing:B places-autocomplete:A radar:C hypertrack:C turn-by-turn:C what3words:A compass-motion:B"),
        ("media", "camera:B qr-scanner:B photo-picker:B image-editor:B video-player:B mux-video:A cloudflare-stream:A audio-io:B background-audio:B lottie:C rive:C pdf-kit:B doc-scanner:B screen-capture:B ar-view:B cloudinary:A tus-upload:A ffmpeg-lite:C"),
        ("ai", "llama-cpp:C apple-fm:B coreml:B litert:C onnx-runtime:C mediapipe:C vision-ocr:B mlkit-ocr:C speech-to-text:B text-to-speech:B whisper-cpp:C face-liveness:B device-translate:B sqlite-vec:C"),
        ("rtc", "livekit:C daily-webrtc:C agora:C twilio-rtc:C stream-chat:A sendbird:A callkit:B pushkit-voip:B"),
        ("growth", "universal-links:B branch:C appsflyer:C adjust:C singular:C rating-prompt:B app-update:B share-sheet:B"),
        ("hardware", "biometrics:B secure-storage:B ble:B nfc:B healthkit:B health-connect:C contacts:B calendar:B file-picker:B haptics:B network-info:B device-power:B background-tasks:B home-widgets:B"),
        ("compliance", "admob:C applovin-max:C unity-levelplay:C app-tracking:B gdpr-consent:C device-attestation:B"),
        ("ui", "material-expressive:C"),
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
    assert_eq!(catalog().entries().len(), 151);
    assert_eq!(actual.len(), 151);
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
            // Names of the typed client's own, and of its arguments and fields.
            if let OperationKind::Typed(signature) = &op.kind {
                assert!(!["declare", "scripted", "support", "native"].contains(&op.name.as_str()), "{slug}: {}", op.name);
                for fields in [&signature.args, &signature.returns] {
                    let mut names = BTreeSet::new();
                    for field in fields {
                        let good = snake(&field.name) && !RESERVED.contains(&field.name.as_str()) && names.insert(&field.name);
                        assert!(good, "{slug}: {} has `{}`", op.name, field.name);
                    }
                }
            }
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
            "camera", "qr-scanner", "doc-scanner", "ar-view", "face-liveness",
            "mlkit-ocr", "mediapipe", "kyc-persona", "livekit", "daily-webrtc", "agora",
            "twilio-rtc",
        ]),
        (MIC, &[
            "camera", "audio-io", "speech-to-text", "whisper-cpp", "screen-capture", "callkit",
            "livekit", "daily-webrtc", "agora", "twilio-rtc",
        ]),
        ("NSSpeechRecognitionUsageDescription", &["speech-to-text"]),
        ("NSFaceIDUsageDescription", &["biometrics"]),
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

    // They read files, and events. Text for a question that nothing asks would tell the user and App Review otherwise.
    for (slug, key) in [("vision-ocr", CAMERA), ("image-editor", "NSPhotoLibraryAddUsageDescription"), ("calendar", "NSRemindersUsageDescription")] {
        assert!(entry(slug).ios_plist_keys.iter().all(|p| p.key != key), "{slug} has no call that needs {key}");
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
        ("universal-links", "com.apple.developer.associated-domains"),
    ];
    for (slug, key) in entitlements {
        assert!(
            entry(slug).ios_entitlements.iter().any(|e| e.key == *key),
            "{slug} must declare {key}"
        );
    }
}

/// Each of these was wrong once, in a way that a user, a store or Apple would have found first.
#[test]
fn corrected_entries_stay_corrected() {
    let operations = |slug: &str| -> Vec<&str> { entry(slug).operations.iter().map(|op| op.name.as_str()).collect() };
    // StoreKit brings a transaction back until it is finished. Play refunds one that is not acknowledged,
    // and sells a consumable once until it is consumed.
    for name in ["finish_transaction", "unfinished_transactions"] {
        assert!(operations("storekit2").contains(&name), "{name}");
    }
    assert!(operations("play-billing").contains(&"consume_purchase"));
    // No deadline ends a purchase that waits for a parent.
    let purchase = entry("storekit2").operations.iter().find(|op| op.name == "purchase").unwrap();
    assert!(matches!(&purchase.kind, OperationKind::Typed(signature) if signature.deadline_ms.is_none()));

    assert!(!entry("lemon-squeezy").platforms.ios, "guideline 3.1.1");
    for e in catalog().entries() {
        for plist in &e.ios_plist_keys {
            assert!(!plist.value.to_string().contains("com.example"), "{}: a placeholder ships in {}", e.slug, plist.key);
        }
        let attests = e.ios_entitlements.iter().any(|plist| plist.key.contains("appattest-environment"));
        assert!(!attests, "{}: a development build would write into production metrics", e.slug);
    }
}

#[test]
fn search_filters_and_ranks() {
    let catalog = catalog();
    assert_eq!(catalog.search("").len(), 151);
    assert_eq!(catalog.search("   ").len(), 151);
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
    assert_eq!(total, 151);
    let counts = [PluginTier::TierA, PluginTier::TierB, PluginTier::TierC]
        .map(|tier| catalog.by_tier(tier).len());
    assert_eq!(counts, [39, 55, 57]);
    assert!(catalog.get("paymongo").is_some());
    assert!(catalog.get("PayMongo").is_none());
}

/// Every entry says how far it is from a plugin that works, and the catalogue as a whole says it too. A
/// number that changes here is a decision: say in the catalogue what changed, and why.
#[test]
fn every_entry_has_a_standing() {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    let mut defects: BTreeMap<&str, usize> = BTreeMap::new();
    for e in catalog().entries() {
        *counts.entry(e.standing().key()).or_default() += 1;
        for defect in e.defects() {
            *defects.entry(defect.key()).or_default() += 1;
        }
    }
    let expected = [("delegated", 14), ("missing", 78), ("partial", 51), ("ran", 6), ("ran-ios", 2)];
    assert_eq!(counts, BTreeMap::from(expected));
    assert_eq!(counts.values().sum::<usize>(), 151);
    assert_eq!(defects, BTreeMap::new(), "the 24 entries that were wrong are corrected");

    // What the framework has is named, and is there.
    let sdk = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../scion-platform/src/sdk");
    let mut delegated = BTreeSet::new();
    for e in catalog().entries() {
        if let Standing::Delegated { to } = e.standing() {
            let module = to.strip_prefix("sdk::").unwrap_or_else(|| panic!("{}: {to}", e.slug));
            assert!(sdk.join(format!("{module}.rs")).is_file(), "{}: there is no {to}", e.slug);
            assert!(!e.standing().can_be_added(), "{}", e.slug);
            delegated.insert(e.slug.as_str());
        }
    }
    let expected = "apns audio-io background-tasks biometrics camera file-picker geolocation haptics local-notifications photo-picker \
                    qr-scanner share-sheet sqlite-local video-player";
    assert_eq!(delegated.into_iter().collect::<Vec<_>>().join(" "), expected);
    // Widgets and Live Activities were, for want of an extension to draw them.
    assert!(catalog().entries().iter().all(|e| !matches!(e.standing(), Standing::Unsupported { .. })));

    // The standing is read from the entry where it can be, so it cannot be forgotten.
    let source = include_str!("../catalog.toml");
    let planted = source
        .replace("ios_entitlements = [\"aps-environment=development\"]", "ios_entitlements = [\"aps-environment=production\"]")
        .replace("env_secrets = [\"ONESIGNAL_APP_ID\"]", "env_secrets = [\"ONESIGNAL_APP_ID\", \"FIREBASE_API_KEY\"]")
        .replace("android_min_sdk = \"26\"", "defects = [\"min-sdk\"]")
        .replace("slug = \"home-widgets\"\n", "slug = \"home-widgets\"\nunsupported = \"nothing draws it\"\n");
    let planted = PluginCatalog::parse(&planted).unwrap();
    let planted = |slug: &str| planted.get(slug).unwrap();
    let standing = planted("home-widgets").standing();
    assert!(matches!(standing, Standing::Unsupported { .. }) && !standing.can_be_added());
    assert_eq!(planted("onesignal").defects(), [Defect::PushEnvironment, Defect::FirebaseKey]);
    assert_eq!(planted("health-connect").standing(), Standing::Defective(vec![Defect::MinSdk]));
    // A defect does not hide that the framework has it, and the other way round.
    assert!(matches!(planted("apns").standing(), Standing::Delegated { .. }));
    assert_eq!(planted("apns").defects(), [Defect::PushEnvironment]);
    // Both hosts bring its native half, and nobody has run it against a phone's keychain from here.
    assert_eq!(entry("secure-storage").standing(), Standing::Partial);
    assert_eq!(entry("health-connect").android_min_sdk, Some(26));
    // It has a half on both phones, one of them has run, and on no phone. A shorter word would cover all three.
    let contacts = entry("contacts").standing();
    assert!(matches!(&contacts, Standing::Ran { not_on: Some(Phone::Android), .. }), "{contacts:?}");
    assert_eq!(
        contacts.text(),
        "ran: the iOS half on the iOS Simulator and on no phone (docs/evidence/framework-10/native-adapters.md); on Android not every call of it has run"
    );
    let power = entry("device-power").standing();
    assert!(matches!(&power, Standing::Ran { not_on: None, .. }), "{power:?}");
    assert_eq!(power.text().matches(" and on no phone").count(), 2, "{}", power.text());
    assert!(contacts.can_be_added());
    let ran: Vec<&str> = catalog().entries().iter().filter(|e| e.standing().key() == "ran").map(|e| e.slug.as_str()).collect();
    assert_eq!(ran, ["apple-mapkit", "image-editor", "pdf-kit", "vision-ocr", "calendar", "device-power"]);
    // The evidence that is named is there.
    for e in catalog().entries() {
        for Run { evidence, .. } in &e.caveats.ran_on {
            assert!(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(evidence).is_file(), "{}: there is no {evidence}", e.slug);
        }
    }
    assert!(entry("paymongo").standing().can_be_added() && entry("mapbox").standing().can_be_added());
}

/// The four that are a vendor's SDK name the vendor's library where its coordinates were looked up, and say
/// so where they were not.
#[test]
fn a_vendor_sdk_is_not_listed_as_the_operating_system() {
    assert_eq!(entry("revenuecat").android_maven_deps, ["com.revenuecat.purchases:purchases:11.12.0"]);
    assert_eq!(entry("onesignal").android_maven_deps, ["com.onesignal:OneSignal:5.11.2"]);
    for slug in ["adapty", "qonversion"] {
        let libraries = &entry(slug).android_maven_deps;
        assert!(libraries.len() == 1 && libraries[0].starts_with(&format!("io.{slug}")), "{slug}: Play Billing is not the vendor's library: {libraries:?}");
    }
    for slug in ["revenuecat", "adapty", "qonversion", "onesignal"] {
        assert_eq!(entry(slug).tier, PluginTier::TierC, "{slug}");
    }
}

/// A line that the rest of the entry contradicts is refused when the catalogue is read.
#[test]
fn a_caveat_the_entry_contradicts_is_refused() {
    let source = include_str!("../catalog.toml");
    let refused = |from: &str, to: &str| {
        assert!(source.contains(from), "{from}");
        PluginCatalog::parse(&source.replacen(from, to, 1)).map(|_| ()).map_err(|e| e.to_string())
    };
    // From the start of a line: the head of the file shows the same lines in a comment.
    for (from, to, why) in [
        ("\nandroid_min_sdk = \"26\"", "\ndefects = [\"firebase-key\"]", "read from the entry itself"),
        ("\nandroid_min_sdk = \"26\"", "\ndefects = [\"slow\"]", "unknown defect"),
        ("\nandroid_min_sdk = \"26\"", "\ndefects = [\"min-sdk\", \"min-sdk\"]", "listed twice"),
        ("\nandroid_min_sdk = \"26\"", "\nandroid_min_sdk = \"eight\"", "no number of an Android API"),
        ("\ndelegated_to = \"sdk::camera\"", "\ndelegated_to = \"\"", "must be a string that says something"),
        ("\ndelegated_to = \"sdk::camera\"", "\ndelegated_to = \"sdk::camera\"\nunsupported = \"x\"", "not both"),
    ] {
        let error = refused(from, to).unwrap_err();
        assert!(error.contains(why), "{to}: {error}");
    }
    // What ran on one phone is never written as if it had run on both, and a simulator is no phone.
    let line = "\nran_on = [\"android ";
    let entry = source.find("slug = \"device-power\"").unwrap();
    let at = entry + source[entry..].find(line).unwrap() + 1;
    let end = at + source[at..].find('\n').unwrap();
    let with = |text: &str| PluginCatalog::parse(&format!("{}{text}{}", &source[..at], &source[end..])).map_err(|e| e.to_string());
    for (text, why) in [
        ("verified = \"docs/x.md\"", "phone by phone"),
        ("ran_on = [\"docs/x.md\"]", "is not \"ios\" or \"android\", where it ran"),
        ("ran_on = [\"android docs/x.md\"]", "where it ran"),
        ("ran_on = [\"android emulator\"]", "where the evidence is"),
        ("ran_on = [\"android simulator a.md\"]", "where it ran"),
        ("ran_on = [\"ios emulator a.md\"]", "where it ran"),
        ("ran_on = [\"ios mac+mac a.md\"]", "where it ran"),
        ("ran_on = [\"android phone a.md\", \"android emulator b.md\"]", "listed twice"),
        ("ran_on = []", "an array that says something"),
    ] {
        let error = with(text).unwrap_err();
        assert!(error.contains(why), "{text}: {error}");
    }
    let standing = |text: &str| with(text).unwrap().get("device-power").unwrap().standing();
    assert_eq!(standing("ran_on = [\"android phone a.md\", \"ios simulator+phone b.md\"]"), Standing::Verified { evidence: "a.md, b.md".into() });
    let run = |phone, place, evidence: &str| Run { phone, places: vec![place], evidence: evidence.into() };
    let half = [run(Phone::Android, Place::Phone, "a.md"), run(Phone::Ios, Place::Simulator, "b.md")];
    assert_eq!(standing("ran_on = [\"android phone a.md\", \"ios simulator b.md\"]"), Standing::Ran { runs: half.to_vec(), not_on: None });
    assert_eq!(standing("ran_on = [\"android phone a.md\"]").key(), "ran-android");
    for (from, to, why) in [
        ("slug = \"paymongo\"\n", "slug = \"paymongo\"\nran_on = [\"android phone a.md\"]\n", "no native half"),
        ("slug = \"play-billing\"\n", "slug = \"play-billing\"\nran_on = [\"ios phone a.md\"]\n", "which the entry is not for"),
    ] {
        let error = refused(from, to).unwrap_err();
        assert!(error.contains(why), "{to}: {error}");
    }
    // An entry that names its library has its coordinates.
    let error = refused("slug = \"adapty\"\n", "slug = \"adapty\"\ndefects = [\"coordinates\"]\n").unwrap_err();
    assert!(error.contains("'coordinates' is listed and the entry names a library"), "{error}");
}

/// Four of them were called missing, "nobody has written the native half", two lines above the note that they are written.
#[test]
fn what_comes_with_scion_is_not_missing() {
    let plugins = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins");
    let mut written = 0;
    for dir in std::fs::read_dir(plugins).unwrap().flatten().map(|entry| entry.path()).filter(|dir| dir.join("native").is_dir()) {
        let slug = dir.file_name().unwrap().to_string_lossy().into_owned();
        let entry = catalog().get(&slug).unwrap_or_else(|| panic!("{slug} is not in the catalogue"));
        assert_ne!(entry.standing(), Standing::Missing, "{slug} is written, in {}", dir.display());
        written += 1;
    }
    assert!(written >= 4, "only {written} were looked at");
}

/// The README may not say more of the catalogue than the catalogue says of itself.
#[test]
fn the_readme_gives_the_standing_of_the_catalogue_as_it_is() {
    let readme = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../README.md")).unwrap();
    let line = readme.lines().find(|line| line.starts_with("**Where the catalogue stands.**")).expect("the README says where it stands");
    let count = |key: &str| catalog().entries().iter().filter(|e| e.standing().key() == key).count();
    for (key, words) in [
        ("verified", "are verified, which takes a phone or the real service"),
        ("ran", "ran for every phone they are for"),
        ("ran-android", "ran for Android only"),
        ("ran-ios", "ran for iOS only"),
        ("partial", "are partial"),
        ("missing", "are missing"),
        ("defective", "are defective"),
        ("delegated", "are delegated"),
        ("unsupported", "are unsupported"),
    ] {
        // A sentence about none that ran on one phone alone would only puzzle.
        if key.starts_with("ran-") && count(key) == 0 {
            continue;
        }
        let said = format!(" {} {words}", count(key));
        assert!(line.contains(&said) || line.contains(&format!("entries,{said}")), "the README does not say `{}`: {line}", said.trim());
        // It names those that ran. A name can stay where it was while the number is corrected.
        if key.starts_with("ran") {
            let named = line.split_once(&said).and_then(|(_, rest)| rest.split_once('.')).map(|(list, _)| list).unwrap_or_default();
            let named: BTreeSet<&str> = named.split('`').skip(1).step_by(2).collect();
            let are: BTreeSet<&str> = catalog().entries().iter().filter(|e| e.standing().key() == key).map(|e| e.slug.as_str()).collect();
            assert_eq!(named, are, "the names that the README has for `{key}`");
        }
    }
    assert!(line.contains("Of the 151 entries") && line.contains("until an adapter is written its plugin is *blocked*"), "{line}");
}
