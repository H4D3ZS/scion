# What a command loads, and what holds it

**The promise.** What Scion fetches for a build is held to a checksum or a commit that somebody has committed to a repository: crates, Swift
packages, Maven libraries, Gradle and its plugins. So are the Android platforms, the build tools and, on a Mac, the NDK, which you install. The
first table says how. **What else you install yourself is named and not held:** Rust, Xcode, a JDK of your own, the NDK on Linux and Windows, and
`scion` itself. The second table has them.

**It does not cover a stranger's pull request.** Whoever may change the files of an app can have a build run their code: that is what a build
script is. Scion refuses or names some files that change what is built *with* (below). That is a help for whoever reads the request, and no
protection from somebody who hides something: nobody can search a repository to the end. Read such files like code.

**Make releases where no such request was ever built.** What a build runs can write to the home of the account it runs in: to
`~/.cargo`, to `~/.scion/cache` with the packages that the next release takes from it, and to the checksums beside them. No check inside that
account can find this out. So give releases an account or a machine of their own, that builds nothing but what you have merged. On a CI
service that means a runner that is new for each job, and no cache shared between pull requests and releases.

"The app" is your repository. A test reads both tables and the code (`crates/scion-cli/tests/supply_chain.rs`): a download that
is in one and not in the other fails it, and so does a Cargo that could change a lockfile.

## Held

| What | Who loads it | Held to | Committed in | In the code |
|---|---|---|---|---|
| Crates | Cargo, in every build, check and audit of an app | the SHA-256 of each in `Cargo.lock`, and for a crate from a Git repository its commit; every build passes `--locked`, and only `scion lock` and what adds a crate for you change the file. What `scion dev` and `scion verify` need beside your crates has the versions of Scion's own `Cargo.lock` | the app; Scion | `crates/scion-cli/src/lockfile.rs` cargo |
| Crates that a feature on the command line brings (`scion/hot-reload`) | Cargo | the same: Scion compares them with `Cargo.lock` before `dev`, `deploy`, `web` and `bench` build, because Cargo does not. `scion knowledge` runs tests with the features you give it and does not compare | the app | `crates/scion-cli/src/lockfile.rs` cargo |
| Crates in a directory of your repository (`cargo vendor`) | nobody: they are there | your repository; `Cargo.lock` does not hold what is in them. The report names the directory, and a change in it is another package | the app | |
| Scion itself, as the app takes it | you: a checkout that the app names by its path, also in `[patch]` | a SHA-256 in `scion.lock` over its `crates/`, `plugins/`, `templates/`, `Cargo.toml` and both lock files, without what Git ignores; the commit beside it is for people. `scion ship` refuses another for a store, and so does an archive in Xcode where `scion` is in `~/.cargo/bin`; `scion dev` says it in a line; `scion lock` takes it over and shows the commits | the app | |
| Swift packages, and what they pull in | Xcode | one commit each in `Package.resolved` | the app | `crates/scion-cli/src/xcode/packages.rs` xcodebuild |
| Maven libraries, and what they pull in | Gradle | the SHA-256 of every file in `verification-metadata.xml` | the app | `crates/scion-cli/src/gradle.rs` gradle |
| The Android Gradle plugin, Kotlin, `aapt2` | Gradle | the SHA-256 of 549 files, for macOS, Linux and Windows | `crates/scion-cli/bundled/android-gradle/toolchain.sha256` | `crates/scion-cli/src/gradle.rs` gradle |
| Gradle | Scion, once | the SHA-256 of the archive before anything of it runs, and of the 639 files in it at every start | `crates/scion-cli/src/gradle.rs` | `crates/scion-cli/src/gradle.rs` gradle, `crates/scion-cli/src/gradle.rs` curl |
| Android platforms and build tools, and on a Mac the compilers and the C library of the NDK | you, with `sdkmanager` or Android Studio; `scripts/setup/bootstrap.sh` | a SHA-256 over every file but the `package.xml` that `sdkmanager` adds, compared before anything of it is used and again when a file changes. `scion` uses one version of each, whatever else is installed. Gradle may load none | `crates/scion-cli/bundled/android-sdk/packages.sha256` | `scripts/setup/bootstrap.sh` sdkmanager |
| A plugin's pinned `.aar` or `.xcframework` | you | the SHA-256 beside its address, at every use | the plugin's `scion-plugin.toml` | |
| An `.xcframework` in `[ios] xcframeworks` | you | the SHA-256 of its files, behind its path | the app's `scion.toml` | |
| `bundletool` | you, with the command that `scion doctor` prints | the SHA-256 of the archive. `BUNDLETOOL_JAR` can name another for a test build, which says so; a build for a store refuses it | `crates/scion-cli/src/bundletool.rs` | `crates/scion-cli/src/bundletool.rs` curl |
| The image of `scion ship --cloud` | Tart | its digest, which you name; the `scion` in it is not used, yours is | your command | `crates/scion-cli/src/ship.rs` tart |
| `rustup-init`, the JDK | `scripts/setup/bootstrap.sh` | SHA-256 | `scripts/setup/versions.env` | `scripts/setup/bootstrap.sh` curl |
| The vendors' libraries that the tests of `play-billing`, `fcm`, `revenuecat` and `material-expressive` compile against | `curl`, in tests that are run by name | the SHA-256 of each archive | the test | `plugins/play-billing/tests/jvm.rs` curl, `plugins/fcm/tests/jvm.rs` curl, `plugins/revenuecat/tests/compiles.rs` curl, `plugins/material-expressive/tests/jvm.rs` curl |
| The actions of this repository's CI, and the website's packages | GitHub, npm | one commit each; the SHA-512 of each package in `website/package-lock.json` | `.github/`, `website/` | `.github/workflows/website.yml` npm |

## Not held

These are checked by whoever publishes them, against data from the same place, or not at all.

| What | Who loads it | What checks it | Where it ends up | In the code |
|---|---|---|---|---|
| Rust itself | you, with `rustup`; `bootstrap.sh`, and CI | rustup, against the manifest on static.rust-lang.org. For the releases in `crates/scion-cli/bundled/rust/releases.sha256` Scion compares the checksums that rustup noted when it installed with those, in every `scion ship` but `--stage dev`; the installed files it does not read. The report has the version, and says when a release is not on that list. It asks `rustc`: a `cargo` that rustup did not install is not compared. The script that installs rustup in CI is checked by nothing | in every app | `scripts/setup/bootstrap.sh` rustup, `.github/actions/scion-toolchain/action.yml` rustup, `.github/actions/scion-toolchain/action.yml` curl |
| The `scion` program | you, from a checkout with `cargo install` | nothing: a program cannot vouch for itself. Build it from the commit that `scion.lock` names | it makes every app; the framework in the app is held above | |
| The Android NDK on Linux and Windows | you, with `sdkmanager` | `sdkmanager`, against a SHA-1 in Google's index. `scion` takes only the version that it names. `scripts/package-android-apk.sh`, which makes test packages of this repository, takes the newest there is, on a Mac too | its linker, compiler and C library, in every Android app | |
| Xcode and its SDKs | you | Apple's signature | in every iOS app | |
| `sdkmanager` itself | `bootstrap.sh` | the SHA-1 in Google's index, recorded in `scripts/setup/versions.env` | nowhere: it installs what is compared afterwards | `scripts/setup/bootstrap.sh` curl |
| Tart | you | whoever you have it from | it runs the machine that `scion ship --cloud` builds in | |
| `adb`, the emulator and its image | you, with `sdkmanager`; `bootstrap.sh` | the same SHA-1 | nowhere: they talk to a device | `scripts/setup/bootstrap.sh` sdkmanager |
| The JDK, on Linux or when you install your own | you | your package manager | it compiles Java adapters and signs Android apps | |
| `cargo-audit`, `cargo-deny` | `bootstrap.sh`, CI | the version, and crates.io's index | nowhere: they read `Cargo.lock` | `scripts/setup/bootstrap.sh` cargo-install, `.github/workflows/dependencies.yml` cargo-install |
| The version of the patch that is on a channel | `scion ota publish` | nothing: it is compared with that of the new one, and its signature is not looked at. A wrong one can only stop you | nowhere | `crates/scion-cli/src/ota.rs` curl |
| Node, for the website | GitHub's action | its major version | nowhere: it builds the website | |
| Advisories against crates | `cargo audit` | nothing | nowhere: a missing one is a missing warning | `crates/scion-cli/src/ship.rs` cargo-audit |
| What is only compared or described | `scripts/android-gradle-list.py`, `scripts/android-sdk-packages.py`, `scripts/rust-release.py`, `scripts/check-codesign-upstream.py`; `scion lock` asks who published a crate and when, `scion plugin lock` when a library came out | they are the comparison | nowhere | `crates/scion-cli/src/lockfile.rs` curl, `scripts/android-gradle-list.py` python, `scripts/android-sdk-packages.py` python, `scripts/rust-release.py` python, `scripts/check-codesign-upstream.py` python |
| The drawings of the icon set, once for each version | `scripts/gen-symbols.py` | a fixed version; what comes of them is committed and read | in every app, from the committed file | `scripts/gen-symbols.py` python |

## Files of the app that decide what it is built with

Every `scion` command looks at these once, when it starts and before the first Cargo, because one of them can name the Cargo. What changes while
`scion dev` or `scion mcp` runs is not looked at again. The build phase of a project from `scion open ios` looks too, where `scion` is in
`~/.cargo/bin`.

| File | |
|---|---|
| `rust-toolchain.toml` with a `path` | refused. A `channel` is named in the output and in the report |
| `.cargo/config.toml` with `paths` or `include`, or with another source than a directory of the repository | refused. Your own, in `~/.cargo`, is yours |
| a `target/`, the directory that `target-dir` or `build-dir` names, or `.scion/ios/` that is in Git | refused: Cargo and Xcode would take it for their own work |
| `.cargo/config.toml` with another compiler, linker, wrapper or runner, with `rustflags`, or with a variable in `[env]` | named by the commands that build. Nothing looks at the program, and nothing else in that file is named |
| an alias in `.cargo/config.toml` | has no effect on the audit of `scion ship`, which starts `cargo-audit` itself |
| a source that includes a file from outside its iOS adapter | refused when `scion` compiles it and in `scion ship`, by the list that the compiler writes of what it read. Xcode's window does not look: neither Run nor Archive |

## What it does not say

- **The first time is trust.** A checksum says that a file is the one that somebody looked at. For up to 25 new crates
  `scion lock` asks crates.io who published each and when, and says whether it runs code while it is built; of more it shows the names.
  `scion plugin lock` shows Swift packages with their commits, and Maven libraries with their publisher and date. Whether they should
  come in is for whoever commits them.
- **A crate can load by itself.** Cargo runs the build script of every crate in `Cargo.lock`, and a build script can open a
  connection. The same is true of a Swift package with a build plugin.
- **Your own computer is yours.** `~/.cargo/config.toml` can wrap the compiler, and `PATH` decides which `cargo` runs. Scion's
  Gradle has its own home, `~/.scion/cache/gradle`, so the scripts and properties in `~/.gradle` are not read; of the proxy
  there, only its address is, and what goes past it.
- An app loads what you write into it when it runs. That is not a build.

## When something is refused

| It says | Do |
|---|---|
| `Cargo.lock does not have what a Cargo.toml … asks for` | `scion lock` in the app, look at the lines with `+`, commit both files |
| `… is not in the Android SDK` | the `sdkmanager` command it prints |
| `… is not what Google released` | remove that directory and install the package again |
| `Scion is not at …` | put a checkout of Scion there, or change the path in the file that it names |
| `the framework at … is …, and scion.lock names …` | `scion lock` in the app, look at the commits it lists, commit `scion.lock`. Or check out the one that it names |
| `scion.lock does not say which framework …` | `scion lock` in the app, and commit `scion.lock` |
| `the installed Rust … is not the release` | the two `rustup` commands it prints |
| `… names a toolchain by its path` | write `channel = "1.98.1"` instead |
| ``… has `paths` …``, `… has crates from …` | `[patch]` in `Cargo.toml`, or `cargo vendor` into the repository |
| `… is in Git, and a build would take it for its own work` | the `git rm` it prints |
| `[ios] xcframeworks has … without a checksum` | the line it prints, if that is the framework you mean |
| `Dependency verification failed`, `… has two checksums` | `scion plugin lock`, and look at what changes |
| `… is another commit than the one that is locked` | ask the author of the package before you lock it again |
