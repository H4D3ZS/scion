# PhonyCode toolchain contract

**Version 0.1, proposed.** W21, 2026-12-29. Read at `502a1a0`. For Scion, VSCodium-Rust and Daedalus Studio. What the last two need is unknown to me; their
maintainers must confirm §2 and §7. Labels as in [audit.md](audit.md).

**Every interface here is a proposal unless marked *exists*.** Nothing was built to test it.

## 1. Rules

1. **The SDK stays on an Apple computer.** On any other host, an operation that needs it answers **blocked** and names the licence. There is no override flag.
   Only an owner's ruling backed by Apple's written permission changes this ([licence matrix](APPLE_SDK_AND_LICENSE_BOUNDARY_MATRIX.md), §6).
2. **Every operation ends in one of six states.** No state is implied by silence, by an empty list or by exit code 0 alone.
3. PhonyCode compiles, links, packages and signs. It never decides Scion's policy: the caller sends the policy, and the receipt repeats it.
4. It never signs in to Apple with a password, never uses private Apple endpoints, never changes an Apple account.
5. No Xcode project or Swift compiler replacement. Where either is needed, a Mac with Xcode does the work.
6. It takes no build lock. The caller holds Scion's (`build_lock.rs`).
7. Secrets arrive by file or environment variable name. Never as an argument, never in an event, a log or a receipt.

## 2. The six states

| State | Exit | Means | Example |
|---|---|---|---|
| passed | 0 | it ran, and every check it promises ran | linked, and the result was read back |
| failed | 1 | it ran, and the answer is no | undefined symbol |
| *(usage error)* | 2 | the request was malformed. Not an outcome: no receipt | unknown flag |
| unsupported | 3 | cannot be done here by design, and nothing the user installs changes that | widget extension on the direct path; Swift source on Windows; `actool` off a Mac |
| not executed | 4 | it was asked for and did not start, or was skipped | an earlier step failed; dry run |
| blocked | 5 | something outside the code is missing, and it is named | no SDK; no licence to use it here; no key; Mac unreachable |
| inconclusive | 6 | it ran, and the result cannot be trusted | link succeeded, but the SDK's digest changed meanwhile |

- **The state is in the receipt; the exit code is a courtesy.** A caller that needs the state reads the receipt.
- A run with several steps takes the first that applies: failed, inconclusive, blocked, unsupported, not executed, passed. The receipt lists all of them.
- Unknown state: treat as inconclusive.
- `scion` itself exits 0 or 1 today. It maps passed to 0 and everything else to 1, and prints the state. Scion's guard already uses 75 for a full disk (`storage/guard.rs:21`); inside PhonyCode that is **blocked**.

## 3. Operations

Proposed program: `phonycode <operation> [--json]`. The Scion column shows what the user types; *exists* means the command is there now and would call the contract.

| Operation | Input | Output | Scion command |
|---|---|---|---|
| `capabilities` | — | per host and builder: each operation's state, and why | `scion phonycode doctor` *exists*; must stop exiting 0 when not ready |
| `sdk inspect` | path, or the selected Xcode | identity (§6), and what is wrong | `scion sdk ios-status` *exists* |
| `sdk pin`, `sdk forget` | identity | an entry in the user's registry; a pin for the project | `scion sdk import-ios` *exists* |
| `compile` | package, features, profile, deployment target | static library or objects, no SDK | none. New |
| `link` | those, SDK pin, frameworks, library search paths | Mach-O executable | inside `scion build --ios` *exists* |
| `bundle` | executable, `Info.plist`, resources, frameworks, privacy manifest | `.app` | same |
| `sign` | `.app`, certificate and key, profile, entitlements | signed `.app` | same, and `scion deploy --sign-only` *exists* |
| `package` | `.app` | `.ipa` | `scion phonycode build --out` *exists* |
| `verify-artifact` | `.app` or `.ipa`, policy | findings, digests, SDK and deployment version read from the file | SCION016 in `scion ship`, `scion deploy --release` *exists* |
| `receipt show`, `receipt check` | receipt, artifact | match or not | none. New |

Installing, launching, logs and screenshots are **not** here. They belong to the provider contracts of W22 and W23, through `IosTargetProvider` (`deploy/target.rs:104`).

**Builders.** One flag chooses where work happens: `--builder`. *Proposed*; today `--phonycode` and `--cloud` each do part of it.

| Builder | Host | What it is | Status |
|---|---|---|---|
| `xcode` | Mac | generated project, `xcodebuild` | *exists*: `scion ship --stage` |
| `direct` | Mac | Cargo with Apple's linker; no project | *exists*: `scion ship` |
| `direct-lld` | Mac | Cargo with `lld` and the SDK inside Xcode | *exists* as `--phonycode`; no recorded run of an app |
| `remote-macos` | any | §5 | proposed |
| `vm` | Mac | a local macOS virtual machine | *exists* under the name `--cloud`. Rename it |
| `windows-native`, `wsl` | PC | link on the PC | **blocked**: the licence. Listed so that the answer is given, not missing |

A builder is never changed silently. If the chosen one cannot run, the state says so and names another.

### What each state looks like

| Operation | failed | unsupported | blocked | inconclusive |
|---|---|---|---|---|
| `sdk inspect` | Simulator SDK; a link that points nowhere | | no Xcode; host is not an Apple computer | contents changed while being read |
| `compile` | compiler error | Swift source; a target that is not an iPhone | Rust target missing; a C crate needs SDK headers, off a Mac | |
| `link` | undefined symbol | widget or other extension without the `xcode` builder | no SDK, no permission, no linker | digest differs before and after |
| `bundle` | bad plist | asset catalog without `actool`, when the caller requires one | | |
| `sign` | profile does not match | nested extension without its own profile entry | no certificate; expired profile | signed file cannot be read back |
| `verify-artifact` | forbidden symbol; wrong SDK version | | tool or policy missing | artifact changed between two reads |

**Never "skipped with a warning".** For example, an `.ipa` given to `sign` is unpacked, signed and packed again, or refused as *unsupported*. Today it is passed over (audit, D5).

## 4. Compiling and linking

### What each tool can do

| Part | Without Apple's SDK | With it | Limits |
|---|---|---|---|
| `rustc` for `aarch64-apple-ios` | **[Rust]** checks, compiles and makes a static library. `link_binary` calls a linker only for other crate types (`link.rs:128-156`), and the SDK is looked up only there (`:2916`) | links | Tier 2; `rustup` ships `std`. The manual says the target "require[s] the corresponding iOS SDK" |
| `clang` | generates code for the target | compiles C | iOS headers come only from the SDK |
| `ld64.lld` | — | links against `.tbd` files | An LLVM linker, told apart from Apple's in [its own list](https://lld.llvm.org/MachO/ld64-vs-lld.html). Options it lacks give a warning, or an error as in D1 |
| `actool`, storyboards, Metal | — | — | Apple's programs. The direct path already does without a catalog and says what is lost (`cli/app_icon.rs:264`) |
| Compiler support library | Rust brings its own | clang adds Apple's `libclang_rt.ios.a` | That file is part of Xcode. C code with availability or stack checks may need it **[inferred]** |

C code in a Scion app today is SQLite only, and only with the `sqlite` or `sdk-sqlite` features (`crates/scion-platform/Cargo.toml:18-32`). `ring` serves the command line, not the app. Both read from
the manifests, not from a resolved build.

### Preferred link command, for `direct-lld`

Let `rustc` call the linker itself. No clang, no script, no `xcrun` stand-in:

```
SDKROOT=<SDK inside Xcode>
IPHONEOS_DEPLOYMENT_TARGET=15.0
rustc … -C linker=rust-lld -C linker-flavor=ld64.lld -C link-arg=-platform_version -C link-arg=ios -C link-arg=15.0 -C link-arg=26.2
```

- `ld64.lld` is a stable flavour name (`rustc_target/src/spec/mod.rs:165-179`, `:507`). `rustc` adds `-flavor darwin`, so here the name `rust-lld` is right.
- `rustc` already sends `-arch`, `-syslibroot` and `-platform_version`, but puts 15.0 in both places. The extra argument corrects it: for one platform "the last flag wins" (`Driver.cpp:897`). **Whether it lands last is
  not tested**, so `link` must read the SDK version back from the file and fail if it is wrong.
- With C crates, set `CC` and flags for them only. That does not touch the link.
- Fallback, if this fails: `clang -fuse-ld=lld --ld-path=<…/gcc-ld/ld64.lld>`.

**[inferred, none of it run.]** A Mac can test all of it lawfully.

### Swift

| Way | Technically | Verdict |
|---|---|---|
| Swift toolchain on Windows | xcross claims it works, and so does xtool under WSL [project]. It compiles against Apple's `.swiftinterface` files, which are tied to a compiler version (6.2 for StoreKit in SDK 26.2) | **blocked**, by the same clause as linking |
| A prebuilt static archive from Scion | Built on a Mac, pinned by SHA-256. A10's route C | Allowed in my reading of PLA §7.5. **It saves the Swift compile, not the link** |
| Compile on a Mac | A10's route A, in the crate's build script | **Recommended.** With `remote-macos` it serves Windows too |

**For the pending ruling (A10, R1: may one framework crate carry Swift?)** this work supports *yes*, and removes one argument for route C. If every link happens on a Mac, that Mac can also compile the crate's 250 to 350 lines
of Swift. Route C is then a convenience, not what opens Windows.

## 5. Windows, without the SDK

### Two ways to use a Mac

| | A. Send source | B. Send a static library |
|---|---|---|
| PC does | checks, tests, previews, Android | the same, plus `compile` for iOS |
| PC sends | source at a commit, lock file, options | `libapp.a`, bundle inputs, compile receipt |
| Mac does | everything | link, asset catalog, sign, package |
| C or Swift crates | work | C crates that need SDK headers do not: **blocked**, use A |
| Privacy of source | leaves the PC | stays |
| Risk | none new | whether the library from a PC links cleanly: **one experiment** |

**Start with A.** It reuses `scion ship` on the Mac as it is. **B is the interesting one:** it is the only iOS compile a PC can do that needs nothing from Apple, and the generated project already links `libscion_app.a`
(`cli/xcode.rs:170-180`, `:431`). It also keeps Xcode as the program that links, as the store asks.

**The experiment for B**, on any computer with no SDK set: `cargo rustc -p <app> --lib --crate-type staticlib --release --target aarch64-apple-ios`. Then link the result with the generated project on a Mac. I did not run it: no builds.

### Protocol

| Step | Rule |
|---|---|
| Transport | SSH to a Mac the user names. PhonyCode opens no port |
| Hello | the Mac returns contract version, Xcode and SDK identity, builders. Mismatch with the project's pin: **blocked** |
| Request | one job, one directory, named by the digest of its input |
| Keys | stay on the Mac. The PC sends the *name* of an identity |
| Reply | events, then artifact and receipt. The PC computes the artifact's digest itself; a difference is **failed** |
| Lost connection | **inconclusive** until the Mac is asked again by job digest. Never assumed failed, never rerun unasked |
| Users at once | one job per Mac, because of the network clause. Pending question 6 |

A hosted macOS runner is a second transport for the same request. W24 owns its terms. `--cloud` already refuses options it would drop (`cli/ship.rs:1717`); keep that habit.

### What a PC can do with the result

Verify digests and receipt, run SCION016 on the `.ipa`, install and launch on an iPhone (W22), stream logs. Upload: licence matrix, §7. **None of it was seen on Windows.**

## 6. The SDK: find, check, pin

**Find.** On a Mac, in this order: the project's pin, a registered path, the selected Xcode (`xcrun --sdk iphoneos --show-sdk-path`). The SDK is used **where it is, inside Xcode**. On another host: **blocked**.

**Extract.** Not offered. `sdk extract` does not exist as an operation. Xcode §2.5 allows copies of "the entire package" only, and bars "separately using the Apple SDKs". On a Mac there is no need for it.

**Check.** All of these, or *failed*:

1. `CanonicalName` starts with `iphoneos`, and `SupportedTargets.iphoneos` lists `arm64`.
2. The deployment target is in `ValidDeploymentTargets`. For SDK 26.2 that is 12.0 to 26.2; Scion's floor is 15.0.
3. Every symbolic link resolves inside the SDK.
4. `usr/lib/libSystem.tbd` and the `.tbd` of each framework the app asks for start with `--- !tapi-tbd` and name `arm64-ios`.

**Pin.** Identity, not only version. Values here are from this Mac:

```json
{
  "name": "iphoneos26.2",
  "version": "26.2",
  "product_build": "23C57",
  "xcode": "26.3 (17C529)",
  "tree_sha256": "<see below>",
  "files": 8873,
  "links": 84,
  "license": { "id": "EA1990", "sha256": "ba9e2515fe5e709adfc1acab91677eeacb0b6f44740072a2782fba0fb844bfec" }
}
```

- `tree_sha256`: SHA-256 over sorted lines of `<kind> <relative path> <digest or link target>`, with `/` between names and no times or owners. The SDK is 72 MB, so this is cheap once; cache it by path, size and time, and compute it again for a release.
- `license` records which text was installed. It does **not** record that anyone agreed, or that the use is allowed.
- Project pin: `scion.lock`, new keys. Its reader ignores section names (`cli/sdk.rs:180-198`), so keys must be unique: `apple_sdk_name`, `apple_sdk_build`, `apple_sdk_tree_sha256`.
- A different SDK than pinned is **blocked**, with both identities shown. `sdk pin` accepts the new one.

## 7. Calling it

| | |
|---|---|
| Form | a child process. No daemon, no socket, no port |
| Channel | `phonycode serve --stdio`: one JSON object per line, UTF-8. Diagnostics on stderr |
| Start | `{"hello": {"contract": "0.1", "client": "scion 0.1.0"}}`. The answer gives the versions it speaks. None in common: **unsupported** |
| Request | `{"id": 7, "op": "link", "params": {…}}` |
| Event | `{"id": 7, "event": "progress", "step": "link", "text": "…"}`. May be dropped by the reader |
| Result | `{"id": 7, "state": "blocked", "reason": {"code": "sdk-host-not-permitted", "text": "…", "fix": "…"}, "receipt": "<path>"}`. Exactly one for each request |
| Cancel | `{"id": 7, "cancel": true}`. Ends as *not executed* before work began, else *inconclusive* |
| Paths | absolute, native to the host. Inside receipts: relative, with `/` |

**Versions.** A new optional field keeps the version. A new state, a new required field or a changed meaning raises it. A reader keeps fields it does not know. `reason.code` values are stable; `text` is not.

First codes: `sdk-missing`, `sdk-host-not-permitted`, `sdk-pin-mismatch`, `sdk-invalid`, `rust-target-missing`, `linker-missing`, `needs-xcode`, `needs-swift`, `needs-extension-target`, `needs-sdk-headers`, `identity-missing`,
`profile-expired`, `builder-unreachable`, `artifact-changed`, `disk-reserve`.

**What each input is, and where it comes from** (all from Scion today): name, version and icon from `app_identity.rs` and `scion.toml`; frameworks, purpose strings, entitlements and privacy reasons from `sdk_modules.rs` and plugins; the deployment
target from `--min-ios`, then the environment, then 15.0 (`cli/ios_deploy.rs:1028`). PhonyCode checks that these agree with each other and with the profile, and invents none. A12's capability table (S9) is the
place where they meet.

## 8. Receipts

**This extends SCION016. It is not a second scheme.** SCION016 answers "are these the bytes that this source builds?" by finding the Cargo unit and asking Cargo (`cli/release_audit.rs:332-379`). It keeps that job.
A receipt adds what Cargo cannot know: the linker, the SDK, the machine, the steps after the link.

```json
{
  "schema_version": 1,
  "contract": "0.1",
  "operation": "package",
  "state": "passed",
  "steps": [ { "op": "compile", "state": "passed" }, { "op": "link", "state": "passed" } ],
  "source": { "commit": "<id>", "dirty": false, "lock_sha256": "<…>" },
  "request": { "package": "hello-lippie", "profile": "release", "features": [], "deployment_target": "15.0", "policy": "scion-016" },
  "tools": { "rustc": "1.98.1 (48a229cea)", "linker": { "name": "rust-lld", "version": "22.1.8", "sha256": "<…>" } },
  "sdk": { "name": "iphoneos26.2", "product_build": "23C57", "tree_sha256": "<…>" },
  "builder": { "kind": "remote-macos", "os": "macOS", "arch": "arm64" },
  "outputs": [
    { "role": "executable", "path": "hello-lippie", "sha256": "<unsigned>", "sdk_version": "26.2", "min_os": "15.0" },
    { "role": "ipa", "path": "hello-lippie.ipa", "sha256": "<signed>" }
  ],
  "signing": { "mode": "development", "certificate_sha256": "<…>", "profile_sha256": "<…>", "team": "<id>" },
  "audited_binaries": [ { "path": "hello-lippie", "sha256": "<…>", "size_bytes": 0, "findings": [] } ],
  "not_proven": [ "runs on a phone", "accepted by App Store Connect" ]
}
```

- `audited_binaries` is SCION016's own record (`cli/release_audit.rs:41-50`), unchanged.
- **The one change to SCION016:** when a receipt matches the binary, ask Cargo with that receipt's linker and SDK environment. The bytes must still be a unit Cargo keeps. A receipt alone never makes a binary count.
- `sdk` is `null` for `compile`, which used none. That is the proof of rule 1.
- Digest **before** signing as well as after. Signing rewrites the executable.
- No user name, computer name, home directory, device number or password. Paths are relative.
- **It is a record, not proof against its owner.** Like the test receipts (`cli/receipts.rs:8-9`), a seal would stop a hand-made file, not someone who reads the key.

### Reproducible, how far

| Thing | Same bytes twice? | Why |
|---|---|---|
| Executable before signing, same computer and inputs | should be **[inferred]** | `lld` leaves out file times by default **[LLVM]** |
| The same, on two computers | not claimed | paths enter the binary; needs `--remap-path-prefix`, and a test |
| Signature | **no**, today | it holds the time. `set_signing_time` exists in the fork (`signing_settings.rs:432`) and no caller sets it |
| `.ipa` from `deploy/ipa.rs` | order is fixed (`:114`). File modes come from the disk on Unix and are all 0755 on Windows (`:157-166`), so the two differ | set modes by role, not by disk |
| `.ipa` from `cli/ship.rs:1909` | no | `zip` stores file times |

Claim only this: *same inputs, same builder, same digest before signing*. And only after it was seen twice.

## 9. Acceptance

| # | Test | Needs |
|---|---|---|
| 1 | Each operation reaches each of its states, with a stand-in SDK and stand-in tools | any host |
| 2 | On Windows, `link` answers *blocked* with `sdk-host-not-permitted`, even if a complete SDK is given | host logic: any. Real: a PC |
| 3 | A Simulator SDK, a flattened link, a changed file: each refused | any host |
| 4 | An `.ipa` given to `sign` comes back signed, or refused. Never untouched with exit 0 | any host |
| 5 | The experiment for B | no SDK, then a Mac |
| 6 | An executable from `direct-lld` says SDK 26.2 and passes `codesign --verify` | a Mac |
| 7 | It launches | a phone |
| 8 | Remote job, connection cut in the middle: *inconclusive*, then resolved | two computers |

Tests 1 to 4 can be written now. **Numbers 5 to 8 have no evidence at all today.**

## Sources

As in [audit.md](audit.md), and [`*-apple-ios`](https://doc.rust-lang.org/rustc/platform-support/apple-ios.html) in the rustc book, `rustc_target/src/spec/mod.rs` at 1.98.1. Facts about the SDK were read from `SDKSettings.json`, `SystemVersion.plist` and the directory listing of the copy in Xcode 26.3.
