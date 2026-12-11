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

"$JAVAC" --release 11 \
    -classpath "$PLATFORM_JAR" \
    -d "$TMP_OUT/classes" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionActivity.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionHost.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionCamera.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionFragment.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionSecureStorage.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionWireDecoder.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionViewMounter.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionDevtools.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionFrameProbe.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionVelocity.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionNet.java"

# Package classes.jar + ScionActivity.aar
"$JAR" cf "$TMP_OUT/aar/classes.jar" -C "$TMP_OUT/classes" .
cp "$RUNNER_DIR/AndroidManifest.xml" "$TMP_OUT/aar/AndroidManifest.xml"
(cd "$TMP_OUT/aar" && zip -q -r "$RUNNER_DIR/ScionActivity.aar" AndroidManifest.xml classes.jar)

# Precompile classes.dex directly via d8 (min API 24)
"$D8" --min-api 24 --lib "$PLATFORM_JAR" --output "$RUNNER_DIR" "$TMP_OUT/aar/classes.jar"

echo "Built precompiled Android runner:"
ls -lh "$RUNNER_DIR/classes.dex" "$RUNNER_DIR/ScionActivity.aar"
