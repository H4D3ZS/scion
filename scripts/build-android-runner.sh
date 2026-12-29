#!/usr/bin/env bash
set -euo pipefail

# Precompiles `templates/android-runner` (ScionActivity, ScionHost, ScionFragment + ScionViewMounter) into
# `classes.dex` and `ScionActivity.aar` using only `javac` + `d8` + `jar` (ZERO Gradle!).

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
RUNNER_DIR="$ROOT_DIR/templates/android-runner"
ANDROID_SDK="${ANDROID_HOME:-$HOME/Library/Android/sdk}"

# Locate JDK 17+ (`javac` & `jar`)
if command -v javac >/dev/null 2>&1; then
    JAVAC="$(command -v javac)"
    JAR="$(command -v jar)"
elif [ -x "/Volumes/WD-SSD/Android/jdk17/bin/javac" ]; then
    export JAVA_HOME="/Volumes/WD-SSD/Android/jdk17"
    export PATH="$JAVA_HOME/bin:$PATH"
    JAVAC="$JAVA_HOME/bin/javac"
    JAR="$JAVA_HOME/bin/jar"
else
    echo "error: javac not found (install JDK 17+ or set JAVA_HOME)" >&2
    exit 1
fi

PLATFORM_JAR="$(ls -1 "$ANDROID_SDK"/platforms/android-*/android.jar | sort -V | tail -n 1)"
BUILD_TOOLS="$(ls -1d "$ANDROID_SDK"/build-tools/* | sort -V | tail -n 1)"
D8="$BUILD_TOOLS/d8"

TMP_OUT="$(mktemp -d)"
trap 'rm -rf "$TMP_OUT"' EXIT

mkdir -p "$TMP_OUT/classes" "$TMP_OUT/aar"

# shellcheck source=scripts/android-runner-digest.sh
source "$ROOT_DIR/scripts/android-runner-digest.sh"

# Read before compiling, so that an edit made meanwhile shows as unbuilt.
SOURCES_SHA256="$(runner_sources_sha256)"

"$JAVAC" --release 11 \
    -classpath "$PLATFORM_JAR" \
    -d "$TMP_OUT/classes" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionActivity.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionHost.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionCamera.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionFragment.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionInsets.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionJobService.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionLaunch.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionSecureStorage.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionWireDecoder.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionViewMounter.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionDevtools.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionFrameProbe.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionVelocity.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionText.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionTouchRoom.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionSurface.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionSymbol.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionControls.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionChrome.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionDates.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionNative.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionNet.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionPicks.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionPlugin.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionPlugins.java"

# Package classes.jar + ScionActivity.aar
"$JAR" cf "$TMP_OUT/aar/classes.jar" -C "$TMP_OUT/classes" .
# Not the AndroidManifest.xml beside it, which is an app's: a host would get its launcher icon and permissions.
cp "$RUNNER_DIR/library-manifest.xml" "$TMP_OUT/aar/AndroidManifest.xml"
rm -f "$RUNNER_DIR/ScionActivity.aar" # zip would keep entries that are no longer built.
(cd "$TMP_OUT/aar" && zip -q -r "$RUNNER_DIR/ScionActivity.aar" AndroidManifest.xml classes.jar)

# Precompile classes.dex directly via d8 (min API 24)
"$D8" --min-api 24 --lib "$PLATFORM_JAR" --output "$RUNNER_DIR" "$TMP_OUT/aar/classes.jar"

# Pin what was built, and what it was built from.
{
    grep -v '^android_' "$ROOT_DIR/scion.lock"
    echo "android_aar_sha256 = \"$(sha256 "$RUNNER_DIR/ScionActivity.aar")\""
    echo "android_dex_sha256 = \"$(sha256 "$RUNNER_DIR/classes.dex")\""
    echo "android_sources_sha256 = \"$SOURCES_SHA256\""
} > "$TMP_OUT/scion.lock"
cp "$TMP_OUT/scion.lock" "$ROOT_DIR/scion.lock"

echo "Built precompiled Android runner:"
ls -lh "$RUNNER_DIR/classes.dex" "$RUNNER_DIR/ScionActivity.aar"
