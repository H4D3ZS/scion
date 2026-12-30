#!/usr/bin/env bash
set -euo pipefail

# Zero-Gradle direct Android APK packager for Project Scion.
# Cross-compiles a Rust app crate (`aarch64-linux-android` cdylib) and assembles,
# aligns, and signs an installable APK using ONLY `aapt2` + `zipalign` + `apksigner`
# around the precompiled `templates/android-runner/classes.dex`.
#
# SCION_APK_RELEASE=1 builds the optimized `release` profile, SCION_APK_FEATURES=<csv> turns on
# features of the app crate. The APK is debug-signed either way: it is for testing, not for a store.

APP_CRATE="${1:-hello-lippie}"
LIB_NAME="${2:-hello_lippie}"
OUT_APK="${3:-target/android/${APP_CRATE}.apk}"

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
RUNNER_DIR="$ROOT_DIR/templates/android-runner"
# The JDK, the SDK and the NDK of this machine, wherever they are. What is set already stays.
set +eu; . "$ROOT_DIR/scripts/gate/env.sh"; set -eu
ANDROID_SDK="${ANDROID_HOME:-$HOME/Library/Android/sdk}"

# shellcheck source=scripts/android-sdk-held.sh
source "$ROOT_DIR/scripts/android-sdk-held.sh"
PLATFORM_JAR="$(android_sdk_held "$ANDROID_SDK" "platforms;android-36")/android.jar"
BUILD_TOOLS="$(android_sdk_held "$ANDROID_SDK" "build-tools;37.0.0")"
NDK_DIR="$(ls -1d "$ANDROID_SDK"/ndk/* | sort -V | tail -n 1)"
HOST_TAG="$(uname -s | tr '[:upper:]' '[:lower:]')"
LLVM_BIN="$NDK_DIR/toolchains/llvm/prebuilt/${HOST_TAG}-x86_64/bin"
if [ ! -d "$LLVM_BIN" ]; then
    LLVM_BIN="$NDK_DIR/toolchains/llvm/prebuilt/${HOST_TAG}-arm64/bin"
fi

LINKER="$LLVM_BIN/aarch64-linux-android24-clang"
AAPT2="$BUILD_TOOLS/aapt2"
ZIPALIGN="$BUILD_TOOLS/zipalign"
APKSIGNER="$BUILD_TOOLS/apksigner"

# Ensure precompiled runner classes.dex exists
if [ ! -f "$RUNNER_DIR/classes.dex" ]; then
    bash "$ROOT_DIR/scripts/build-android-runner.sh"
fi
# shellcheck source=scripts/android-runner-digest.sh
source "$ROOT_DIR/scripts/android-runner-digest.sh"
require_current_runner

# 1. Cross-compile Rust app cdylib for aarch64-linux-android
echo "Building lib${LIB_NAME}.so for aarch64-linux-android..."
TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT
CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$LINKER" \
    cargo build --manifest-path "$ROOT_DIR/Cargo.toml" \
    --target aarch64-linux-android \
    --message-format=json-render-diagnostics \
    -p "$APP_CRATE" --lib ${SCION_APK_RELEASE:+--release} ${SCION_APK_FEATURES:+--features "$SCION_APK_FEATURES"} \
    > "$TMP_DIR/cargo.json"

# The library Cargo reports, not one an earlier build left at the usual path.
SO_PATH="$({ grep -o "\"[^\"]*/lib${LIB_NAME}\.so\"" "$TMP_DIR/cargo.json" || true; } | tail -n 1 | tr -d '"')"
if [ ! -f "$SO_PATH" ]; then
    echo "error: cargo built no lib${LIB_NAME}.so for $APP_CRATE" >&2
    exit 1
fi

# `scion dev` and `scion ship` compile the Java adapters of an app's plugins into the APK (android_adapters.rs).
# This script does not, and an adapter that is missing only shows on the device: so it names each one that is
# in a crate Cargo linked into the library.
{ grep -o '"manifest_path":"[^"]*/Cargo\.toml"' "$TMP_DIR/cargo.json" || true; } | cut -d '"' -f 4 | sort -u \
    | while IFS= read -r manifest; do
        crate="$(dirname "$manifest")"
        if [ -d "$crate/native/android" ]; then
            echo "warning: this script compiles no plugin adapter: every method of $(basename "$crate") is blocked in" \
                "this APK. \`scion ship --platform android --package $APP_CRATE\` compiles it" >&2
        fi
    done

# The runner calls these at launch; a library without them dies with `UnsatisfiedLinkError`.
for native in nativeInit nativeOnLifecycle nativeOnViewportChanged nativeOnVsync; do
    if ! "$LLVM_BIN/llvm-nm" -D --defined-only "$SO_PATH" | grep -q " Java_dev_scion_runner_ScionHost_${native}$"; then
        echo "error: lib${LIB_NAME}.so does not export Java_dev_scion_runner_ScionHost_${native}" >&2
        exit 1
    fi
done

# 2. Assemble APK directly with aapt2 + zip + zipalign + apksigner (zero Gradle!)

# The runner's manifest names the reference app: point it at this one.
sed -e "s/hello_lippie/$LIB_NAME/g" -e "s/Hello Lippie/$APP_CRATE/" \
    "$RUNNER_DIR/AndroidManifest.xml" > "$TMP_DIR/AndroidManifest.xml"

# The template declares only what the reference app needs, and this script adds nothing to it, so
# an `sdk::haptics` or `sdk::push` call packaged here hits an undeclared permission and fails
# silently. `scion ship` does declare them, but from `scion.toml`'s `[sdk] enabled` list
# (sdk_modules.rs:459,480 -> plugin.rs:643 -> merge_android_manifest), not from the Cargo features
# this script passes in SCION_APK_FEATURES.
# SCION_APK_PERMISSIONS=<csv of bare names> adds them, so the granted and undeclared paths can
# both be packaged and told apart.
if [ -n "${SCION_APK_PERMISSIONS:-}" ]; then
    : > "$TMP_DIR/permissions.xml"
    for perm in ${SCION_APK_PERMISSIONS//,/ }; do
        echo "    <uses-permission android:name=\"$perm\" />" >> "$TMP_DIR/permissions.xml"
        echo "manifest: declaring $perm"
    done
    awk -v perms="$TMP_DIR/permissions.xml" '
        /<application/ && !inserted {
            while ((getline line < perms) > 0) print line
            inserted = 1
        }
        { print }
    ' "$TMP_DIR/AndroidManifest.xml" > "$TMP_DIR/AndroidManifest.perm.xml"
    mv "$TMP_DIR/AndroidManifest.perm.xml" "$TMP_DIR/AndroidManifest.xml"
fi

"$AAPT2" compile --dir "$RUNNER_DIR/res" -o "$TMP_DIR/res.zip"
"$AAPT2" link \
    -I "$PLATFORM_JAR" \
    --manifest "$TMP_DIR/AndroidManifest.xml" \
    -o "$TMP_DIR/base.apk" \
    "$TMP_DIR/res.zip"

mkdir -p "$TMP_DIR/staging/lib/arm64-v8a"
cp "$RUNNER_DIR/classes.dex" "$TMP_DIR/staging/classes.dex"
cp "$SO_PATH" "$TMP_DIR/staging/lib/arm64-v8a/lib${LIB_NAME}.so"

cp "$TMP_DIR/base.apk" "$TMP_DIR/unaligned.apk"
(cd "$TMP_DIR/staging" && zip -q -r "$TMP_DIR/unaligned.apk" classes.dex "lib/arm64-v8a/lib${LIB_NAME}.so")

mkdir -p "$(dirname "$ROOT_DIR/$OUT_APK")"
"$ZIPALIGN" -f -p 4 "$TMP_DIR/unaligned.apk" "$TMP_DIR/aligned.apk"

# Generate ephemeral debug keystore in ~/.scion/cache if absent
KEYSTORE="$HOME/.scion/cache/debug.keystore"
if [ ! -f "$KEYSTORE" ]; then
    mkdir -p "$(dirname "$KEYSTORE")"
    keytool -genkeypair -v \
        -keystore "$KEYSTORE" \
        -storepass android -keypass android \
        -alias sciondebug -keyalg RSA -keysize 2048 -validity 10000 \
        -dname "CN=Scion Debug,O=Project Scion,C=US" >/dev/null 2>&1
fi

"$APKSIGNER" sign \
    --ks "$KEYSTORE" \
    --ks-key-alias sciondebug \
    --ks-pass pass:android \
    --key-pass pass:android \
    --out "$ROOT_DIR/$OUT_APK" \
    "$TMP_DIR/aligned.apk"

"$APKSIGNER" verify "$ROOT_DIR/$OUT_APK"
echo "Signed APK ready: $ROOT_DIR/$OUT_APK"
ls -lh "$ROOT_DIR/$OUT_APK"
