#!/bin/bash
# The acceptance gate. Exits 0 when every step passed, 1 when one failed, 75 when the disk was too full to go on.
#
#   ##########################################################################################
#   #  NEVER RUN THIS AS  full-gate.sh | tee log   OR PIPE IT INTO ANYTHING.                  #
#   #  The shell then reports the status of tee, which is 0: a round with two failed steps    #
#   #  announced itself as a pass that way. Run it as                                         #
#   #      ~/.scion-gate/gate <name> bash ~/.scion-gate/full-gate.sh                        #
#   #  which keeps the log in ~/.scion-gate/logs/<name>.log and exits as this script does.   #
#   #  Whatever the shell says, only a last line "full-gate: passed" is a pass.               #
#   ##########################################################################################
#
# selftest.sh proves that a failure in each step reaches the exit status.
#
# This file is kept twice, and the two must be the same: in the repository as scripts/gate/full-gate.sh, which is
# the one that is reviewed and changed, and on the machine that runs the gate. Its first step compares them, so a
# checkout is judged by the gate it carries and by no other. The lock (`gate`), the storage guard and the Cargo
# shim it runs under are the machine's own and are not in the repository.
export PATH=$HOME/.scion-gate/bin:$PATH  # Cargo under the storage guard
# P10: every step's exit code is kept.
export SCION_REQUIRE_JVM=1  # A missing JDK is a failure here, not a skipped test
[ -p /dev/stdout ] && echo "WARNING: the output is a pipe. The exit status you will see is that of its last command, not of this gate."
rc=0; failed=0; . ~/.scion-gate/storage.sh
[ -n "${SCION_STORAGE_MARK:-}" ] || { export SCION_STORAGE_MARK=$(mktemp -u); trap 'rm -f "$SCION_STORAGE_MARK"' EXIT; }
step(){
  echo "=== $*"; "$@"; c=$?
  storage_hit $c && { echo "=== exit $c"; storage_note; echo "full-gate: STOPPED, storage exhausted; $failed step(s) had failed before; not a result"; exit 75; }
  echo "=== exit $c"; [ $c = 0 ] || { rc=1; failed=$((failed + 1)); }
}
export ANDROID_HOME=$HOME/Library/Android/sdk JAVA_HOME=$HOME/Library/Java/JavaVirtualMachines/jdk-21.0.13+9-x64/Contents/Home PYTHONDONTWRITEBYTECODE=1
export PATH=$JAVA_HOME/bin:$PATH
N=$ANDROID_HOME/ndk/30.0.16248370/toolchains/llvm/prebuilt/darwin-x86_64/bin
export CC_aarch64_linux_android=$(ls $N/aarch64-linux-android*-clang | sort -V | tail -1)
export AR_aarch64_linux_android=$N/llvm-ar CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=$CC_aarch64_linux_android
S="cargo run -q -p scion-cli --bin scion --"
echo "HEAD $(git rev-parse HEAD)"; df -k / | tail -1; du -sk target ~/.cargo/targets 2>/dev/null
# A gate that differs from the one in this checkout was changed without the repository, or the checkout is older
# than the gate. Either way it is not the gate this checkout was written against.
step cmp -s "$0" scripts/gate/full-gate.sh
step cargo clippy --workspace --all-targets --no-deps -- -D warnings
# The last of the feature sets, added 2026-12-30: every `sdk-*` feature, `voice` and `background`. No lint had
# compiled them, and the first time one did it found a deprecated call. A feature added to the crate goes here.
IOS_SDK=sdk-permissions,sdk-push,sdk-haptics,sdk-secure-store,sdk-filesystem,sdk-sqlite,sdk-clipboard,sdk-device,sdk-network,sdk-biometrics,sdk-location,sdk-share,sdk-browser,sdk-system-ui,sdk-document-picker,sdk-camera,sdk-photos,sdk-media-library,sdk-audio,sdk-video,voice,background
for t in aarch64-apple-ios-sim aarch64-apple-ios; do
  step cargo clippy -p scion-ios --target $t --all-targets --no-deps -- -D warnings
  # `motion-acceptance` was added on 2026-12-30: the review of candidate C3 found that no step compiled it.
  for f in hot-reload ota hot-reload,ota devtools motion-acceptance $IOS_SDK; do step cargo clippy -p scion-ios --target $t --all-targets --features $f --no-deps -- -D warnings; done
done
step cargo clippy -p scion-android --target aarch64-linux-android --all-targets --no-deps -- -D warnings -A clippy::missing_const_for_thread_local
# Added 2026-12-30: the line above compiles none of this crate's features, and an error behind one of them was
# found only when they were turned on by hand. This one turns on every `sdk-*` feature and `background`.
# A feature that is added to the crate has to be added here.
step cargo clippy -p scion-android --target aarch64-linux-android --all-targets --no-deps --features sdk-permissions,sdk-push,sdk-haptics,sdk-secure-store,sdk-filesystem,sdk-sqlite,sdk-clipboard,sdk-device,sdk-network,sdk-biometrics,sdk-location,sdk-share,sdk-browser,sdk-system-ui,sdk-document-picker,sdk-camera,sdk-photos,sdk-media-library,sdk-audio,sdk-video,background -- -D warnings -A clippy::missing_const_for_thread_local
# Added 2026-12-30 after the review of candidate C3: the features of this crate that the two lines above leave out.
# `hot-reload` is what `scion dev` puts on a phone. With these, every feature of both hosts is in a lint step; the
# `sdk-*` features are still only compiled together.
for f in ota hot-reload devtools motion-acceptance voice; do step cargo clippy -p scion-android --target aarch64-linux-android --all-targets --no-deps --features $f -- -D warnings -A clippy::missing_const_for_thread_local; done
step cargo clippy -p scion-core -p scion-layout -p scion-wasm-abi -p scion-web -p hello-lippie-wasm -p scion-gallery-wasm -p scion-commerce-wasm --target wasm32-unknown-unknown --no-deps -- -D warnings
step python3 scripts/run-tests.py --min 1000 -- --workspace --no-fail-fast
step python3 scripts/test_run_tests.py
step python3 scripts/run-tests.py --min 1 -- -p scion-android --test motion_alloc_tests
step python3 scripts/run-tests.py --min 10 -- -p motion-acceptance --features acceptance
# Already part of the workspace run; named here so each has its own exit code.
step python3 scripts/run-tests.py --min 1 -- -p scion-cli --test build_lock_tests
step python3 scripts/run-tests.py --min 1 -- -p scion-cli --lib storage
step python3 scripts/run-tests.py --min 1 -- -p scion-cli --test intelligence_tests
# The slow tests that are ignored by default.
step python3 scripts/run-tests.py --min 1 -- -p scion-cli --test cli_tests -- --ignored
step python3 scripts/run-tests.py --min 1 -- -p scion-cli --test hot_release_audit -- --ignored
# Added 2026-12-29 for candidate C3: both were ignored by default and in no step, so no gate had ever run them.
# The first builds, tests and lints every scaffolded profile; the second tests a server with the app deleted.
step python3 scripts/run-tests.py --min 1 -- -p scion-cli --test c4_architecture_profiles -- --ignored
step python3 scripts/run-tests.py --min 1 -- -p scion-cli --test a8_separation -- --ignored
# Added 2026-12-30 with the app-extension target: Xcode itself reads the generated project and builds the
# extension, unsigned and for a device. It needs Xcode, and neither an account nor a simulator.
step python3 scripts/run-tests.py --min 1 -- -p scion-cli --test release_tests -- --ignored
step python3 scripts/run-tests.py --min 1 -- --release -p scion-android --test motion_alloc_tests -- --ignored --nocapture
# Added 2026-12-30: what each kind of motion costs. Only a release build is held to the frame budget.
step python3 scripts/run-tests.py --min 1 -- --release -p scion-cli --lib motion_cost -- --nocapture
# Upstream Cargo, in a directory of its own.
UP=$(rustup which cargo --toolchain stable); UPT=$(mktemp -d)
step $UP --version
step env CARGO_TARGET_DIR=$UPT PATH=$(dirname $UP):$PATH $UP test -p scion-core -p scion-layout
step env CARGO_TARGET_DIR=$UPT PATH=$(dirname $UP):$PATH $UP check -p scion-cli
rm -rf $UPT
# Documented exception (docs/TESTING.md): recorded, not a gate.
echo "=== cargo fmt --all --check (documented exception)"; F=$(cargo fmt --all --check 2>/dev/null | grep -c '^Diff in'); echo "=== $F differences"
step python3 benchmarks/agentic/bench.py selftest
step python3 benchmarks/devenv/test_devenv.py
step python3 benchmarks/motion/test_collect.py
step python3 benchmarks/native-input/test_checks.py
step python3 scripts/test_check_advisories.py
step python3 scripts/check-advisories.py
step python3 scripts/test_check_codesign_upstream.py
step python3 scripts/check-codesign-upstream.py --online
step cargo audit
step cargo deny check
step python3 scripts/run-tests.py --min 1 -- -p native-input --features acceptance
rm -f target/aarch64-apple-ios/release/*.dylib
# Twice: the units of the dependencies are shared by every checkout on this machine. When another build replaces one
# between these two, Cargo has to link the first binary again before it is evidence (SCION016). Fresh, a build takes 0.4 s.
for again in 1 2; do
  step cargo build --release --target aarch64-apple-ios -p scion-gallery --bin scion-gallery
  step cargo build --release --target aarch64-apple-ios -p scion-remote --bin scion-remote
done
step $S check --strict --require-tools
step $S verify --summary
step $S sdk verify
step $S knowledge validate
step $S docs --write
step git status --short
step test -z "$(git status --porcelain)"
df -k / | tail -1; du -sk target ~/.cargo/targets 2>/dev/null
[ $rc = 0 ] && echo "full-gate: passed" || echo "full-gate: FAILED, $failed step(s); look for '=== exit' lines that are not 0"
exit $rc
