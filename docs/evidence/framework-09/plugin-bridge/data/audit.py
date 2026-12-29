#!/usr/bin/env python3
"""Prints the table of ../catalog-audit.md and its counts.

    python3 audit.py <path to catalog.toml>

What can be read from the catalog is read from it. The rest is judgement and stands below, by slug."""
import collections
import sys
import tomllib

# iOS: O = Objective-C or C API; A = Swift only; X = also an app extension. From native-libraries/apple.md, and
# for the ones marked "general" in the audit's limits from general knowledge.
IOS = {
    "O": "apple-auth google-auth passkeys auth0 oidc-appauth oauth-social apns local-notifications apple-mapkit "
         "geolocation geofencing compass-motion camera qr-scanner photo-picker image-editor video-player audio-io "
         "background-audio pdf-kit doc-scanner screen-capture coreml vision-ocr speech-to-text text-to-speech "
         "face-liveness callkit pushkit-voip universal-links rating-prompt app-update share-sheet biometrics ble nfc "
         "healthkit contacts calendar file-picker haptics network-info device-power background-tasks app-tracking "
         "device-attestation",
    "A": "storekit2 apple-fm device-translate ar-view",
    "A+X": "live-activities home-widgets",
    "C": "llama-cpp whisper-cpp sqlite-vec",
    "vendor": "revenuecat adapty qonversion onesignal",
    "none": "sqlite-local secure-storage",
}
IOS = {slug: shape for shape, slugs in IOS.items() for slug in slugs.split()}

# The framework has it: which module.
DELEGATED = {
    "apns": "sdk::push", "local-notifications": "sdk::push", "geolocation": "sdk::location", "camera": "sdk::camera",
    "qr-scanner": "sdk::camera", "photo-picker": "sdk::photos", "audio-io": "sdk::audio", "share-sheet": "sdk::share",
    "video-player": "sdk::video", "biometrics": "sdk::biometrics", "file-picker": "sdk::document_picker",
    "haptics": "sdk::haptics", "sqlite-local": "sdk::sqlite", "universal-links": "the router",
}
# Vendor SDKs that the entry calls operating-system frameworks (A10, A14).
WRONG_TIER = "revenuecat adapty qonversion onesignal".split()
# Something to look at, and the contract has no view for it.
NO_VIEW = ("apple-mapkit google-maps mapbox maplibre turn-by-turn lottie rive ar-view pdf-kit "
           "livekit daily-webrtc agora twilio-rtc").split()
# Android has its own API and the library is not needed on every version (native-libraries/android.md).
PLATFORM_DOES = "passkeys biometrics photo-picker camera background-tasks health-connect local-notifications".split()
C_LIBRARY = "llama-cpp whisper-cpp sqlite-vec".split()
NOTES = {
    "storekit2": "Typed; finish and unfinished added",
    "play-billing": "consume added. Needs types and A13's contract",
    "device-power": "Typed; the end-to-end proof",
    "secure-storage": "Method names were wrong; now the built-in client",
    "lemon-squeezy": "iOS removed: guideline 3.1.1",
    "device-attestation": "The production value is removed",
    "background-tasks": "The placeholder identifier is removed. iOS has scion_core::background",
    "sentry": "Handled errors only: a dead process sends nothing (A14)",
    "health-connect": "An alpha, and its library needs minSdk 26; Scion has 24",
    "fcm": "Needs a newer DataStore for 16 KB pages, and a service class (A13)",
    "home-widgets": "Android needs no second target, only a receiver",
    "app-update": "iOS has no such API",
    "stripe": "Hosted checkout needs no plugin (A10)",
    "ffmpeg-lite": "Upstream is retired",
    "network-info": "sdk::network has the status, not the Wi-Fi name",
    "speech-to-text": "The `voice` feature links Speech and refuses to start",
}


def android(plugin):
    if "android" not in plugin["platforms"]:
        return "-"
    if plugin["slug"] in C_LIBRARY:
        return "C"
    deps = plugin["android_maven_deps"]
    if not deps:
        return "vendor" if plugin["tier"] == "C" or plugin["slug"] in WRONG_TIER else "platform"
    kinds = set()
    for dep in deps:
        group = dep.split(":")[0]
        google = ("com.google.android", "com.google.firebase", "com.google.mlkit", "com.android.billingclient",
                  "com.google.ar", "com.google.ai", "com.google.mediapipe")
        kinds.add("androidx" if group.startswith("androidx") else "google" if group.startswith(google) else "vendor")
    kind = "+".join(sorted(kinds))
    return kind + "*" if plugin["slug"] in PLATFORM_DOES else kind


def ios(plugin):
    if "ios" not in plugin["platforms"]:
        return "-"
    return IOS.get(plugin["slug"], "vendor")


def findings(plugin):
    slug, found = plugin["slug"], []
    entitlements, plist = plugin["ios_entitlements"], plugin["ios_plist_keys"]
    if slug in WRONG_TIER:
        found.append("T")
    if plugin["tier"] != "A" and "FIREBASE_API_KEY" in plugin["env_secrets"]:
        found.append("K")
    if any(e.startswith("aps-environment=") for e in entitlements):
        found.append("E")
    if any("example" in e for e in entitlements) or any("REPLACE_WITH" in e for e in plist + plugin.get("android_components", [])):
        found.append("P")
    if slug in NO_VIEW and not any(op.split()[1] == "view" for op in plugin["operations"]):
        found.append("V")
    if slug == "health-connect":
        found.append("S")
    return found


def state(plugin):
    slug, found = plugin["slug"], findings(plugin)
    if slug in ("live-activities", "home-widgets"):
        return "unsupported"
    if slug in DELEGATED:
        return "delegated"
    if set(found) & set("TKEVS"):
        return "defective"
    if plugin["tier"] == "A" or slug == "secure-storage":
        return "partial"
    return "missing"


def main():
    plugins = tomllib.load(open(sys.argv[1], "rb"))["plugin"]
    states, by_tier, needs, codes = (collections.Counter() for _ in range(4))
    print("| Entry | Tier | State | iOS | Android | Found | Note |\n|---|---|---|---|---|---|---|")
    for plugin in plugins:
        slug, tier, native = plugin["slug"], plugin["tier"], plugin["tier"] != "A"
        has, found = state(plugin), findings(plugin)
        states[has] += 1
        by_tier[tier, has] += 1
        codes.update(found)
        apple, google = (ios(plugin), android(plugin)) if native else ("http", "http")
        if native:
            needs["ios " + apple] += 1
            needs["android " + google] += 1
        note = "; ".join(filter(None, [NOTES.get(slug, ""), f"`{DELEGATED[slug]}`" if slug in DELEGATED else ""]))
        print(f"| `{slug}` | {tier} | {has} | {apple} | {google} | {' '.join(found)} | {note} |")
    typed = sum(any("->" in op for op in p["operations"]) for p in plugins)
    print(f"\n{len(plugins)} entries, {typed} typed")
    for counter in (states, by_tier, needs, codes):
        print(dict(sorted(counter.items(), key=str)))


main()
