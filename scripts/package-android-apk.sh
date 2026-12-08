#!/usr/bin/env bash
set -euo pipefail

# Zero-Gradle direct Android APK packager for Project Scion.
# Cross-compiles a Rust app crate (`aarch64-linux-android` cdylib) and assembles,
# aligns, and signs an installable APK using ONLY `aapt2` + `zipalign` + `apksigner`
# around the precompiled `templates/android-runner/classes.dex`.

APP_CRATE="${1:-hello-lippie}"
LIB_NAME="${2:-hello_lippie}"
OUT_APK="${3:-target/android/${APP_CRATE}.apk}"

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
RUNNER_DIR="$ROOT_DIR/templates/android-runner"
ANDROID_SDK="${ANDROID_HOME:-$HOME/Library/Android/sdk}"

if ! command -v java >/dev/null 2>&1 && [ -x "/Volumes/WD-SSD/Android/jdk17/bin/java" ]; then
    export JAVA_HOME="/Volumes/WD-SSD/Android/jdk17"
    export PATH="$JAVA_HOME/bin:$PATH"
fi

PLATFORM_JAR="$(ls -1 "$ANDROID_SDK"/platforms/android-*/android.jar | sort -V | tail -n 1)"
BUILD_TOOLS="$(ls -1d "$ANDROID_SDK"/build-tools/* | sort -V | tail -n 1)"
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

# 1. Cross-compile Rust app cdylib for aarch64-linux-android
echo "Building lib${LIB_NAME}.so for aarch64-linux-android..."
CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$LINKER" \
    cargo build --manifest-path "$ROOT_DIR/Cargo.toml" \
    --target aarch64-linux-android \
    -p "$APP_CRATE" --lib

SO_PATH="$ROOT_DIR/target/aarch64-linux-android/debug/lib${LIB_NAME}.so"
if [ ! -f "$SO_PATH" ]; then
    echo "error: expected cdylib at $SO_PATH" >&2
    exit 1
fi

# 2. Assemble APK directly with aapt2 + zip + zipalign + apksigner (zero Gradle!)
TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

"$AAPT2" link \
    -I "$PLATFORM_JAR" \
    --manifest "$RUNNER_DIR/AndroidManifest.xml" \
    -o "$TMP_DIR/base.apk"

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
