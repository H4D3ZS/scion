#!/bin/bash
# The acceptance gate. Exits 0 when every step passed, 1 when one failed, 75 when the disk was too full to go on.
#
#   ##########################################################################################
#   #  NEVER RUN THIS AS  full-gate.sh | tee log   OR PIPE IT INTO ANYTHING.                  #
#   #  The shell then reports the status of tee, which is 0: a round with two failed steps    #
#   #  announced itself as a pass that way. Run it as                                         #
#   #      scripts/gate/run.sh <name> scripts/gate/full-gate.sh                               #
#   #  which waits for the machine's build lock, keeps the log in                             #
#   #  ~/.scion-gate/logs/<name>.log and exits as this script does.                           #
#   #  Whatever the shell says, only a last line "full-gate: passed" is a pass.               #
#   ##########################################################################################
#
# A checkout is judged by the gate it carries: this script changes into its own checkout and uses the scripts beside it.
# Until 30 December 2026 a copy on the machine was run and compared with this one; the lock, the storage guard and the
# Cargo shim were the machine's own. Now there is nothing but the checkout, and `setup.sh` prepares a machine for it.
# Its first step, selftest.py, proves that a failure in each step reaches the exit status.
#
# `--part <n>` runs one part of it, between two lines that begin with `part`. in-parts.sh runs all of them, one after the other.
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd); cd "$here/../.." || exit 2
. "$here/env.sh"; . "$here/storage.sh"
export PATH=$here/bin:$PATH  # Cargo under the storage guard
# A missing JDK, iOS target, Xcode or Node is a failure here, not a skipped test. Node was the one guard the tests had
# and this gate did not set: `crates/scion-web/tests/storage_js_tests.rs:15` reads SCION_REQUIRE_NODE and would otherwise
# skip itself and count as passed. A test that skips itself and is then counted green is an absence reported as success.
# SCION_REQUIRE_OPENSSL covers the three tests that need the key. Set here before the guard that reads it lands, which is
# safe: no test reads it yet, so it is a no-op until then, and one fewer thing to remember at that landing. openssl on
# this machine is 4.1.1.
export SCION_REQUIRE_JVM=1 SCION_REQUIRE_IOS=1 SCION_REQUIRE_XCODE=1 SCION_REQUIRE_NODE=1 SCION_REQUIRE_OPENSSL=1 PYTHONDONTWRITEBYTECODE=1
# Each crate is compiled once here, and an incremental cache pays off only the second time. The caches of the test programs
# of a few checkouts were 11 GB after 24 minutes on 31 December. GitHub's runs have been without them all along.
export CARGO_INCREMENTAL=0
[ -p /dev/stdout ] && echo "WARNING: the output is a pipe. The exit status you will see is that of its last command, not of this gate."
rc=0; failed=0  # Every step's exit code is kept.
only=; [ "${1:-}" = --part ] && only=${2:-}; now=0; ran=0
part(){ now=$((now + 1)); }
mine(){ [ -z "$only" ] || [ "$only" = $now ]; }
[ -n "${SCION_STORAGE_MARK:-}" ] || { export SCION_STORAGE_MARK=$(mktemp -u); trap 'rm -f "$SCION_STORAGE_MARK"' EXIT; }
step(){
  mine || return 0
  ran=$((ran + 1)); echo "=== $*"; local at=$SECONDS; "$@"; c=$?
  storage_hit $c && { echo "=== exit $c"; storage_note; echo "full-gate: STOPPED, storage exhausted; $failed step(s) had failed before; not a result"; exit 75; }
  echo "=== exit $c after $((SECONDS - at)) s"; [ $c = 0 ] || { rc=1; failed=$((failed + 1)); }
}
S="cargo run -q -p scion-cli --bin scion --"
echo "HEAD $(git rev-parse HEAD)"; df -k / | tail -1; [ -n "$only" ] || du -sk target ~/.cargo/targets 2>/dev/null
part  # The scripts themselves, and every lint.
step python3 scripts/gate/selftest.py
step python3 scripts/gate/test_watch.py
step python3 scripts/recovery/test_backup.py
step python3 scripts/setup/test_bootstrap.py
# The lists that hold Android builds are what the publishers serve. It reads a few hundred small files over the network.
step python3 scripts/test_android_lists.py
step python3 scripts/android-gradle-list.py
step python3 scripts/android-sdk-packages.py
step python3 scripts/rust-release.py
step cargo update --workspace --locked --offline
step python3 scripts/setup/test_acceptance.py
step cargo clippy --workspace --all-targets --no-deps -- -D warnings
# The last of the feature sets, added 2026-12-30: every `sdk-*` feature, `voice` and `background`. No lint had
# compiled them, and the first time one did it found a deprecated call. A feature added to the crate goes here.
IOS_SDK=sdk-permissions,sdk-notifications,sdk-push,sdk-background-push,sdk-haptics,sdk-secure-store,sdk-filesystem,sdk-sqlite,sdk-clipboard,sdk-device,sdk-network,sdk-biometrics,sdk-location,sdk-share,sdk-browser,sdk-system-ui,sdk-document-picker,sdk-camera,sdk-photos,sdk-media-library,sdk-audio,sdk-video,sdk-app-group,sdk-transfers,voice,background
# The third shows an iOS app in a window on this Mac (`scion dev --device mac`, `scion verify --native`).
for t in aarch64-apple-ios-sim aarch64-apple-ios aarch64-apple-ios-macabi; do
  step cargo clippy -p scion-ios --target $t --all-targets --no-deps -- -D warnings
  # `motion-acceptance` was added on 2026-12-30: the review of candidate C3 found that no step compiled it.
  for f in hot-reload ota hot-reload,ota devtools motion-acceptance sdk-notifications $IOS_SDK; do step cargo clippy -p scion-ios --target $t --all-targets --features $f --no-deps -- -D warnings; done
done
step cargo clippy -p scion-android --target aarch64-linux-android --all-targets --no-deps -- -D warnings -A clippy::missing_const_for_thread_local
# Added 2026-12-30: the line above compiles none of this crate's features, and an error behind one of them was
# found only when they were turned on by hand. This one turns on every `sdk-*` feature and `background`.
# A feature that is added to the crate has to be added here.
step cargo clippy -p scion-android --target aarch64-linux-android --all-targets --no-deps --features sdk-permissions,sdk-notifications,sdk-push,sdk-background-push,sdk-haptics,sdk-secure-store,sdk-filesystem,sdk-sqlite,sdk-clipboard,sdk-device,sdk-network,sdk-biometrics,sdk-location,sdk-share,sdk-browser,sdk-system-ui,sdk-document-picker,sdk-camera,sdk-photos,sdk-media-library,sdk-audio,sdk-video,sdk-transfers,sdk-app-group,background -- -D warnings -A clippy::missing_const_for_thread_local
# Added 2026-12-30 after the review of candidate C3: the features of this crate that the two lines above leave out.
# `hot-reload` is what `scion dev` puts on a phone. With these, every feature of both hosts is in a lint step; the
# `sdk-*` features are still only compiled together.
for f in ota hot-reload devtools motion-acceptance voice sdk-notifications; do step cargo clippy -p scion-android --target aarch64-linux-android --all-targets --no-deps --features $f -- -D warnings -A clippy::missing_const_for_thread_local; done
step cargo clippy -p scion-core -p scion-layout -p scion-wasm-abi -p scion-web -p hello-lippie-wasm -p scion-gallery-wasm -p scion-commerce-wasm --target wasm32-unknown-unknown --no-deps -- -D warnings
part  # The tests of the workspace.
step python3 scripts/run-tests.py --min 1000 -- --workspace --no-fail-fast
step python3 scripts/test_run_tests.py
step python3 scripts/run-tests.py --min 1 -- -p scion-android --test motion_alloc_tests
step python3 scripts/run-tests.py --min 10 -- -p motion-acceptance --features acceptance
# Already part of the workspace run; named here so each has its own exit code.
step python3 scripts/run-tests.py --min 1 -- -p scion-cli --test build_lock_tests
step python3 scripts/run-tests.py --min 1 -- -p scion-cli --lib storage
step python3 scripts/run-tests.py --min 1 -- -p scion-cli --test intelligence_tests
part  # The slow tests that are ignored by default.
step python3 scripts/run-tests.py --min 1 -- -p scion-cli --test cli_tests -- --ignored
step python3 scripts/run-tests.py --min 1 -- -p scion-cli --test hot_release_audit -- --ignored
# Added 2026-12-29 for candidate C3: both were ignored by default and in no step, so no gate had ever run them.
# The first builds, tests and lints every scaffolded profile; the second tests a server with the app deleted.
step python3 scripts/run-tests.py --min 1 -- -p scion-cli --test c4_architecture_profiles -- --ignored
step python3 scripts/run-tests.py --min 1 -- -p scion-cli --test a8_separation -- --ignored
# Added 2026-12-30 with the app-extension target: Xcode itself reads the generated project, builds the extension,
# links an adapter and archives an app, unsigned and for a device. It needs Xcode, and neither an account nor a simulator.
step python3 scripts/run-tests.py --min 3 -- -p scion-cli --test release_tests -- --ignored
# Added 2026-12-30: what only UIKit can say, in a window on this Mac, so somebody has to be logged in. Faults planted in
# an app are found there, its bars and sheet are there on the first frame, and a release build has nothing of all this.
step python3 scripts/run-tests.py --min 6 -- -p scion-cli --test native_verify -- --ignored
step python3 scripts/run-tests.py --min 1 -- -p scion-cli --lib verify::native -- --ignored
step cargo test -p scion-ios --target aarch64-apple-ios-macabi --test mac_exit
step cargo test -p scion-ios --target aarch64-apple-ios-macabi --features sdk-background-push,sdk-transfers --test mac_push
step cargo test -p scion-ios --target aarch64-apple-ios-macabi --test mac_answers
# Added 2026-12-30 with the native halves of the plugins: Scion's own commands compile their Swift, Java and Kotlin, and an
# app on this Mac gets answers from them. Gradle and the two Java tests below load pinned libraries from Google and Maven.
step python3 scripts/run-tests.py --min 3 -- -p scion-cli --lib xcode::adapters -- --ignored
part  # The vendors' tools and libraries.
step python3 scripts/run-tests.py --min 4 -- -p scion-cli --lib gradle -- --ignored --test-threads 2
# Purchases against Apple's own StoreKit code and the real classes of Play Billing. No account, and no money moves.
step python3 scripts/run-tests.py --min 2 -- -p scion-plugin-storekit2 --test apple_storekit -- --ignored
step python3 scripts/run-tests.py --min 1 -- -p store-paywall --test catalyst -- --ignored
step python3 scripts/run-tests.py --min 1 -- -p scion-plugin-play-billing --test jvm -- --ignored
step python3 scripts/run-tests.py --min 1 -- -p scion-plugin-fcm --test jvm -- --ignored
step python3 scripts/run-tests.py --min 1 -- -p scion-plugin-revenuecat --test compiles -- --ignored
# The Material adapter we ship, compiled over Google's library. It was the one vendor-library test this gate did not
# name, and its own test is `#[ignore]`d, so nothing ran it: the gate would have stayed green if that adapter had stopped
# compiling. Ten archives, 6 MB together, each held to its SHA-256; about half a minute.
step python3 scripts/run-tests.py --min 1 -- -p scion-plugin-material-expressive --test jvm -- --ignored
# The longer walk through the orders of events. Its own comment says this gate runs it, so without this line that
# sentence is false the moment the test is public. It walks at least 200,000 orders of up to five events and fails below
# that floor; 333,219 in 37.9 s when it was last run. Six and seven events have not run since 31 December.
step python3 scripts/run-tests.py --min 1 -- -p scion-platform --test sync_order_tests -- --ignored
part  # What a release costs, upstream Cargo, the benchmarks and the advisories.
step python3 scripts/run-tests.py --min 1 -- --release -p scion-android --test motion_alloc_tests -- --ignored --nocapture
# Added 2026-12-30: what each kind of motion costs. Only a release build is held to the frame budget.
step python3 scripts/run-tests.py --min 1 -- --release -p scion-cli --lib motion_cost -- --nocapture
# Upstream Cargo, in a directory of its own.
UP=$(rustup which cargo); UPT=$(mktemp -d)
step $UP --version
step env CARGO_TARGET_DIR=$UPT PATH=$(dirname $UP):$PATH $UP test -p scion-core -p scion-layout
step env CARGO_TARGET_DIR=$UPT PATH=$(dirname $UP):$PATH $UP check -p scion-cli
rm -rf $UPT
# Documented exception (docs/TESTING.md): recorded, not a gate.
mine && { echo "=== cargo fmt --all --check (documented exception)"; F=$(cargo fmt --all --check 2>/dev/null | grep -c '^Diff in'); echo "=== $F differences"; }
step python3 benchmarks/agentic/bench_test.py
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
part  # A release for a phone, and every screen of every app.
mine && rm -f target/aarch64-apple-ios/release/*.dylib
# Twice: the units of the dependencies are shared by every checkout on this machine. When another build replaces one
# between these two, Cargo has to link the first binary again before it is evidence (SCION016). Fresh, a build takes 0.4 s.
for again in 1 2; do
  step cargo build --release --target aarch64-apple-ios -p scion-gallery --bin scion-gallery
  step cargo build --release --target aarch64-apple-ios -p scion-remote --bin scion-remote
done
step $S check --strict --require-tools
step $S verify --summary
# Added 2026-12-30: every screen both reference apps declare. No gate had opened them, and eleven screens had faults.
# `--all-screens`: without it an app that declares no screen passes on its first one alone.
step $S verify --dir examples/scion-finance --all-screens --summary
step $S verify --dir examples/scion-travel --all-screens --summary
step $S verify --dir examples/store-paywall --all-screens --summary
step $S verify --dir examples/scion-gallery --summary
# Added 2026-12-31, when both came to nothing for the first time: each screen in UIKit on this Mac, in eleven looks.
for app in finance travel; do step $S verify --native --dir examples/scion-$app --out "${TMPDIR:-/tmp}/scion-gate-$app" --summary; done
# Added 2027-01-01. The four audits above are named by hand, and a hand-written list drifts from what exists: an
# independent reading found that ten of eighteen packages were audited by nothing and that the gate said so nowhere,
# so "everything passed" meant "the ones we listed passed". Deriving the list of what to AUDIT needs dependency facts
# this script cannot get right -- two greps had `scion-gallery` and `store-paywall` as not depending on scion, which the
# four audits above disprove. So it derives the cheaper and reliable half instead: every package under examples/ and
# apps/ that the audits above do not name is printed here, by name. A new app is then audited or named, never silently
# neither. This prints and does not fail: a package may legitimately be a fixture, a probe or a wasm guest, and only a
# person can say which. The three kinds one falls into -- a fixture with nothing to audit, an app the audit cannot reach,
# and an app audited under another name -- are worked out by hand, not here.
# `audited=` below is itself a second hand-written list. Somebody who adds an audit above and forgets it makes this step
# say NOT AUDITED of something that was audited, which is the harmless direction: it over-reports rather than under-.
step bash -c '
  # hello-lippie is the reference app and is audited by the bare `verify --summary` above, without --dir.
  audited="scion-finance scion-travel store-paywall scion-gallery hello-lippie"
  echo "audited by this gate: $audited"
  for d in examples/*/ apps/*/; do
    [ -f "$d/Cargo.toml" ] || continue
    n=$(basename "$d")
    case " $audited " in *" $n "*) continue;; esac
    echo "NOT AUDITED: $n"
  done'
step $S sdk verify
step $S knowledge validate
step $S docs --write
step git status --short
step test -z "$(git status --porcelain)"
df -k / | tail -1; [ -n "$only" ] || du -sk target ~/.cargo/targets 2>/dev/null
[ $ran = 0 ] && { echo "full-gate: FAILED, there is no part $only"; exit 2; }
[ $rc = 0 ] && echo "full-gate: ${only:+part $only }passed" || echo "full-gate: ${only:+part $only }FAILED, $failed step(s); look for '=== exit' lines that are not 0"
exit $rc
