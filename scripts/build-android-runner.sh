#!/usr/bin/env bash
set -euo pipefail

# Precompiles `templates/android-runner` (ScionActivity, ScionHost, ScionFragment + ScionViewMounter) into
# `classes.dex` and `ScionActivity.aar` using only `javac` + `d8` + `jar` (ZERO Gradle!).

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
RUNNER_DIR="$ROOT_DIR/templates/android-runner"

# The JDK and the SDK of this machine, wherever they are. macOS has a /usr/bin/javac also where there is no JDK.
set +eu; . "$ROOT_DIR/scripts/gate/env.sh"; set -eu
ANDROID_SDK="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
[ -n "${JAVA_HOME:-}" ] || { echo "error: no JDK 21 that works on this machine (docs/SETUP.md)" >&2; exit 1; }
JAVAC="$JAVA_HOME/bin/javac"
JAR="$JAVA_HOME/bin/jar"

# These two and no others, each compared with what Google released.
# shellcheck source=scripts/android-sdk-held.sh
source "$ROOT_DIR/scripts/android-sdk-held.sh"
PLATFORM_JAR="$(android_sdk_held "$ANDROID_SDK" "platforms;android-37.0")/android.jar"
BUILD_TOOLS="$(android_sdk_held "$ANDROID_SDK" "build-tools;37.0.0")"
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
    "$RUNNER_DIR/src/dev/scion/runner/ScionAnswers.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionTransfers.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionShared.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionStart.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionRegion.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionFiles.java" \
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
    "$RUNNER_DIR/src/dev/scion/runner/ScionOverlays.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionZoom.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionText.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionTouchRoom.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionSurface.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionSymbol.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionControls.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionChrome.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionSearch.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionSounds.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionDates.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionNative.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionNet.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionNotificationReceiver.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionNotifications.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionPage.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionPicks.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionPlugin.java" \
    "$RUNNER_DIR/src/dev/scion/runner/ScionPlugins.java"

# Package classes.jar + ScionActivity.aar. One date, one order and no word about the JDK, so that whoever builds them again
# gets the same bytes and can compare them with scion.lock.
(cd "$TMP_OUT/classes" && "$JAR" --create --no-manifest --date=2026-01-01T00:00:00Z --file "$TMP_OUT/aar/classes.jar" \
    $(find . -name '*.class' | LC_ALL=C sort))
# Not the AndroidManifest.xml beside it, which is an app's: a host would get its launcher icon and permissions.
cp "$RUNNER_DIR/library-manifest.xml" "$TMP_OUT/aar/AndroidManifest.xml"
rm -f "$RUNNER_DIR/ScionActivity.aar" # zip would keep entries that are no longer built.
(cd "$TMP_OUT/aar" && export TZ=UTC && touch -t 202601010000 AndroidManifest.xml classes.jar \
    && zip -q -X "$RUNNER_DIR/ScionActivity.aar" AndroidManifest.xml classes.jar)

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
