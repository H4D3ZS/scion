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
