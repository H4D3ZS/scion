# Setting up a Mac for Scion

From a freshly installed Mac to a checkout that builds, passes its checks and ships a package. The versions are the ones
this commit was accepted with, in [`scripts/setup/versions.env`](../scripts/setup/versions.env).

You need a Mac with Apple silicon, about 60 GB free, and an hour of which most is waiting. Eight gigabytes of memory are
enough; the gate then runs four compiler jobs at a time, one for each two gigabytes.

## 1. Two things only you can do

1. **Apple's command-line tools:** `xcode-select --install`, and accept the dialog.
2. **Xcode 26 or newer**, for iOS only: from the App Store or developer.apple.com. Open it once. Then

   ```sh
   sudo xcode-select -s /Applications/Xcode.app
   sudo xcodebuild -license accept
   sudo xcodebuild -runFirstLaunch
   ```

   Apple's SDK may not be redistributed, so no script here downloads it. Without Xcode everything but iOS works. A
   Simulator runtime is needed only to run an app in the Simulator, and to archive an app for the store Xcode also asks
   for the iOS platform (Settings, Components).

## 2. The checkout

```sh
git clone --branch feat/scion-stability-04 https://github.com/H4D3ZS/scion.git
cd scion
```

The repository names its objects by SHA-256. Apple's git reads that; one older than 2.42 may not.

## 3. Everything else

```sh
scripts/setup/bootstrap.sh --check     # looks, installs nothing
scripts/setup/bootstrap.sh             # installs what is missing; safe to run again
```

| Part | What | From |
| --- | --- | --- |
| `rust` | rustup, the pinned toolchain with clippy, four targets. The toolchain becomes rustup's default | rust-lang.org; rustup is checked against a SHA-256 in `versions.env`, and checks the rest itself |
| `cargo-tools` | `cargo-deny`, `cargo-audit` | crates.io, built with their own lockfiles |
| `jdk` | Eclipse Temurin 21, about 200 MB | GitHub, checked against a SHA-256 in `versions.env` |
| `android` | command-line tools, platform tools, two platforms, build-tools, the NDK, about 5 GB | Google, after you accept its licences; the first are checked against a SHA-1 in `versions.env` and fetch the rest. The platforms and the build tools are then compared, file by file, with `packages.sha256`, and removed if they differ ([SUPPLY_CHAIN.md](SUPPLY_CHAIN.md)) |
| `cli` | the `scion` command | this checkout |
| `gate` | the state directory and the storage guard of the acceptance gate | this checkout |

`--only jdk,android` does those parts alone. `--accept-android-licenses` says that you have read and accept Google's
licences; without it `sdkmanager` shows them and waits. `--emulator` adds Google's emulator, one system image and the
virtual device the acceptance runs use, about 5 GB more.

A download whose checksum is not the recorded one is deleted unopened, and the part ends as *failed*. What is there
already stays, also in another version than the accepted one, which the script then names.

It asks for no password, uses no sudo, does not edit your shell profile and touches no certificate, key or account. For a
new terminal put the line it prints at its end into your profile.

## 4. See that it works

```sh
scion doctor                           # what is there, what is missing, and the command that fixes it
scripts/setup/acceptance.py            # does a developer's work, measures it, says what did not run
scripts/setup/acceptance.py --gate     # the whole acceptance gate too, half an hour or more
```

[`FRESH_MACHINE_ACCEPTANCE.md`](FRESH_MACHINE_ACCEPTANCE.md) is the checklist behind the second command.

## What finds what

Nothing here needs a path of a particular machine. `scripts/gate/env.sh` looks for the tools, the gate and the packaging
scripts use it, and `scion` looks in the same places.

| Variable | When you need it |
| --- | --- |
| `ANDROID_HOME` | the SDK is neither in `~/Library/Android/sdk` nor in `~/Android/Sdk` |
| `SCION_JAVA_HOME` | the JDK 21 to use, if the one that is found is not the one you want. A JDK is taken only when it can make a key: some start and then never finish |
| `SCION_GATE_HOME` | the lock, logs and rounds of the gate, `~/.scion-gate` by default |
| `SCION_GATE_JOBS` | compiler jobs at a time; by default one for each two gigabytes of memory |
| `CARGO_TARGET_DIR` | your own choice of a target directory. The gate ignores it |

**Compilers.** Native code is compiled by Apple's clang from the command-line tools, and for Android by the clang in the
NDK. Wasm is linked by the `rust-lld` that comes with the toolchain. No LLVM has to be installed beside them.

## The reference apps

```sh
cargo test -p scion-finance -p scion-travel                         # their tests, headless
cargo run -p scion-cli --bin scion -- verify --dir examples/scion-finance
cargo run -p scion-cli --bin scion -- dev --platform android --package scion-finance    # on the attached device
scripts/package-android-apk.sh scion-finance scion_finance          # a package to install by hand
```

## Build files

- **Upstream Cargo is what this repository is accepted with on a fresh machine,** and what CI uses. Build files are in
  `target/` of each checkout.
- **The Cargo fork is optional** (`huacnlee/cargo`). It keeps build units in `~/.cargo/targets`, shared by all checkouts,
  which saves much disk with several worktrees. Two things come with it: it deletes build files of other projects unless
  `~/.cargo/config.toml` has

  ```toml
  [build.gc]
  enabled = false
  ```

  and it replaces itself with its newest release about once a day unless `CARGO_FORK_AUTO_UPDATE=0` is set. More in
  [`BUILD_TOOLCHAIN.md`](BUILD_TOOLCHAIN.md).
- **Storage guard.** Builds that go through `scripts/gate/run.sh` do not start with less than 15 GB free and stop at 10.
  `scripts/gate/reclaim.sh` frees what Cargo makes again; `scion storage inspect` shows what is there.
- **One build at a time.** `scripts/gate/run.sh` holds a lock for the whole machine. `scion` commands that write build
  files hold one of their own (`scion build-lock`).

## Devices

`scion devices` lists phones, simulators and emulators. An iPhone needs Developer Mode and a signed app
([`IOS_DEPLOY.md`](IOS_DEPLOY.md)); an Android phone needs USB debugging.

## Signing

Nothing is signed for a store until you say with what, and no script here makes, moves or stores a key.

- Keep keystores, `.p12` files and App Store Connect keys outside every checkout, readable by you alone (`chmod 600`),
  and in a backup that is encrypted.
- Passwords come from the environment (`SCION_ANDROID_KEYSTORE_PASS`, `SCION_ANDROID_KEY_PASS`,
  `SCION_IOS_P12_PASSWORD`) or from a file that the same name with `_FILE` points at. On the command line, which other
  programs can read, they are refused.
- `scion ship --stage production --dry-run` runs the checks of a store build and says which would stop it. It does not
  look at your key. The build itself does so first, and one without a key is refused with the name of the flag and the
  variable that are missing.
- Every package for a store or for testers goes through `scion ship`. `scion build`, `deploy` and `phonycode` sign for
  development and refuse a certificate for distribution.
- A credential that was ever pasted anywhere is changed where it was issued. Deleting the copy changes nothing.

## Inference, if you want it

Building, checking and shipping need no model. An app that wants one picks an engine in its code:
`RemoteOpenAiEngine::new(url, model)` answers from any server with the OpenAI chat protocol, on this machine, on another
one in your network, or a hosted one. The on-device engines were removed, and `scion ai init` says so.

The key belongs in the app's `SecureStorage`, or for a script in a file that only you can read, outside every checkout and
every backup that is not encrypted. It is never a constant in the code.
