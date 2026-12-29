# Dependency advisories

The state of every RustSec advisory that has applied to `Cargo.lock`, checked on 2026-12-24 with
cargo-audit 0.22.2 and cargo-deny 0.20.2.

Of the 14 advisories this repository used to ignore, 13 no longer apply. The owner accepted the last one
until 2027-06-30: RUSTSEC-2026-0543, "chrono is unmaintained". It is not a vulnerability. See
[below](#accepted-chrono).

## Policy

- `deny.toml` is the list of accepted advisories. `.cargo/audit.toml` repeats its ids, because
  `cargo audit` reads no other file.
- `scripts/check-advisories.py` fails when the two lists differ, when an entry has no reason or no expiry
  date, when the date has passed, or when this document does not name the advisory.
- Upgrade, drop the feature or replace the crate first. Accept an advisory only with the owner's approval.
- `.github/workflows/dependencies.yml` runs the script, `cargo audit` and `cargo deny check` on each push
  and pull request, and weekly, because an advisory can appear without a change here.

## What `scion ship` does with a finding

The owner ruled on 2026-12-29 that a build bound for a store is audited for real, and that a build
going anywhere else only reports. `AuditPolicy` in `crates/scion-cli/src/ship.rs` picks which:

| Invocation | A known vulnerability | The audit could not run | Unmaintained, unsound, yanked, notice |
|---|---|---|---|
| `scion ship` with a development, ad-hoc or debug key; `--stage dev`; `--stage post-dev --ad-hoc` | warns | warns | warns |
| a dry run of any build of the next row | reports it *would* block | reports it *would* block | warns |
| `--stage production`, `--stage post-dev`, `--upload`, and any build whose key signs for distribution | **blocks** | **blocks** | warns |

Changed on 2026-12-30, after a review found three ways around the ruling. TestFlight and Play Internal Testing are
stores, so `post-dev` is as strict as `production`. A plain `scion ship` with a release key is held to the same
checks, where it used to return the package after warnings. A shell served from the cache is checked like a new one,
where the checks used to run as a preview. Where the key cannot be read before the build, the finished package decides:
if it is signed for distribution, what the checks only warned about refuses it.

Three things that follow from it, and are easy to get wrong:

- **An audit that did not run is not a pass.** A missing `cargo-audit`, an absent `Cargo.lock`, a
  database it could not reach — each one blocks a store build and says which it was. Before this,
  all three were skips that shipped, and `--strict` was the only thing that blocked anything.
- **Informational findings never block, at any stage.** `cargo audit` exits non-zero for an
  unmaintained crate just as it does for a vulnerability, so the exit code cannot tell them apart;
  `scion ship` reads `--json` and separates them. Failing a release over an unmaintained crate
  teaches people to pass `--strict` never, or to bypass the gate.
- **An exception that lapsed stops being an exception.** `cargo audit` only sees the bare ids in
  `.cargo/audit.toml` and cannot see a date, and `scripts/check-advisories.py` checks the dates only
  in CI — so until this ruling an expired acceptance still silenced its advisory in an actual store
  build. `scion ship` now reads the expiries out of `deny.toml` itself and blocks a store build on a
  lapsed one, whether or not the audit itself can run.

A dry run deliberately reports what the real build would refuse instead of warning the way a dev
build does. A dry run that passes where the real thing fails is the same false pass this document
exists to prevent.

## Matrix

Severity is the CVSS vector RustSec publishes, or "none given". "Path" is how the crate was reached before
the change. All paths apart from the ones through `scion-ota` ended in `scion-cli`, a tool that runs on a
developer's or build machine.

| Advisory | Severity | Dependency | Path and features | Could our code reach it? | Patched | Action |
|---|---|---|---|---|---|---|
| RUSTSEC-2026-0620 | none given; wrong results on x86_64 with AVX-512 | curve25519-dalek 4.1.3 | **direct user** `scion-ota` through ed25519-dalek 2 (feature `ota`, in apps); also apple-codesign through spake2 | Only in a nightly build for an AVX-512 processor. Phones are ARM | 5.1.0 | Upgraded to ed25519-dalek 3.0.0, curve25519-dalek 5.1.0; spake2 removed |
| RUSTSEC-2026-0387 | none given; timing | crypto-bigint 0.5.5 | transitive: apple-codesign, p256, elliptic-curve | Yes, when signing with an ECDSA key | 0.7.6 | Upgraded to 0.7.12 |
| RUSTSEC-2023-0071 | AV:N/AC:H, C:H (Marvin) | rsa 0.9.10 | transitive: apple-codesign | The code that decrypts was for remote signing, which Scion never called | 0.10.0 | Removed. RSA signing uses `ring` |
| RUSTSEC-2026-0344 | AV:N/AC:L, A:H | ruzstd 0.7.3 | transitive: apple-codesign, object | No call decompresses a section | 0.9.1 | Removed |
| RUSTSEC-2026-0548 | none given | zip 2.6.1 | **direct** in `scion-ios-deploy`; also apple-codesign | No. We write `.ipa` files and never extract with this crate | 9.0.5 | Upgraded to 9.10.1 |
| RUSTSEC-2026-0429 | A:H | zip 2.6.1 | same | No, extraction only | 9.0.0 | Upgraded to 9.10.1 |
| RUSTSEC-2026-0367 | AV:L, C:H I:H A:H | zip 2.6.1 | same | No, extraction only | 9.0.0 | Upgraded to 9.10.1 |
| RUSTSEC-2026-0368 | none given | zip 2.6.1 | same | No, extraction only | 9.0.0 | Upgraded to 9.10.1 |
| RUSTSEC-2026-0369 | I:H A:H | zip 2.6.1 | same | No, extraction only | 9.0.0 | Upgraded to 9.10.1 |
| RUSTSEC-2026-0545 | I:H | zip 2.6.1 | same; needs `aes-crypto`, which was off | No | 9.0.0 | Upgraded to 9.10.1, still without `aes-crypto` |
| RUSTSEC-2020-0095 | unmaintained | difference 2.0.0 | transitive: apple-codesign, a normal dependency | Only its signature diff command, never called | none | Removed |
| RUSTSEC-2025-0134 | unmaintained | rustls-pemfile 2.2.0 | transitive: apple-codesign, tungstenite (remote signing) | No | none | Removed |
| RUSTSEC-2024-0449 | unmaintained | unsafe-libyaml 0.2.11 | transitive: apple-codesign, serde_yaml | No YAML reached it | none | Removed |
| RUSTSEC-2026-0543 | unmaintained | chrono 0.4.46 | transitive: cryptographic-message-syntax, x509-certificate, rasn, idevice (feature `afc`); direct in `scion-codesign` | Yes: certificate dates, signing time, device file times | none | **Accepted** until 2027-06-30, see below |

The previous comments were wrong in three places: zip and curve25519-dalek did not come only from
apple-codesign, chrono also comes from idevice, and `difference` was not a development dependency.

## Exposure by part

| Part | Before | Now |
|---|---|---|
| CLI (`scion`) | all 14 | chrono |
| MCP server (`scion mcp`) | all 14 in the same binary; the server has no path of its own to them | chrono, same binary |
| SDK in an app, default features | none | none |
| SDK in an app, feature `ota` or `hot-reload` | RUSTSEC-2026-0620 | none |
| Build tooling (`scion-ios-deploy`, `scion-codesign`) | all except RUSTSEC-2026-0620 through `scion-ota` | chrono |
| WASM (`scion-web`) | none | none |
| Native runners (iOS and Android shells) | only through `ota`, as above | none |
| Other optional features (`sdk-*`, `voice`, `devtools`) | none by themselves | none |

"Now" was read from `cargo tree --all-features` for `scion-ui`, `scion-go` and `scion-web` on
`aarch64-apple-ios`, `aarch64-linux-android` and `wasm32-unknown-unknown`, and from the host tree of
`scion-cli`. Reachability is from reading the call sites, not from a tool.

## Signing: why there is a copy

apple-codesign 0.29.0 is the latest release, and its main branch still depends on rsa 0.9, spake2,
difference and serde_yaml. No upgrade or feature switch removes them. `crates/scion-codesign` is the part of
apple-codesign that Scion uses, under the same MPL-2.0 licence, with current dependencies. Its `README.md`
lists what was removed and changed.

The cost is real: about 15,500 lines to keep. Someone has to watch upstream for signing fixes, above all
when Apple changes the signature format, and carry them over. If upstream updates these dependencies,
delete the copy and return to the release; the workspace names the dependency `apple-codesign`, so no
caller changes.

## Regression evidence

| Claim | Evidence |
|---|---|
| Signing output did not change | Three fixture bundles (ad-hoc, self-signed RSA, Apple-like chain) signed by apple-codesign 0.29.0 and by `scion-codesign` were identical, byte for byte, in all 8 files each. Run once by hand; the reference digests are in `crates/scion-codesign/tests/signing/` and tests compare against them |
| macOS accepts the result | Tests in the same directory run `codesign --verify --deep --strict` on ad-hoc, RSA and P-256 bundles, and check that it rejects a changed bundle |
| `.ipa` files unpack correctly | `unzip_restores_modes_links_and_content` in `scion-ios-deploy` |
| Update signatures verify as before | `crates/scion-ota/tests/ed25519_vectors.rs`: an RFC 8032 vector, a malleated signature, a small-order key |
| The two policies cannot drift | `scripts/test_check_advisories.py` |

Not verified: installing a build signed by the new code on a phone, and signing with a real Apple identity.
The `dependencies` workflow has not run on GitHub yet.

## Accepted: chrono

Approved by the owner on 2026-12-24, for this one id, until **2027-06-30**.

- **Advisory:** [RUSTSEC-2026-0543](https://rustsec.org/advisories/RUSTSEC-2026-0543), of 2026-09-14. Its kind is
  `unmaintained`. It covers every version, has no CVSS score and names no defect. The maintainer says the same in
  [chrono#1768](https://github.com/chronotope/chrono/issues/1768). Checked in the RustSec database and on OSV on 2026-12-24.
- **Version:** 0.4.46, the latest. It came out on 2026-12-10, after the advisory, with fixes; 0.4.45 was in use before.
- **Where it comes from:** cryptographic-message-syntax 0.28, x509-certificate 0.25, rasn 0.20 and
  idevice 0.1.68, and directly `scion-codesign`. idevice uses it for the file transfer that installs an app.
- **Exposure:** `scion-cli`, `scion-ios-deploy` and `scion-codesign`, on a developer's or build machine. It handles
  dates from certificates the developer supplies, the clock, and file times from a paired phone.
- **Not in any app:** `cargo tree --all-features --target <target> -i chrono` finds it in none of the app, runner and
  web crates, on iOS, Android or WASM.
- **Alternatives:** the advisory names `jiff` and `time`. `scion-codesign` could move to either, but the types of
  the other four crates are chrono's. Removing it would mean copies of four more crates, of which
  two parse certificates and signatures. That is a greater risk than an unmaintained date library, and lasting work.

What keeps it narrow:

- The entry names the id, not the crate. A new chrono advisory has its own id and still fails the job.
- `scripts/check-advisories.py` fails from 2027-07-01, on every push and every week.

Before it expires, or at once if chrono gets a vulnerability: check whether the four crates have left
chrono, whether `scion-codesign` can go back to upstream, and whether the trees above are still clean.
Then remove the entry, or ask the owner for a new date with the reasons. Nobody may extend it without that.
