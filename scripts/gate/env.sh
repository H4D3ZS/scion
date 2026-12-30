# Sourced by the scripts beside it. Finds the tools of this machine and names no path of any machine.
#
#   SCION_GATE_HOME   the lock, the logs, the rounds and the pinned guard; default ~/.scion-gate
#   ANDROID_HOME      the SDK: as set, else ANDROID_SDK_ROOT, ~/Library/Android/sdk or ~/Android/Sdk
#   JAVA_HOME         a JDK 21 that works: SCION_JAVA_HOME, as set, else the first installed one that makes a key
#   CC_ and AR_...    the NDK's compiler and archiver for aarch64-linux-android, of the newest NDK installed
#
# What is not found is left unset, and the step that needs it fails and says so. `scion doctor` says what to install.
export SCION_GATE_HOME=${SCION_GATE_HOME:-$HOME/.scion-gate}

for at in "${ANDROID_HOME:-}" "${ANDROID_SDK_ROOT:-}" "$HOME/Library/Android/sdk" "$HOME/Android/Sdk"; do
  [ -n "$at" ] && [ -d "$at/platform-tools" ] && { export ANDROID_HOME=$at; break; }
done
if [ -n "${ANDROID_HOME:-}" ]; then
  ndk=$(ls -d "$ANDROID_HOME"/ndk/*/toolchains/llvm/prebuilt/*/bin 2>/dev/null | sort -V | tail -1)
  if [ -n "$ndk" ]; then
    export CC_aarch64_linux_android=$(ls "$ndk"/aarch64-linux-android*-clang 2>/dev/null | sort -V | tail -1)
    export AR_aarch64_linux_android=$ndk/llvm-ar CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=$CC_aarch64_linux_android
  fi
  case ":$PATH:" in *":$ANDROID_HOME/platform-tools:"*) ;; *) export PATH=$PATH:$ANDROID_HOME/platform-tools;; esac
fi

# Whether the JDK at $1 is a 21 that can do work. Some start, print their version and then never finish, or crash once
# code is compiled (knowledge entry 0020), so it has to make a key, in half a minute.
jdk_works() {
  [ -x "$1/bin/keytool" ] && [ -x "$1/bin/javac" ] || return 1
  case "$(sed -n 's/^JAVA_VERSION="\([0-9]*\).*/\1/p' "$1/release" 2>/dev/null)" in 21) ;; *) return 1;; esac
  local key; key=$(mktemp -u "${TMPDIR:-/tmp}/scion-jdk.XXXXXX")
  perl -e 'alarm 30; exec @ARGV' "$1/bin/keytool" -genkeypair -keystore "$key" -storepass android -keypass android -alias a \
    -keyalg RSA -keysize 2048 -dname CN=a >/dev/null 2>&1
  [ -s "$key" ]; local made=$?; rm -f "$key"; return $made
}
if [ "$(cat "$SCION_GATE_HOME/jdk" 2>/dev/null)" != "${JAVA_HOME:-none}" ]; then  # The answer of an earlier run stands.
  for at in "${SCION_JAVA_HOME:-}" "${JAVA_HOME:-}" "$(cat "$SCION_GATE_HOME/jdk" 2>/dev/null)" \
            "$HOME"/Library/Java/JavaVirtualMachines/*21*/Contents/Home /Library/Java/JavaVirtualMachines/*21*/Contents/Home \
            /opt/homebrew/opt/openjdk@21/libexec/openjdk.jdk/Contents/Home /usr/lib/jvm/*21*; do
    [ -n "$at" ] && jdk_works "$at" && { export JAVA_HOME=$at; mkdir -p "$SCION_GATE_HOME"; echo "$at" > "$SCION_GATE_HOME/jdk"; break; }
  done
fi
if [ -n "${JAVA_HOME:-}" ]; then case ":$PATH:" in *":$JAVA_HOME/bin:"*) ;; *) export PATH=$JAVA_HOME/bin:$PATH;; esac; fi
