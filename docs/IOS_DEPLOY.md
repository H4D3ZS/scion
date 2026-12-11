# Pure-Rust Cross-Platform iOS Deployment (`scion-ios-deploy`)

Scion ships `crates/scion-ios-deploy`, a pure-Rust iOS developer signing, device discovery, installation, launch, and log-streaming layer powered by [`apple-codesign`](https://crates.io/crates/apple-codesign) and [`idevice`](https://crates.io/crates/idevice).

It deploys directly to physical iOS hardware from **macOS, Linux, and Windows** without Xcode, `xcrun devicectl`, or macOS Keychain lockouts.

## Scope & Security Boundaries

`scion-ios-deploy` is strictly scoped to **official Apple Developer signing** (`.p12` certificate + `.mobileprovision` provisioning profile issued through Apple Developer):

- No tweak injection or binary patching beyond official `Info.plist` / code-signature sealing.
- No private Apple ID / anisette / sideloading authentication endpoints.
- No FairPlay, DRM, or App Store decryption tooling.
- When `--release` is set, signing enforces Scion's **App Store Guideline 2.5.2** check before signing and rejects any binary linking `wasmi`, `_dlopen`, `_dlsym`, or `NSBundle` dynamic loading.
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
- **Linux:** Install and start `usbmuxd` (`sudo systemctl start usbmuxd`).
- **Windows:** Install the Apple Devices app or iTunes USB driver so Apple Mobile Device Service exposes `usbmuxd` on `127.0.0.1:27015`.

## Phonycode & Virtual iOS (`vphone`)

Scion combines a **unified `IosTargetProvider` discovery layer** (`UsbmuxdProvider` + `XcodeSimProvider` + `VPhoneProvider`) with **Phonycode**, an Xcode-free `aarch64-apple-ios` cross-compilation driver built around `clang`, `lld`/`rust-lld`, and a user-supplied `iPhoneOS.sdk`.

### External Runtime & Compliance Boundaries

- **Bring your own SDK & runtime:** Scion NEVER bundles or downloads Apple SDKs, IPSWs, firmware, ROMs, QEMU forks, FairPlay/DRM decryptors, or private Apple ID sideloading endpoints. Both `iPhoneOS.sdk` and `vphone` (`vphone-windows` / `vphone-linux` / `vphone-cli`) are user-supplied external tools (analogous to `ANDROID_HOME`).
- **Strict `--release` guardrail:** Production `--release` builds ALWAYS require an official Apple Developer `.p12` + `.mobileprovision` and enforce App Store Guideline 2.5.2 (rejecting any binary linked with `wasmi` or dynamic code loaders). Ad-hoc signing and `vphone` guest-signed `.ipa` installs are strictly restricted to non-release dev builds — `--release` deploys targeting `vphone` are rejected.
- **Benchmark caveat:** `vphone` runs under QEMU TCG emulation and is intended for **functional testing, UI layout checks, and foldable (`iPhone Duo`) iteration** — never for frame-pacing or GPU/CPU performance benchmarks. Always run `benchmarks/compare/run_device.sh` on physical iOS hardware for frame-time measurements.

### 1. Import an External `iPhoneOS.sdk` (Windows / Linux / macOS)

```sh
# Validate and register an external iPhoneOS.sdk (stores only the path in ~/.scion/sdks.toml;
# never copies Apple SDK files into any project repo)
scion sdk import-ios /path/to/iPhoneOS18.2.sdk

# Inspect SDK, aarch64-apple-ios rustup target, clang, and lld readiness
scion sdk ios-status
scion phonycode doctor --json
```

If anything is missing on Windows or Linux, `scion phonycode doctor` prints exact fix steps (e.g. `rustup target add aarch64-apple-ios`, installing LLVM `clang`/`lld`).

### 2. Unified iOS Target Discovery (`usb`, `wifi`, `sim`, `vphone`)

```sh
# Lists physical devices, macOS Simulators (when on macOS), and running vphone VMs
scion devices --ios
scion devices --ios --json
scion phonycode devices --json
```

All `scion run --ios`, `scion deploy --ios`, and `scion phonycode` commands accept `--target <id|name|kind>` where `kind` is `usb`, `wifi`, `sim`, or `vphone`.

### 3. Cross-Compile, Run, Screenshot & Stream Logs

```sh
# Cross-compile a dev .app + ad-hoc signed .ipa without Xcode (auto-injects SDKROOT,
# IPHONEOS_DEPLOYMENT_TARGET >= 16.0, clang/lld linker shim, and minimal xcrun shim)
scion phonycode build --package hello-lippie --out /tmp/hello-lippie.ipa

# Build, ad-hoc sign, install, launch, and stream logs on a running vphone VM
scion phonycode run --package hello-lippie --target vphone --logs
# Equivalent unified CLI form:
scion run --ios --target vphone --package hello-lippie --phonycode --logs

# Capture a screenshot from a running vphone VM or Simulator
scion phonycode screenshot --target vphone --out /tmp/vphone.png

# Production release build (requires official .p12 + .mobileprovision, enforces 2.5.2)
scion phonycode build --package hello-lippie --release \
  --p12 "$SCION_IOS_P12" --profile "$SCION_IOS_PROFILE" --out /tmp/hello-lippie-release.ipa
```

### `vphone` & Phonycode Environment Variables

| Variable | Purpose |
| --- | --- |
| `SCION_VPHONE_ADDR` | TCP `host:port` of `vphoned` (Windows `vphone-windows` or SSH-forwarded VM, e.g. `127.0.0.1:1339`). |
| `SCION_VPHONE_CID` | Guest `AF_VSOCK` CID on Linux `vphone-linux` (default `3`, port `1339`). |
| `SCION_VPHONE_HOME` | External `vphone` checkout/runtime directory (auto-reads `runtime.json`/`vphone.json` or `vphoned.py` CLI bridge). |
| `SCION_VPHONE_CLIENT` | Explicit path to an external `vphoned.py` adapter script when upstream socket framing differs. |
| `SCION_VPHONE_LAUNCH_TIMEOUT_SECS` | Launch timeout in seconds (default `60` to accommodate QEMU TCG cold starts). |
| `SCION_VPHONE_SSH` | Optional `user@host:port` SSH fallback for tailing guest logs. |
| `SCION_IOS_PHONYCODE` | Set to `1` to force Phonycode `clang`/`lld` build mode on macOS (automatic on Linux/Windows). |
| `SCION_SDKS_CONFIG` | Override path for Scion's external SDK registry (default `~/.scion/sdks.toml`). |

### MCP Tools for Coding Agents

`scion mcp` exposes three iOS tools for agents (Claude Code, Cursor, Codex, etc.):

- `scion_ios_devices` (read-only): returns aggregated `usb` / `wifi` / `sim` / `vphone` targets and provider diagnostics.
- `scion_ios_doctor` (read-only): returns Phonycode toolchain readiness (`iPhoneOS.sdk`, `aarch64-apple-ios`, `clang`, `lld`) and provider statuses.
- `scion_ios_deploy`: builds/signs/installs/launches an iOS app. Refused under `--read-only`; all file paths (`app_path`, `p12_path`, `profile_path`, `out_ipa`) are strictly workspace-relative and symlink-confined; raw `p12_password` arguments are forbidden (must come from `SCION_IOS_P12_PASSWORD`).
