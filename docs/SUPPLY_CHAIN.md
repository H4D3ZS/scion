# What a command loads, and what holds it

**The promise.** What Scion fetches for a build is held to a checksum that somebody has committed to a repository: crates, Swift packages,
Maven libraries, Gradle and its plugins, the Android platforms and build tools. The first table says how. **What you install yourself is not
held:** Rust, the NDK, Xcode, the JDK, and Scion itself while an app takes it from a folder. The second table names it.

**It does not cover a stranger's pull request.** Whoever may change the files of an app can have a build run their code: that is what a build
script is. A third independent reading, on 31 December 2026, found ways that are easy to miss in a diff, and they are being closed: a
`rust-toolchain.toml` that names a toolchain in the repository, `paths` or another source in `.cargo/config.toml`, an alias for `cargo audit`,
a committed `target/` or `.scion/ios/`. Until then read these like code. And make releases with an account that never built such a request.

"The app" is your repository. A test reads both tables and the code (`crates/scion-cli/tests/supply_chain.rs`): a download that
is in one and not in the other fails it, and so does a Cargo that could change a lockfile.

## Held

| What | Who loads it | Held to | Committed in | In the code |
|---|---|---|---|---|
| Crates | Cargo, in every build, check and audit of an app | the SHA-256 of each in `Cargo.lock`; every build passes `--locked`, and only `scion lock` and what adds a crate for you change the file | the app | `crates/scion-cli/src/lockfile.rs` cargo |
| Crates that a feature on the command line brings (`scion/hot-reload`) | Cargo | the same: Scion compares them with `Cargo.lock` before it builds, because Cargo does not | the app | `crates/scion-cli/src/lockfile.rs` cargo |
| Swift packages, and what they pull in | Xcode | one commit each in `Package.resolved` | the app | `crates/scion-cli/src/xcode/packages.rs` xcodebuild |
| Maven libraries, and what they pull in | Gradle | the SHA-256 of every file in `verification-metadata.xml` | the app | `crates/scion-cli/src/gradle.rs` gradle |
| The Android Gradle plugin, Kotlin, `aapt2` | Gradle | the SHA-256 of 549 files, for macOS, Linux and Windows | `crates/scion-cli/bundled/android-gradle/toolchain.sha256` | `crates/scion-cli/src/gradle.rs` gradle |
| Gradle | its wrapper, once | the SHA-256 of the archive, and of the 639 files in it at every start | `crates/scion-cli/src/gradle.rs` | `crates/scion-cli/src/gradle.rs` gradle |
| Android platforms and build tools | you, with `sdkmanager` or Android Studio; `scripts/setup/bootstrap.sh` | a SHA-256 over every file, compared before anything of it is used and again when a file changes. Gradle may load none | `crates/scion-cli/bundled/android-sdk/packages.sha256` | `scripts/setup/bootstrap.sh` sdkmanager |
| A plugin's pinned `.aar` or `.xcframework` | you | the SHA-256 beside its address, at every use | the plugin's `scion-plugin.toml` | |
| `bundletool` | you, with the command that `scion doctor` prints | the SHA-256 of the archive | `crates/scion-cli/src/bundletool.rs` | `crates/scion-cli/src/bundletool.rs` curl |
| The image of `scion ship --cloud` | Tart | its digest, which you name; the `scion` in it is not used, yours is | your command | `crates/scion-cli/src/ship.rs` tart |
| The patch that `scion ota publish` compares with | `curl` | your Ed25519 key in `scion.toml` | the app | `crates/scion-cli/src/ota.rs` curl |
| `rustup-init`, the JDK | `scripts/setup/bootstrap.sh` | SHA-256 | `scripts/setup/versions.env` | `scripts/setup/bootstrap.sh` curl |
| The vendors' libraries that the tests of `play-billing`, `fcm` and `revenuecat` compile against | `curl`, in tests that are run by name | the SHA-256 of each archive | the test | `plugins/play-billing/tests/jvm.rs` curl, `plugins/fcm/tests/jvm.rs` curl, `plugins/revenuecat/tests/compiles.rs` curl |
| The actions of this repository's CI, and the website's packages | GitHub, npm | one commit each; the SHA-512 of each package in `website/package-lock.json` | `.github/`, `website/` | `.github/workflows/website.yml` npm |

## Not held

These are checked by whoever publishes them, against data from the same place, or not at all.

| What | Who loads it | What checks it | Where it ends up | In the code |
|---|---|---|---|---|
| Rust itself | you, with `rustup`; `bootstrap.sh`, and CI | rustup, against the manifest on static.rust-lang.org | in every app | `scripts/setup/bootstrap.sh` rustup, `.github/actions/scion-toolchain/action.yml` rustup, `.github/actions/scion-toolchain/action.yml` curl |
| The Android NDK | you, with `sdkmanager`; `bootstrap.sh` | `sdkmanager`, against a SHA-1 in Google's index. Any installed version is taken | its linker, compiler and C library, in every Android app | `scripts/setup/bootstrap.sh` sdkmanager |
| Xcode and its SDKs | you | Apple's signature | in every iOS app | |
| `sdkmanager` itself | `bootstrap.sh` | the SHA-1 in Google's index, recorded in `scripts/setup/versions.env` | nowhere: it installs what is compared afterwards | `scripts/setup/bootstrap.sh` curl |
| `adb`, the emulator and its image | you, with `sdkmanager`; `bootstrap.sh` | the same SHA-1 | nowhere: they talk to a device | `scripts/setup/bootstrap.sh` sdkmanager |
| The JDK, on Linux or when you install your own | you | your package manager | it compiles Java adapters and signs Android apps | |
| `cargo-audit`, `cargo-deny` | `bootstrap.sh`, CI | the version, and crates.io's index | nowhere: they read `Cargo.lock` | `scripts/setup/bootstrap.sh` cargo-install, `.github/workflows/dependencies.yml` cargo-install |
| Advisories against crates | `cargo audit` | nothing | nowhere: a missing one is a missing warning | `crates/scion-cli/src/ship.rs` cargo-audit |
| What is only compared or described | `scripts/android-gradle-list.py`, `scripts/android-sdk-packages.py`, `scripts/check-codesign-upstream.py`; `scion plugin lock` asks for the date of a library | they are the comparison | nowhere | `crates/scion-cli/src/gradle.rs` curl, `scripts/android-gradle-list.py` python, `scripts/android-sdk-packages.py` python, `scripts/check-codesign-upstream.py` python |
| The drawings of the icon set, once for each version | `scripts/gen-symbols.py` | a fixed version; what comes of them is committed and read | in every app, from the committed file | `scripts/gen-symbols.py` python |

## What it does not say

- **The first time is trust.** A checksum says that a file is the one that somebody looked at. `scion lock` and `scion plugin lock`
  show what comes in; whether it should is for whoever commits it.
- **A crate can load by itself.** Cargo runs the build script of every crate in `Cargo.lock`, and a build script can open a
  connection. The same is true of a Swift package with a build plugin.
- **Your own computer is yours.** `~/.cargo/config.toml` can wrap the compiler, and `PATH` decides which `cargo` runs. Scion's
  Gradle has its own home, `~/.scion/cache/gradle`, so the scripts and properties in `~/.gradle` are not read; of the proxy
  there, only its address is.
- An app loads what you write into it when it runs. That is not a build.

## When something is refused

| It says | Do |
|---|---|
| `Cargo.lock does not have what a Cargo.toml … asks for` | `scion lock` in the app, look at the lines with `+`, commit both files |
| `… is not in the Android SDK` | the `sdkmanager` command it prints |
| `… is not what Google released` | remove that directory and install the package again |
| `Dependency verification failed`, `… has two checksums` | `scion plugin lock`, and look at what changes |
| `… is another commit than the one that is locked` | ask the author of the package before you lock it again |
