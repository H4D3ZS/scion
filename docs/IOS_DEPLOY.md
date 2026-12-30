# Pure-Rust Cross-Platform iOS Deployment (`scion-ios-deploy`)

Scion ships `crates/scion-ios-deploy`, a pure-Rust iOS developer signing, device discovery, installation, launch, and log-streaming layer powered by `crates/scion-codesign` (the signing part of [`apple-codesign`](https://crates.io/crates/apple-codesign)) and [`idevice`](https://crates.io/crates/idevice).

It is written to deploy directly to physical iOS hardware from **macOS** without Xcode, `xcrun devicectl`, or macOS Keychain lockouts. **No run of `scion-ios-deploy` itself on a phone is on record** (W22 audit, 2026-12-29); the deployments on record used Apple's `devicectl`. Until one is recorded, treat this crate's device path as *not executed*. The code compiles for Linux and Windows hosts, but **no deployment from either is on record** (W21 audit, 2026-12-29), and Apple's Xcode and SDK agreement bars installing or using Apple's SDK on a non-Apple computer — so a Linux or Windows host can at most install an `.ipa` that a Mac built and signed. Treat "works from Linux/Windows" as *not executed*, not as supported.

## Scope & Security Boundaries

`scion-ios-deploy` is strictly scoped to **official Apple Developer signing** (`.p12` certificate + `.mobileprovision` provisioning profile issued through Apple Developer):

- No tweak injection or binary patching beyond official `Info.plist` / code-signature sealing.
- No private Apple ID / anisette / sideloading authentication endpoints.
- No FairPlay, DRM, or App Store decryption tooling.
- When `--release` is set, every Mach-O file in the app is checked for the [forbidden patterns](#release-binary-policy-scion016) before anything is signed or installed, whatever the signing policy, and also when `--app` is a ready-made `.app` or `.ipa`.
- Never commit `.p12` files, passwords, `.mobileprovision` files, or device pairing records to git. Supply passwords via `SCION_IOS_P12_PASSWORD`.

## Commands

```sh
# 1. List connected physical iOS devices (no Xcode / devicectl required)
scion devices --ios
scion devices --ios --json

# 2. Sign, install, launch, and stream live logs purely in Rust
export SCION_IOS_P12=/path/to/developer.p12
export SCION_IOS_P12_PASSWORD='...'
export SCION_IOS_PROFILE=/path/to/dev.mobileprovision

scion deploy --ios --package hello-lippie --launch --logs

# Or deploy an existing .app bundle / override bundle ID for a dev/benchmark profile
scion deploy --ios \
  --app /path/to/MyApp.app \
  --p12 "$SCION_IOS_P12" \
  --profile "$SCION_IOS_PROFILE" \
  --bundle-id com.example.myapp \
  --udid <DEVICE_UDID> \
  --release --launch --logs

# 3. `scion run --ios --device` automatically uses pure-Rust signing when
#    --p12 or SCION_IOS_P12 is set, falling back to `xcrun devicectl` on macOS.
scion run --ios --device --package hello-lippie --logs
```

### Benchmark Runs Without macOS Keychain Lockouts

`benchmarks/compare/run_device.sh` automatically switches to `scion deploy --ios` when `SCION_IOS_P12` and `SCION_IOS_P12_PASSWORD` are set, avoiding macOS temporary keychain auto-locks during multi-run benchmarks:

```sh
SCION_IOS_P12=/path/to/dev.p12 \
SCION_IOS_P12_PASSWORD='...' \
SCION_BENCH_PROFILE=/path/to/dev.mobileprovision \
FLUTTER=~/Dev_Tools/flutter/bin/flutter \
benchmarks/compare/run_device.sh 10
```

## Host & Device Prerequisites

- **iOS device:** Connected over USB, unlocked, trusted, with **Developer Mode** enabled (`Settings → Privacy & Security → Developer Mode`). On iOS 17+, launching apps via CoreDevice (`com.apple.coredevice.appservice` / DVT) requires the Personalized Developer Disk Image (DDI) to be mounted on the device.
- **macOS:** Built-in `/var/run/usbmuxd` works out of the box (no Xcode or Keychain unlock required for `.p12` signing).
- **Linux and Windows:** an iOS app is linked and signed on a Mac only; elsewhere those steps answer `blocked` (see [what is blocked](#what-is-blocked-on-purpose)). Installing an `.ipa` that a Mac signed (`--no-sign`) is written for these hosts through `usbmuxd` (Linux: `sudo systemctl start usbmuxd`; Windows: the Apple Devices app or iTunes USB driver, `127.0.0.1:27015`), but no run of it is on record yet.

## Release Binary Policy (SCION016)

A release build may not contain an interpreter, load code at run time, or carry Scion's debugging
server. The rule is checked on the binaries themselves, on both platforms.

| Path | What is inspected |
| --- | --- |
| `scion ship` (iOS) | every Mach-O file in the finished `.ipa`, frameworks and extensions included |
| `scion ship` (Android) | every ELF library and dex file in the finished `.apk` or `.aab`, wherever it is |
| `scion ship --cloud` | the `.ipa` the VM returned, on the host |
| `scion build --release` | the iOS executable, and each Android library |
| `scion deploy --release`, `scion phonycode build --release` | every Mach-O file in the `.app` or `.ipa` |
| `scion check --strict`, `scion verify` | the project's iOS release binaries, in `target/` and in cargo's shared cache |

`--cloud` builds iOS only. It refuses `--upload`, `--export-archive`, `--out-dir` and signing files
(`--p12`, `--cert`, `--key`, `--provisioning-profile`), and leaves the `.ipa` in `target/ship`.

- **Evidence names its binary.** Reports list the SHA-256 of every binary audited and of the package.
  `scion ship` hashes the package before and after the audit, and compares them before it
  uploads.
- **Only a build of this source counts.** `scion check --strict` skips the check, which makes the gate
  `DEGRADED` (a failure with `--require-tools`), unless the binary is what the current source builds. File
  times do not decide that. The bytes must be those of a build unit Cargo keeps, untouched since Cargo
  recorded it, and Cargo must have nothing to compile before it calls that unit up to date (it is asked with
  a compiler that refuses to work, so the check builds nothing). So a binary restored from Cargo's cache
  counts, and one copied over it does not. The binary must come from
  `cargo build --release --target aarch64-apple-ios -p <package> --bin <name>`, with any features, or from
  `scion ship` or `scion build --release`; one built with other `RUSTFLAGS` or profile overrides is not
  recognised. A project with no iOS release binary is `DEGRADED` too: nothing was audited. What the check
  finds in any other binary is still an error.
- **What cannot be inspected fails**: unreadable files, a missing or non-Mach-O main executable, a
  library that does not parse, or a cargo layout that cannot be read.

| Found | iOS | Android |
| --- | --- | --- |
| `wasmi` | error | error |
| DevTools server (`SCION_DEVTOOLS_PORT`) | error | error |
| `dlopen` (on iOS also `_dlopen_from` and `_dlopen_preflight`) | error | error in the app's own library, warning in others |
| `dlsym` | error | allowed: it loads nothing, and the Rust standard library uses it |
| bundle loading (`NSBundle`, `CFBundle`, `NSLinkModule`) | error | does not apply |
| JavaScriptCore (`_JSEvaluateScript`) | error | does not apply |
| dex class loaders | does not apply | error; a warning if a plugin brings an AAR |
| `listen`, `ServerSocket` | warning | warning |

### Interpreters

Passing SCION016 is not App Store approval, and shipping an interpreter inside the app does not by itself
make it acceptable. The stores draw the line in different places:

- **Apple.** Guideline 2.5.2 says an app may not download, install or execute code that introduces or
  changes features. The Developer Program License Agreement (section 3.3.1(B)) leaves some room for
  interpreted code, and guideline 4.7 for some kinds of software outside the binary, both with
  conditions. All of them turn on **what the interpreter runs and where that came from**, which a scan
  of the binary cannot see.
- **Google Play.** The Device and Network Abuse policy forbids downloading executable code such as dex
  or `.so` files from outside Play. It exempts code that runs in an interpreter with indirect access to
  Android APIs, as long as that code does not itself break policy.

Scion takes the strictest reading for both: **release builds contain no interpreter, even beside a bundled
guest**. The `ota` and `hot-reload` features do not compile without debug assertions, and the audit refuses
`wasmi` whatever put it there. So a staged guest (`app.wasm`) in a production app is data that nothing in
the app can run. [OTA_SECURITY.md](OTA_SECURITY.md) quotes the policies and lists the threats. Before
relaxing this, get advice on the agreements as they stand then; this is an engineering policy, not legal advice.

The only exemption is for `scion check --strict` and `scion verify` in this repository: a package that
declares itself a dev host (Scion Go) may link `wasmi`. It may not load native code, and it cannot be
shipped.

### What the audit cannot see

- It searches for names. One assembled at run time or obfuscated is missed, and so is an Objective-C
  `[bundle load]` call that names no function from the table.
- `System.load(path)` looks like the call that loads the app's own library, so dex files are not
  checked for it.
- Archives and compressed resources inside a package are reported or skipped, not opened.
- A warning about `listen` says a binary can accept connections, not that it does.
- It does not follow what a permitted vendor library downloads or runs.

## Phonycode on a Mac, and what is blocked elsewhere

**Phonycode** is an Xcode-free `aarch64-apple-ios` build driver around `clang`, `lld`/`rust-lld` and the
`iPhoneOS.sdk` of the Xcode installed on the Mac that runs it. It is one of two things in this section;
the other is a list of what Scion refuses to do, and why.

### What is blocked, on purpose

These answer **`blocked`** and exit non-zero. Nothing is compiled, linked, signed, imported, probed or
started first, and no flag, environment variable or `scion.toml` key changes the answer.

| Operation | Why |
| --- | --- |
| Linking or signing an iOS app on a computer that is not a Mac (`scion build --ios`, `scion run --ios`, `scion deploy --ios`, `scion ship --platform ios`, `scion phonycode build`/`run`, the MCP deploy tool) | Apple's Xcode and SDK agreement excludes using its SDK on a non-Apple computer. Scion does not offer that pending legal review; bringing your own SDK does not change it. |
| `scion sdk import-ios` on a computer that is not a Mac | The same agreement: registering an Apple SDK there is the first step of the workflow above. |
| Any operation on a virtual iPhone (`--target vphone`, `--target virtual`), on **every** host including a Mac | Apple's licences bar running iOS on anything but Apple hardware it shipped on. The reason code is `virtual-ios-not-authorized`. Scion does not look for a virtual device: listing targets opens no socket and starts no helper. |

What a computer that is not a Mac can do for iOS: `scion check`, `scion verify` and `cargo test` (none
needs an Apple SDK), and installing an `.ipa` that a Mac built and signed (`scion deploy --ios --no-sign
--app X.ipa`). Until a run is on record, treat that install path as *not executed* (see the top of this
page).

This is an engineer's reading of published terms, not legal advice. The audits behind it are in
`docs/evidence/framework-09/windows-ios/`.

### On a Mac: register the SDK and check readiness

```sh
# Register the iPhoneOS.sdk of this Mac's Xcode (stores only the path in ~/.scion/sdks.toml;
# never copies Apple SDK files into any project repo)
scion sdk import-ios "$(xcrun --sdk iphoneos --show-sdk-path)"

# SDK, aarch64-apple-ios rustup target, clang and lld. Each exits non-zero, with what is missing
# and how to get it, when a build could not run here
scion sdk ios-status
scion phonycode doctor --json
```

### Targets (`usb`, `wifi`, `sim`)

```sh
# Physical devices and, on macOS, Simulators. The virtual class is named and marked blocked.
scion devices --ios
scion devices --ios --json
scion phonycode devices --json
```

`scion run --ios`, `scion deploy --ios` and `scion phonycode` accept `--target <id|name|kind>` where
`kind` is `usb`, `wifi` or `sim`. Without `--target` the choice is the single USB iPhone, else the
single booted Simulator, else the single target there is; a virtual iPhone is never among them.

### Build, run, screenshot and logs (on a Mac)

```sh
# Cross-compile a dev .app + ad-hoc signed .ipa without Xcode's build system (injects SDKROOT,
# IPHONEOS_DEPLOYMENT_TARGET >= 15.0, a clang/lld linker shim and a minimal xcrun shim)
scion phonycode build --package hello-lippie --out /tmp/hello-lippie.ipa

# Build, sign, install, launch and stream logs on an iPhone or a Simulator
scion phonycode run --package hello-lippie --target usb --logs

# Capture a screenshot from a running Simulator
scion phonycode screenshot --target sim --out /tmp/sim.png

# An optimized build for your own iPhones (a development certificate and its profile, enforces 2.5.2)
scion phonycode build --package hello-lippie --release \
  --p12 "$SCION_IOS_P12" --profile "$SCION_IOS_PROFILE" --out /tmp/hello-lippie-release.ipa
```

These commands sign for development only. A certificate and a profile that sign for distribution are refused, whatever
the command, because what is distributed has to pass the checks of `scion ship` first: the audit of the dependencies,
`scion check` and `scion verify`. `scion ship --platform ios --p12 .. --provisioning-profile ..` runs them and makes the
`.ipa`; `scion deploy --ios --app <ipa> --no-sign` installs one that is for registered devices.

A ready-made `.ipa` passed to `scion phonycode build --app` answers **`unsupported`** and says what to
use instead; an operation that ends without a signature or without the archive it was asked for does
not exit 0. `--release` always requires an official Apple Developer `.p12` + `.mobileprovision`, and
physical devices always do; ad-hoc signing is for non-release Simulator builds only.

### Environment variables

| Variable | Purpose |
| --- | --- |
| `SCION_IOS_PHONYCODE` | Set to `1` to use Phonycode's `clang`/`lld` build mode on a Mac. It is never turned on by the host: off a Mac the build is blocked whatever this says. |
| `SCION_SDKS_CONFIG` | Override path for Scion's external SDK registry (default `~/.scion/sdks.toml`). |

The `SCION_VPHONE_*` variables no longer do anything.

### MCP Tools for Coding Agents

`scion mcp` exposes three iOS tools for agents (Claude Code, Cursor, Codex, etc.):

- `scion_ios_devices` (read-only): returns `usb` / `wifi` / `sim` targets and provider diagnostics, with the virtual class reported as `blocked` (`virtual-ios-not-authorized`).
- `scion_ios_doctor` (read-only): returns Phonycode toolchain readiness (`iPhoneOS.sdk`, `aarch64-apple-ios`, `clang`, `lld`) and provider statuses; `blocked` off a Mac.
- `scion_ios_deploy`: builds/signs/installs/launches an iOS app. Refused under `--read-only`; all file paths (`app_path`, `p12_path`, `profile_path`, `out_ipa`) are strictly workspace-relative and symlink-confined; raw `p12_password` arguments are forbidden (must come from `SCION_IOS_P12_PASSWORD`). A virtual target is an error, and so is any build off a Mac.
