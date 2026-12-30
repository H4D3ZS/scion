#!/bin/bash
# usage: scripts/setup/bootstrap.sh [--check] [--only part,part] [--accept-android-licenses] [--emulator]
#
# Prepares a Mac for working on Scion: the versions in versions.env, from their publishers. What it downloads itself
# (rustup, the JDK, Google's command-line tools) is checked against a checksum recorded there, and is not opened when that
# differs. The platforms and the build tools that sdkmanager installs are compared with scripts/android-sdk-held.sh, and removed
# when they are not Google's; the NDK and what rustup and Cargo fetch is checked by those alone. Run it from a checkout. It can be run again: what is there
# already is left alone, also in another version, which it names.
#
#   --check                      looks, installs nothing
#   --only part,part             of: base xcode rust cargo-tools jdk android cli gate
#   --accept-android-licenses    you have read and accept Google's SDK licences (sdkmanager shows them otherwise)
#   --emulator                   also Google's emulator, one system image and the virtual device the acceptance uses
#
# It asks for no password, uses no sudo, changes no shell profile, and touches no certificate, key or account. Installing
# Rust makes the pinned toolchain the default one of rustup. What only
# a person can do ends as "manual", with what to do. States: present, installed, manual, failed, not-executed.
# The record, with the seconds each part took, is in $SCION_GATE_HOME/setup/.
set -u
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd); cd "$here/../.." || exit 2
. "$here/versions.env"; . "$here/../android-sdk-held.sh"
check= only= licences= emulator=
while [ $# -gt 0 ]; do case $1 in
  --check) check=1;; --only) shift; only=,${1:-},;; --accept-android-licenses) licences=1;; --emulator) emulator=1;;
  *) sed -n '2p' "${BASH_SOURCE[0]}" | cut -c3-; exit 2;;
esac; shift; done

parts="base xcode rust cargo-tools jdk android cli gate"
if [ -n "$only" ]; then
  # With a space in it every name is known and none is found, and then nothing is looked at.
  case $only in *[!a-z,-]*) echo "--only wants names with commas between them and nothing else, of: ${parts// /, }"; exit 2;; esac
  names=0
  for name in ${only//,/ }; do
    case " $parts " in *" $name "*) names=$((names + 1));; *) echo "there is no part '$name', only: ${parts// /, }"; exit 2;; esac
  done
  [ $names -gt 0 ] || { echo "--only wants one or more of: ${parts// /, }"; exit 2; }
fi

home=${SCION_GATE_HOME:-$HOME/.scion-gate}; stamp=$(date -u +%Y-%m-%dT%H%M%SZ); mkdir -p "$home/setup"; record=$home/setup/bootstrap-$stamp.tsv
export PATH=$HOME/.cargo/bin:$PATH ANDROID_HOME=${ANDROID_HOME:-$HOME/Library/Android/sdk}
sdkmanager=$ANDROID_HOME/cmdline-tools/latest/bin/sdkmanager
worst=0 looked=0
say() { printf '%-12s %-13s %5ss  %s\n' "$1" "$2" "$3" "$4"; printf '%s\t%s\t%s\t%s\n' "$1" "$2" "$3" "$4" >> "$record"; }

# part <name> <how to see that it is there> <how to install it> <what to do by hand when there is no other way>
# The first prints what it found and succeeds, or says what is missing and fails.
part() {
  local name=$1 look=$2 install=$3 by_hand=${4:-} found began=$SECONDS
  [ -z "$only" ] || case $only in *",$name,"*) ;; *) return;; esac
  looked=$((looked + 1))
  if found=$($look 2>&1); then say "$name" present 0 "$found"; return; fi
  if [ -n "$by_hand" ]; then say "$name" manual 0 "$found. $by_hand"; [ $worst -lt 2 ] && worst=2; return; fi
  if [ -n "$check" ]; then say "$name" not-executed 0 "$found"; [ $worst -lt 2 ] && worst=2; return; fi
  echo "--- $name: $found; installing"
  # Not in a condition: bash ignores `set -e` there, and an installer would go on after a wrong checksum.
  ( set -e; $install ); local code=$?
  if [ $code -ne 0 ]; then say "$name" failed $((SECONDS - began)) "the installation ended with $code"; worst=1
  elif found=$($look 2>&1); then say "$name" installed $((SECONDS - began)) "$found"
  else say "$name" failed $((SECONDS - began)) "it was installed, and $found"; worst=1; fi
}
# fetch <url> <sha1|sha256> <digest> <file>   The file is gone again when it is not the one that was recorded.
fetch() {
  curl -fL --retry 3 --proto '=https' --tlsv1.2 -o "$4" "$1" || { rm -f "$4"; echo "$1 could not be downloaded"; return 1; }
  [ "$(shasum -a "${2#sha}" "$4" | cut -d ' ' -f 1)" = "$3" ] || { rm -f "$4"; echo "the checksum of $1 is not the one in versions.env: deleted, not opened"; return 1; }
}

look_base() {
  [ "$(uname -sm)" = "Darwin arm64" ] || { echo "this is $(uname -sm), and only a Mac with Apple silicon is supported by this script"; return 1; }
  xcode-select -p >/dev/null 2>&1 || { echo "Apple's command-line tools are not installed"; return 1; }
  # The repository names its objects by SHA-256, which an old git cannot read.
  local t; t=$(mktemp -d); git init -q --object-format=sha256 "$t/r" 2>/dev/null || { rm -rf "$t"; echo "$(git --version) cannot read a SHA-256 repository"; return 1; }; rm -rf "$t"
  local free; free=$(df -k "$HOME" | awk 'NR==2{printf "%d", $4 / 1048576}')
  echo "macOS $(sw_vers -productVersion), $(git --version | cut -d ' ' -f 3), $(python3 --version), $free GiB free$([ "$free" -ge "$FREE_GIB" ] || echo " (less than the $FREE_GIB that a build of everything wants)")"
}
look_xcode() {
  local v sdk; v=$(xcodebuild -version 2>/dev/null | sed -n 's/^Xcode //p')
  [ -n "$v" ] || { echo "Xcode is not installed or not selected"; return 1; }
  sdk=$(xcrun --sdk iphoneos --show-sdk-version 2>/dev/null) || { echo "Xcode $v has no iPhone SDK selected"; return 1; }
  xcodebuild -checkFirstLaunchStatus >/dev/null 2>&1 || { echo "Xcode $v has not finished its first launch"; return 1; }
  [ "${v%%.*}" -ge "$XCODE_MAJOR" ] || { echo "Xcode $v is older than $XCODE_MAJOR"; return 1; }
  echo "Xcode $v, iPhone SDK $sdk$([ "$sdk" = "$IPHONEOS_SDK" ] || echo " (accepted with $IPHONEOS_SDK)")"
}
look_rust() {
  command -v rustup >/dev/null || { echo "rustup is not installed"; return 1; }
  rustup run "$RUST_TOOLCHAIN" rustc -V >/dev/null 2>&1 || {
    # `stable` is as good while it is the same release.
    [ "$(rustc -V 2>/dev/null | cut -d ' ' -f 2)" = "$RUST_TOOLCHAIN" ] || { echo "Rust $RUST_TOOLCHAIN is not installed"; return 1; }; }
  local have target; have=$(rustup target list --installed 2>/dev/null)
  for target in $RUST_TARGETS; do grep -qx "$target" <<< "$have" || { echo "the target $target is not installed"; return 1; }; done
  echo "$(rustc -V | cut -d ' ' -f 1-2), $(cargo -V | cut -d ' ' -f 1-2), $(wc -w <<< "$RUST_TARGETS" | tr -d ' ') targets"
}
install_rust() {
  if ! command -v rustup >/dev/null; then
    local t; t=$(mktemp -d); fetch "$RUSTUP_URL" sha256 "$RUSTUP_SHA256" "$t/rustup-init" || return 1
    chmod +x "$t/rustup-init"; "$t/rustup-init" -y --no-modify-path --profile minimal --default-toolchain none; rm -rf "$t"
  fi
  rustup toolchain install "$RUST_TOOLCHAIN" --profile minimal --no-self-update $(printf -- '--component %s ' $RUST_COMPONENTS) $(printf -- '--target %s ' $RUST_TARGETS)
  rustup default "$RUST_TOOLCHAIN"
}
look_cargo_tools() {
  local deny audit; deny=$(cargo deny --version 2>/dev/null | awk '{print $2}'); audit=$(cargo audit --version 2>/dev/null | awk '{print $2}')
  [ -n "$deny" ] || { echo "cargo-deny is not installed"; return 1; }; [ -n "$audit" ] || { echo "cargo-audit is not installed"; return 1; }
  echo "cargo-deny $deny$([ "$deny" = "$CARGO_DENY" ] || echo " (accepted with $CARGO_DENY)"), cargo-audit $audit$([ "$audit" = "$CARGO_AUDIT" ] || echo " (accepted with $CARGO_AUDIT)")"
}
install_cargo_tools() { cargo install --locked "cargo-deny@$CARGO_DENY" && cargo install --locked "cargo-audit@$CARGO_AUDIT"; }
look_jdk() {
  local at; at=$(unset JAVA_HOME; . "$here/../gate/env.sh"; echo "${JAVA_HOME:-}")
  [ -n "$at" ] || { echo "no JDK 21 that works"; return 1; }
  local v other=; v=$(sed -n 's/^JAVA_RUNTIME_VERSION="\([^"]*\)".*/\1/p' "$at/release")
  [ "${v#"$JDK"}" != "$v" ] || other=" (accepted with $JDK)"
  echo "JDK $v, $(sed -n 's/^OS_ARCH="\([^"]*\)".*/\1/p' "$at/release"), makes a key$other"
}
install_jdk() {
  local t; t=$(mktemp -d); fetch "$JDK_ARM64_URL" sha256 "$JDK_ARM64_SHA256" "$t/jdk.tgz" || return 1
  mkdir -p "$HOME/Library/Java/JavaVirtualMachines"; tar -xzf "$t/jdk.tgz" -C "$HOME/Library/Java/JavaVirtualMachines"; rm -rf "$t"
}
look_android() {
  [ -x "$ANDROID_HOME/platform-tools/adb" ] || { echo "no Android SDK in ${ANDROID_HOME/#$HOME/~}"; return 1; }
  local package want="$ANDROID_PACKAGES"; [ -n "$emulator" ] && want="$want emulator $ANDROID_IMAGE"
  for package in $want; do [ -d "$ANDROID_HOME/${package//;//}" ] || { echo "$package is not installed"; return 1; }; done
  for package in $want; do android_sdk_gets_in "$package" || continue; android_sdk_held "$ANDROID_HOME" "$package" >/dev/null || return 1; done
  if [ -n "$emulator" ]; then [ -f "$HOME/.android/avd/$AVD_NAME.ini" ] || { echo "the virtual device $AVD_NAME does not exist"; return 1; }; fi
  echo "$(tr ' ' ',' <<< "$ANDROID_PACKAGES")${emulator:+, $AVD_NAME}"
}
install_android() {
  local package want="$ANDROID_PACKAGES" t; [ -n "$emulator" ] && want="$want emulator $ANDROID_IMAGE"
  . "$here/../gate/env.sh"  # sdkmanager needs the JDK
  if [ ! -x "$sdkmanager" ]; then
    t=$(mktemp -d); fetch "$ANDROID_TOOLS_URL" sha1 "$ANDROID_TOOLS_SHA1" "$t/tools.zip" || return 1
    mkdir -p "$ANDROID_HOME/cmdline-tools"; unzip -q "$t/tools.zip" -d "$t"; rm -rf "$ANDROID_HOME/cmdline-tools/latest"; mv "$t/cmdline-tools" "$ANDROID_HOME/cmdline-tools/latest"; rm -rf "$t"
  fi
  # The licences are Google's, between Google and whoever installs. Without the flag it shows them and waits for a yes.
  if [ -n "$licences" ]; then yes | "$sdkmanager" --sdk_root="$ANDROID_HOME" --licenses >/dev/null || true; else "$sdkmanager" --sdk_root="$ANDROID_HOME" --licenses; fi
  for package in $want; do
    [ -d "$ANDROID_HOME/${package//;//}" ] && continue
    "$sdkmanager" --sdk_root="$ANDROID_HOME" "$package"
    android_sdk_gets_in "$package" || continue
    # sdkmanager has unpacked it, and nothing in it has run.
    android_sdk_held "$ANDROID_HOME" "$package" >/dev/null || { rm -rf "${ANDROID_HOME:?}/${package//;//}"; echo "$package: deleted, not used"; return 1; }
  done
  if [ -n "$emulator" ] && [ ! -f "$HOME/.android/avd/$AVD_NAME.ini" ]; then
    echo no | "$ANDROID_HOME/cmdline-tools/latest/bin/avdmanager" create avd -n "$AVD_NAME" -k "$ANDROID_IMAGE" -d "$AVD_DEVICE"
  fi
}
look_cli() {
  command -v scion >/dev/null || { echo "the scion command is not installed"; return 1; }
  echo "$(scion --version 2>/dev/null | head -1) in $(command -v scion | sed "s#^$HOME#~#")"
}
install_cli() { cargo install --locked --path crates/scion-cli --bin scion; }
look_gate() {
  [ -x "$home/bin/scion-guard" ] || { echo "the gate has no storage guard yet"; return 1; }
  echo "ready in ${home/#$HOME/~}"
}
install_gate() { scripts/gate/setup.sh; }

printf '%-12s %-13s %6s  %s\n' part state time detail; printf 'part\tstate\tseconds\tdetail\n' > "$record"
look_base >/dev/null 2>&1 || base_hand="Run: xcode-select --install, and accept the dialog it opens. Then run this again."
part base look_base true "${base_hand:-}"
part xcode look_xcode true "Install Xcode $XCODE_MAJOR or newer from the App Store or developer.apple.com, open it once, and run: sudo xcode-select -s /Applications/Xcode.app && sudo xcodebuild -license accept && sudo xcodebuild -runFirstLaunch. Without it everything but iOS works."
part rust look_rust install_rust
part cargo-tools look_cargo_tools install_cargo_tools
part jdk look_jdk install_jdk
part android look_android install_android
part cli look_cli install_cli
part gate look_gate install_gate
echo; echo "record: $record"
[ $looked -gt 0 ] || { echo "no part was looked at"; worst=1; }
case $worst in
  0) echo "bootstrap: ready. Next: scion doctor, then scripts/setup/acceptance.py";;
  1) echo "bootstrap: FAILED, a part above says where";;
  2) echo "bootstrap: not complete, a part above is left to do";;
esac
echo "In a new terminal: export PATH=\"\$HOME/.cargo/bin:\$PATH\" ANDROID_HOME=\"${ANDROID_HOME/#$HOME/\$HOME}\""
exit $worst
