# scion-codesign

Signs Mach-O binaries and `.app` bundles for iOS from Rust, on any host. `scion ship` and
`scion-ios-deploy` use it.

It is the signing part of [`apple-codesign`](https://github.com/indygreg/apple-platform-rs) 0.29.0 by
Gregory Szorc, with newer dependencies. Every file derived from it stays under the Mozilla Public
License 2.0 (`LICENSE`); this licence covers this crate only and does not reach the rest of Scion or
an app that is signed with it.

## Why it exists

`apple-codesign` 0.29.0 is the latest release, and its dependencies carry published advisories with
no compatible fix (`docs/DEPENDENCY_ADVISORIES.md`). Most of them belong to features Scion never
used. A cut-down copy drops those; the rest needed a few changes to move to fixed versions.

## What was removed

- the `rcodesign` command line, YubiKey and smart card support, the macOS keychain, the Windows
  certificate store
- notarization, stapling, `.dmg`, `.pkg` and `.xar` files (`zip`, `ruzstd`, `apple-xar`, `cpio`)
- remote signing over a websocket (`spake2`, `tungstenite`, `rsa` OAEP)
- reading and verifying signatures, diffs of two signatures (`serde_yaml`, `difference`)
- timestamp servers: a signature never contacts the network
- creating RSA keys
- settings and helpers with no caller left: `for_notarization` and the hardened runtime it switched on
  by itself, `UniversalBinaryBuilder`, the Mach-O builder used by upstream tests, the
  `specification` documentation module

## What was changed

- RSA keys are parsed with `pkcs1` and signed with `ring`; the `rsa` crate is gone.
- P-256 keys use `p256` 0.14. An exported P-256 key no longer repeats the curve inside the key.
- Ed25519 keys are read as a plain octet string instead of through the curve library.
- Failures in library code are errors. `scion check` (SCION017) forbids `unwrap` and `expect`; this is
  most of the difference in `apple_certificates.rs` and `error.rs`.
- `cryptographic-message-syntax` and `x509-certificate` are one release newer.

Fixes taken from upstream after 0.29.0, each with a test:

| Upstream | What it fixes |
|---|---|
| [`0c85333888`](https://github.com/indygreg/apple-platform-rs/commit/0c85333888) | entitlements in DER written as a SET can be read |
| [`f4bdc05500`](https://github.com/indygreg/apple-platform-rs/commit/f4bdc05500) | a binary with an empty signature counts as unsigned |
| [`8cd11ef62a`](https://github.com/indygreg/apple-platform-rs/commit/8cd11ef62a) | a Java `.class` file is not a universal binary |
| [#317](https://github.com/indygreg/apple-platform-rs/pull/317), open | a file that is no code, in a folder for nested code, is sealed as a file |
| [#366](https://github.com/indygreg/apple-platform-rs/pull/366), open | damaged offsets in a code directory are an error, not a crash |
| [#368](https://github.com/indygreg/apple-platform-rs/pull/368), open | the parts of a signature may be listed in any order |

## Maintenance

`UPSTREAM.toml` names the version, the archive checksum and the commit this copy starts from, and the
last upstream commit that was read. `UPSTREAM.tsv` lists every file here as identical, modified or
added, with the checksum of the original. For the full difference, unpack the archive and run
`diff -ru`; the reasons are in this file and in `git log crates/scion-codesign`.

An advisory tool cannot help: an advisory would name `apple-codesign`, which is not in our lock file.
So `scripts/check-codesign-upstream.py --online` runs every week in CI. It fails when upstream
releases a version, yanks one or changes a file of the crate. Then:

1. Read what is new. Take a fix only if it touches code that is still here, with a test.
2. Move `reviewed` and `reviewed_on` in `UPSTREAM.toml`, and record a port in the table above.
3. After any edit run `scripts/check-codesign-upstream.py --write <unpacked archive>`.

Keep the difference small: no new features, no reformatting, no renames. Offer fixes upstream.

### Going back to upstream

The copy exists because of dependencies, so it ends when they are fixed. Open pull requests upstream
do that: #382 (`zip`), #383 (`difference`), #385 (`rsa`) and #386 (`p256`). When a release has them:

1. Point the `apple-codesign` entry in the workspace `Cargo.toml` at the release. The public names
   Scion uses are the same.
2. `cargo audit` and `cargo deny check` pass with no new exception.
3. The tests in `scion-cli` and `scion-ios-deploy` pass, and an app signed with the release passes
   `codesign --verify --deep --strict`.
4. Every fix in the table above is in the release, or its case does not concern Scion.
5. Delete this directory, `scripts/check-codesign-upstream.py` and its CI steps.

If the project stays without a release until the end of June 2027, decide again: keep the copy, or
help maintain upstream.

## Licence duties

The MPL-2.0 asks three things of whoever ships a program that contains this crate: keep the licence
and copyright headers, publish the source of these files including changes, and tell the recipient
where it is. `cargo install scion-cli` delivers the source. A prebuilt `scion` binary must come with
the notice in the root `README.md`, and this directory must be public before the binary is. An app
signed with it contains none of it.

## Test certificates

`src/apple-codesign-testuser.p12` and the `.pem` files in `src/testdata` are throwaway self-signed
certificates, unchanged from the published crate. They sign nothing real. The repository ignores
those file types, so `.gitignore` names each of them as an exception.

## How equivalence is checked

`tests/signing` signs an app with a framework and compares every output file with what
`apple-codesign` 0.29.0 wrote for the same input (`apple-codesign-0.29.0.txt`). On macOS it also runs
`codesign --verify --deep --strict` on ad-hoc, RSA and P-256 signatures. All keys are test keys that
sign nothing real.

Further tests on macOS read the result back with Apple's `codesign`: identifier, requirement and
entitlements, an extension with its own framework, a stray file among nested code, signing twice.

To repeat the recording, sign the same cases with both crates and compare:

```sh
cd tests/recording && cargo run -- "$(mktemp -d)"
```

Not covered: a certificate and key that Apple issued to one owner, installing on a phone, and
acceptance by App Store Connect.

The two binaries in `tests/signing/fixture` are the `.c` files next to them, built with Xcode 26.2:

```sh
FLAGS="-Os -Wl,-no_adhoc_codesign -Wl,-no_uuid"
IOS=$(xcrun --sdk iphoneos --show-sdk-path)
SIM=$(xcrun --sdk iphonesimulator --show-sdk-path)
KIT="-dynamiclib -install_name @rpath/Kit.framework/Kit Kit.c"
clang -target arm64-apple-ios16.0 -isysroot $IOS $FLAGS App.c -o App
clang -target arm64-apple-ios10.0 -isysroot $IOS $FLAGS $KIT -o Kit-arm64
clang -target x86_64-apple-ios10.0-simulator -isysroot $SIM $FLAGS $KIT -o Kit-x86_64
lipo -create Kit-arm64 Kit-x86_64 -output Kit
```
