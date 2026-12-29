#!/usr/bin/env bash
# Scion vs Flutter vs React Native on an Android device (or an emulator, which every row then says): the same four scenarios
# (`scion_ui::bench` and its twins in `flutter_bench/` and `rn_bench/`), built as Release/AOT APKs
# and collected via `adb logcat` + `adb shell dumpsys meminfo` after a 2 s warm-up.
#
# Frame statistics come from one shared `Choreographer.FrameCallback` probe in every app
# (`SCION_FRAMES`: `android_probe/ScionFrameProbe.kt` in Flutter and React Native, its line-for-line
# Java port `templates/android-runner/src/dev/scion/runner/ScionFrameProbe.java` in Scion);
# `tools/merge_frames.py` merges it with each app's `SCION_COMPARE` report and OS `dumpsys meminfo`
# PSS/RSS memory (`SCION_MEM`).
#
#   [SCION_BENCH_SERIAL=<adb-serial>] \
#   [SCION_BENCH_PREPARE_ONLY=1  (build and verify Release APKs only)] \
#   [SCION_BENCH_SKIP_BUILD=1    (reuse APKs already staged in $WORK)] \
#   [FRAMEWORKS="scion flutter react-native"] \
#   [SCENARIOS="virtual_list_1000 theme_rebuild hero_morph glass_shader_scroll"] \
#   [FLUTTER=~/Dev_Tools/flutter/bin/flutter] \
#   benchmarks/compare/run_android_device.sh [seconds]
set -euo pipefail

SECONDS_MEASURED=${1:-10}
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
TOOLS="$ROOT/benchmarks/compare/tools"
FRAMEWORKS=${FRAMEWORKS:-scion flutter react-native}
WORK=${TMPDIR:-/tmp}/scion-compare-android
ANDROID_SDK="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
export ANDROID_HOME="$ANDROID_SDK"
export ANDROID_SDK_ROOT="$ANDROID_SDK"

if [[ -z "${JAVA_HOME:-}" ]]; then
  if [[ -d "$HOME/Library/Java/JavaVirtualMachines/jdk-21.0.13+9-x64/Contents/Home" ]]; then
    export JAVA_HOME="$HOME/Library/Java/JavaVirtualMachines/jdk-21.0.13+9-x64/Contents/Home"
  fi
fi
if [[ -n "${JAVA_HOME:-}" ]]; then
  export PATH="$JAVA_HOME/bin:$PATH"
fi

FLUTTER="${FLUTTER:-}"
if [[ -z "$FLUTTER" ]]; then
  if [[ -x "$HOME/Dev_Tools/flutter/bin/flutter" ]]; then
    FLUTTER="$HOME/Dev_Tools/flutter/bin/flutter"
  else
    FLUTTER="flutter"
  fi
fi

read -r -a SCENARIOS <<< "${SCENARIOS:-virtual_list_1000 theme_rebuild hero_morph glass_shader_scroll}"

PLATFORM_JAR="$(ls -1 "$ANDROID_SDK"/platforms/android-*/android.jar | sort -V | tail -n 1)"
BUILD_TOOLS="$(ls -1d "$ANDROID_SDK"/build-tools/* | sort -V | tail -n 1)"
NDK_DIR="$(ls -1d "$ANDROID_SDK"/ndk/* | sort -V | tail -n 1)"
HOST_TAG="$(uname -s | tr '[:upper:]' '[:lower:]')"
LLVM_BIN="$NDK_DIR/toolchains/llvm/prebuilt/${HOST_TAG}-x86_64/bin"
[[ -d "$LLVM_BIN" ]] || LLVM_BIN="$NDK_DIR/toolchains/llvm/prebuilt/${HOST_TAG}-arm64/bin"
LINKER="$LLVM_BIN/aarch64-linux-android24-clang"
AAPT2="$BUILD_TOOLS/aapt2"
ZIPALIGN="$BUILD_TOOLS/zipalign"
APKSIGNER="$BUILD_TOOLS/apksigner"
ADB="$ANDROID_SDK/platform-tools/adb"

mkdir -p "$WORK"

ensure_keystore() {
  KEYSTORE="$HOME/.scion/cache/debug.keystore"
  if [[ ! -f "$KEYSTORE" ]]; then
    mkdir -p "$(dirname "$KEYSTORE")"
    keytool -genkeypair -v \
      -keystore "$KEYSTORE" \
      -storepass android -keypass android \
      -alias sciondebug -keyalg RSA -keysize 2048 -validity 10000 \
      -dname "CN=Scion Debug,O=Project Scion,C=US" >/dev/null 2>&1
  fi
}

has_framework() {
  local want=$1
  for fw in $FRAMEWORKS; do
    [[ "$fw" == "$want" ]] && return 0
  done
  return 1
}

SCION_PKG="dev.scion.bench.scion"
SCION_ACT="dev.scion.runner.ScionActivity"
SCION_APK="$WORK/scion-gallery-release.apk"

FLUTTER_PKG="dev.scion.bench.flutter_bench"
FLUTTER_ACT=".MainActivity"
FLUTTER_APK="$WORK/flutter-bench-release.apk"

RN_PKG="com.rnbench"
RN_ACT=".MainActivity"
RN_APK="$WORK/rn-bench-release.apk"

if [[ -z "${SCION_BENCH_SKIP_BUILD:-}" ]] && has_framework scion; then
  echo "[*] Scion: release + devtools build of scion-gallery (aarch64-linux-android, zero Gradle)"
  bash "$ROOT/scripts/build-android-runner.sh" >/dev/null
  SO_PATH=$(cd "$ROOT" && CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}" \
    CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$LINKER" \
    cargo build --release --target aarch64-linux-android -p scion-gallery --lib \
      --features scion-gallery/devtools --message-format=json 2>/dev/null \
    | python3 -I -c 'import sys,json
for l in sys.stdin:
    try: m=json.loads(l)
    except ValueError: continue
    if m.get("reason")=="compiler-artifact" and m.get("target",{}).get("name")=="scion_gallery":
        for f in m.get("filenames", []):
            if f.endswith(".so"): print(f)' | tail -1)
  [[ -n "$SO_PATH" && -f "$SO_PATH" ]] || { echo "error: libscion_gallery.so not found"; exit 1; }

  STAGING="$WORK/scion-staging"
  rm -rf "$STAGING" && mkdir -p "$STAGING/lib/arm64-v8a"
  sed \
    -e "s/package=\"com.scion.hello_lippie\"/package=\"$SCION_PKG\"/" \
    -e "s/android:label=\"Hello Lippie\"/android:label=\"Scion Bench\"/" \
    -e "s/android:value=\"hello_lippie\"/android:value=\"scion_gallery\"/" \
    "$ROOT/templates/android-runner/AndroidManifest.xml" > "$STAGING/AndroidManifest.xml"

  "$AAPT2" link -I "$PLATFORM_JAR" --manifest "$STAGING/AndroidManifest.xml" -o "$STAGING/base.apk"
  cp "$ROOT/templates/android-runner/classes.dex" "$STAGING/classes.dex"
  cp "$SO_PATH" "$STAGING/lib/arm64-v8a/libscion_gallery.so"
  cp "$STAGING/base.apk" "$STAGING/unaligned.apk"
  (cd "$STAGING" && zip -q -r "$STAGING/unaligned.apk" classes.dex lib/arm64-v8a/libscion_gallery.so)
  "$ZIPALIGN" -f -p 4 "$STAGING/unaligned.apk" "$STAGING/aligned.apk"
  ensure_keystore
  "$APKSIGNER" sign --ks "$KEYSTORE" --ks-key-alias sciondebug \
    --ks-pass pass:android --key-pass pass:android \
    --out "$SCION_APK" "$STAGING/aligned.apk"
  "$APKSIGNER" verify "$SCION_APK"
  ls -lh "$SCION_APK"
fi

if [[ -z "${SCION_BENCH_SKIP_BUILD:-}" ]] && has_framework flutter; then
  echo "[*] Flutter: release AOT APK of flutter_bench (android-arm64)"
  (cd "$ROOT/benchmarks/compare/flutter_bench" && \
    "$FLUTTER" build apk --release --target-platform android-arm64 >/dev/null)
  cp "$ROOT/benchmarks/compare/flutter_bench/build/app/outputs/flutter-apk/app-release.apk" "$FLUTTER_APK"
  ls -lh "$FLUTTER_APK"
fi

if [[ -z "${SCION_BENCH_SKIP_BUILD:-}" ]] && has_framework react-native; then
  echo "[*] React Native: Release Hermes APK of rn_bench"
  RN_INIT="$WORK/rn-jdk21.init.gradle"
  cat > "$RN_INIT" <<'EOF'
import org.gradle.api.tasks.compile.JavaCompile
import org.gradle.jvm.toolchain.JavaLanguageVersion
import org.gradle.jvm.toolchain.JavaToolchainService

gradle.afterProject { proj ->
    def javaExt = proj.extensions.findByName("java")
    if (javaExt != null) {
        try { javaExt.toolchain.languageVersion.set(JavaLanguageVersion.of(21)) } catch (Exception ignored) {}
    }
    def kotlinExt = proj.extensions.findByName("kotlin")
    if (kotlinExt != null && kotlinExt.metaClass.respondsTo(kotlinExt, "jvmToolchain", Integer)) {
        try { kotlinExt.jvmToolchain(21) } catch (Exception ignored) {}
    }
    def toolchains = proj.extensions.findByType(JavaToolchainService)
    if (toolchains != null) {
        proj.tasks.withType(JavaCompile).configureEach { t ->
            t.javaCompiler.set(toolchains.compilerFor {
                languageVersion.set(JavaLanguageVersion.of(21))
            })
        }
        proj.tasks.matching { it.hasProperty("javaLauncher") }.configureEach { t ->
            try {
                t.javaLauncher.set(toolchains.launcherFor {
                    languageVersion.set(JavaLanguageVersion.of(21))
                })
            } catch (Exception ignored) {}
        }
        proj.tasks.matching { it.name.contains("Kotlin") }.configureEach { t ->
            try {
                if (t.hasProperty("kotlinJavaToolchain")) {
                    t.kotlinJavaToolchain.toolchain.use(
                        toolchains.launcherFor {
                            languageVersion.set(JavaLanguageVersion.of(21))
                        }
                    )
                }
                if (proj.extensions.findByName("android") != null
                        && t.hasProperty("compilerOptions")
                        && t.compilerOptions.hasProperty("jvmTarget")) {
                    def jvmTargetEnum = t.class.classLoader.loadClass("org.jetbrains.kotlin.gradle.dsl.JvmTarget")
                    t.compilerOptions.jvmTarget.set(jvmTargetEnum.valueOf("JVM_17"))
                }
            } catch (Exception ignored) {}
        }
    }
}
EOF
  (cd "$ROOT/benchmarks/compare/rn_bench/android" && \
    ./gradlew --init-script "$RN_INIT" \
      -Porg.gradle.java.installations.auto-download=false \
      assembleRelease -PreactNativeArchitectures=arm64-v8a --quiet)
  cp "$ROOT/benchmarks/compare/rn_bench/android/app/build/outputs/apk/release/app-release.apk" "$RN_APK"
  ls -lh "$RN_APK"
fi

if [[ -n "${SCION_BENCH_PREPARE_ONLY:-}" ]]; then
  echo "[+] prepared Release APKs in $WORK (nothing installed)"
  exit 0
fi

SERIAL="${SCION_BENCH_SERIAL:-$("$ADB" devices | awk 'NR>1 && $2=="device" {print $1; exit}')}"
[[ -n "$SERIAL" ]] || { echo "error: no connected Android device in 'device' state (run: adb devices)"; exit 1; }
ADB_CMD=("$ADB" -s "$SERIAL")

DEVICE_MODEL=$("${ADB_CMD[@]}" shell getprop ro.product.model | tr -d '\r')
DEVICE_ABI=$("${ADB_CMD[@]}" shell getprop ro.product.cpu.abi | tr -d '\r')
ANDROID_VER=$("${ADB_CMD[@]}" shell getprop ro.build.version.release | tr -d '\r')
# An emulator is as good a serial as a phone, so ask the system which it is. Every row says so.
ON=$(python3 -I "$ROOT/benchmarks/perf/perf.py" whatis --serial "$SERIAL")
echo "[*] Measuring on: $ON, $DEVICE_MODEL (Android $ANDROID_VER, $DEVICE_ABI, serial $SERIAL)"

sample_meminfo() { # pkg
  local pkg=$1
  "${ADB_CMD[@]}" shell dumpsys meminfo "$pkg" 2>/dev/null | python3 -I -c '
import re, sys, json
text = sys.stdin.read()
pss = rss = None
m = re.search(r"TOTAL PSS:\s+(\d+)\s+TOTAL RSS:\s+(\d+)", text)
if m:
    pss = round(int(m.group(1)) / 1024.0, 1)
    rss = round(int(m.group(2)) / 1024.0, 1)
else:
    m2 = re.search(r"^\s*TOTAL\s+(\d+)\s+", text, re.M)
    if m2:
        pss = round(int(m2.group(1)) / 1024.0, 1)
if pss is not None:
    out = {"peak_pss_mb": pss}
    if rss is not None:
        out["peak_rss_mb"] = rss
    print("SCION_MEM " + json.dumps(out))
'
}

RESULTS="$WORK/results.jsonl"
: > "$RESULTS"
missing=0  # Scenarios without a result. The table is still printed, and the run still fails.

run_framework() { # framework pkg activity apk
  local framework=$1 pkg=$2 act=$3 apk=$4
  echo "[*] installing $framework ($pkg)"
  "${ADB_CMD[@]}" install -r -g "$apk" >/dev/null
  for scenario in "${SCENARIOS[@]}"; do
    echo "    $framework / $scenario (${SECONDS_MEASURED}s + 2s warm-up)"
    local log="$WORK/$framework-$scenario.log"
    "${ADB_CMD[@]}" shell am force-stop "$pkg" || true
    "${ADB_CMD[@]}" logcat -c || true
    "${ADB_CMD[@]}" logcat -v brief ScionBench:I flutter:I ReactNativeJS:I '*:S' > "$log" 2>&1 &
    local log_pid=$!

    "${ADB_CMD[@]}" shell am start -W -n "$pkg/$act" \
      --es scion.bench "$scenario" \
      --es scion.bench_seconds "$SECONDS_MEASURED" \
      --es SCION_BENCH "$scenario" \
      --es SCION_BENCH_REPORT_SECONDS "$SECONDS_MEASURED" \
      --ez scion.perf_overlay false >/dev/null

    local peak_pss=0
    local peak_rss=0
    local mem_line=""
    local deadline=$((SECONDS_MEASURED + 22))
    local elapsed=0
    while (( elapsed < deadline )); do
      if (( elapsed >= 3 && elapsed % 2 == 1 )); then
        local sample
        sample=$(sample_meminfo "$pkg" || true)
        if [[ -n "$sample" ]]; then
          mem_line=$(python3 -I - "$peak_pss" "$peak_rss" "$sample" <<'PY'
import json, sys
p0, r0 = float(sys.argv[1]), float(sys.argv[2])
d = json.loads(sys.argv[3].split(" ", 1)[1])
p = max(p0, float(d.get("peak_pss_mb", 0)))
r = max(r0, float(d.get("peak_rss_mb", 0)))
print(f"{p:.1f} {r:.1f}")
PY
)
          peak_pss="${mem_line%% *}"
          peak_rss="${mem_line#* }"
        fi
      fi
      case "$framework" in
        scion | flutter)
          if grep -q 'SCION_FRAMES' "$log" 2>/dev/null && grep -q 'SCION_COMPARE' "$log" 2>/dev/null; then
            break
          fi
          ;;
        *)
          if grep -q 'SCION_FRAMES' "$log" 2>/dev/null; then
            sleep 1
            break
          fi
          ;;
      esac
      sleep 1
      elapsed=$((elapsed + 1))
    done

    kill "$log_pid" 2>/dev/null || true
    wait "$log_pid" 2>/dev/null || true
    "${ADB_CMD[@]}" shell am force-stop "$pkg" || true

    if [[ "$peak_pss" != "0" ]]; then
      if [[ "$peak_rss" != "0" ]]; then
        echo "SCION_MEM {\"peak_pss_mb\":$peak_pss,\"peak_rss_mb\":$peak_rss}" >> "$log"
      else
        echo "SCION_MEM {\"peak_pss_mb\":$peak_pss}" >> "$log"
      fi
    fi

    python3 -I "$TOOLS/merge_frames.py" --on "$ON" "$framework" "$scenario" "$log" >> "$RESULTS" || { echo "      no result (see $log)"; missing=$((missing + 1)); }
  done
}

for fw in $FRAMEWORKS; do
  case "$fw" in
    scion) run_framework scion "$SCION_PKG" "$SCION_ACT" "$SCION_APK" ;;
    flutter) run_framework flutter "$FLUTTER_PKG" "$FLUTTER_ACT" "$FLUTTER_APK" ;;
    react-native) run_framework react-native "$RN_PKG" "$RN_ACT" "$RN_APK" ;;
  esac
done

python3 -I "$TOOLS/table.py" "$RESULTS"
echo "raw results: $RESULTS"
[[ $missing == 0 ]] || { echo "error: $missing scenario(s) gave no result" >&2; exit 1; }
