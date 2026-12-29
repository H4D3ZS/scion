#!/usr/bin/env bash
# Builds the workloads as a signed release APK, with no Gradle: `build_android.sh <out.apk>`.
# Java comes from the committed classes.dex, so what is measured is the runner apps ship with.
set -euo pipefail

OUT=${1:?usage: build_android.sh <out.apk>}
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
APP=$ROOT/benchmarks/perf/app
export ANDROID_HOME=${ANDROID_HOME:-$HOME/Library/Android/sdk}
: "${JAVA_HOME:?set JAVA_HOME to a JDK 21}"
PATH=$JAVA_HOME/bin:$PATH
TOOLS=$(ls -d "$ANDROID_HOME"/build-tools/* | sort -V | tail -1)
NDK=$(ls -d "$ANDROID_HOME"/ndk/* | sort -V | tail -1)
JAR=$(ls -d "$ANDROID_HOME"/platforms/android-*/android.jar | sort -V | tail -1)
CLANG=$(ls "$NDK"/toolchains/llvm/prebuilt/*/bin/aarch64-linux-android*-clang | sort -V | tail -1)
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=$CLANG CC_aarch64_linux_android=$CLANG
AR_aarch64_linux_android=$(dirname "$CLANG")/llvm-ar
export AR_aarch64_linux_android

SOURCE=$(python3 -I "$ROOT/benchmarks/perf/perf.py" source)
TREE=$(python3 -I "$ROOT/benchmarks/perf/perf.py" source --tree)
(cd "$APP" && SCION_PERF_SOURCE=$SOURCE cargo build --release --locked --lib --target aarch64-linux-android)
[[ $(python3 -I "$ROOT/benchmarks/perf/perf.py" source --tree) == "$TREE" ]] || { echo "the checkout changed during the build: run it again" >&2; exit 1; }
SO=$APP/target/aarch64-linux-android/release/libscion_perf.so
[[ -f $SO ]] || { echo "no $SO" >&2; exit 1; }

WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
mkdir -p "$WORK/lib/arm64-v8a"
sed -e 's/package="com.scion.hello_lippie"/package="dev.scion.perf"/' \
  -e 's/android:label="Hello Lippie"/android:label="Scion Perf"/' \
  -e 's/android:value="hello_lippie"/android:value="scion_perf"/' \
  "$ROOT/templates/android-runner/AndroidManifest.xml" > "$WORK/AndroidManifest.xml"
grep -q 'package="dev.scion.perf"' "$WORK/AndroidManifest.xml" || { echo "the runner's manifest changed" >&2; exit 1; }
"$TOOLS/aapt2" link -I "$JAR" --manifest "$WORK/AndroidManifest.xml" -o "$WORK/base.apk"
cp "$ROOT/templates/android-runner/classes.dex" "$WORK/"
cp "$SO" "$WORK/lib/arm64-v8a/"
(cd "$WORK" && zip -q base.apk classes.dex && zip -q -0 base.apk lib/arm64-v8a/libscion_perf.so)
"$TOOLS/zipalign" -f -P 16 4 "$WORK/base.apk" "$WORK/aligned.apk"
KEYS=$HOME/.scion/cache/debug.keystore
if [[ ! -f $KEYS ]]; then
  mkdir -p "$(dirname "$KEYS")"
  keytool -genkeypair -keystore "$KEYS" -storepass android -keypass android -alias sciondebug \
    -keyalg RSA -keysize 2048 -validity 10000 -dname "CN=Scion Debug" >/dev/null 2>&1
fi
"$TOOLS/apksigner" sign --ks "$KEYS" --ks-key-alias sciondebug --ks-pass pass:android --key-pass pass:android \
  --out "$OUT" "$WORK/aligned.apk"
"$TOOLS/apksigner" verify "$OUT"
rm -f "$OUT.idsig"
ls -l "$OUT"
