# PhonyCode: what exists, who should own it, and what is wrong with it

W21, 2026-12-29. Read at `502a1a0`. Nothing was built, linked, signed or installed. Companion documents:
[PHONYCODE_TOOLCHAIN_CONTRACT.md](PHONYCODE_TOOLCHAIN_CONTRACT.md),
[APPLE_SDK_AND_LICENSE_BOUNDARY_MATRIX.md](APPLE_SDK_AND_LICENSE_BOUNDARY_MATRIX.md),
[WINDOWS_IOS_NATIVE_CAPABILITY_MATRIX.md](WINDOWS_IOS_NATIVE_CAPABILITY_MATRIX.md).

**Labels.** `file:line` is Scion at that commit. **[Apple]**, **[LLVM]**, **[Rust]** are the documents and sources listed
at the end. **[project]** is a named public project. **[inferred]** is reasoning that nothing here confirmed.
`cli/` is `crates/scion-cli/src/`, `deploy/` is `crates/scion-ios-deploy/src/`.

## Result

1. **Apple's current terms forbid the SDK on a Windows PC.** This is stronger than the brief's "BYO-SDK alone does not
   establish compliance". Both agreements a developer accepts say it in words, and both add "or to enable others to do so",
   which reaches `scion sdk import-ios` itself. The clauses are in the licence matrix. It needs an owner's ruling, with legal advice,
   before any more Windows linking code is written.
2. **The existing Windows build cannot link, as read.** Two independent faults stop it (D1, D2). A Mac hides the first.
3. **No Windows run is on record.** The code dates from 11 December, its tests use an invented SDK
   (`crates/scion-cli/tests/phonycode_tests.rs:40`), and no CI job runs on Windows (`.github/workflows/`: Ubuntu and macOS only).
4. **There is a lawful-looking split that needs no SDK on Windows.** `rustc` makes a static library without calling a linker, so
   Windows can compile and a Mac can link. Scion's Xcode path already links exactly such a library (`cli/xcode.rs:177`).

## Classification

**Scion** = application APIs and orchestration. **PhonyCode** = cross-compile, link, package, sign. **Provider** = a device or virtual device.

| Piece | Where | Class | Note |
|---|---|---|---|
| `scion phonycode doctor, devices, build, run, screenshot` | `cli/phonycode_cli.rs:29-51` | Scion | A thin front end. Keep the verbs, call the contract |
| `scion build --ios` | `cli/main.rs:1066-1075` | Scion | **Exists today.** It is `phonycode build` under another name |
| `scion run --ios`, `scion deploy --ios` | `cli/main.rs:697-755` | Scion | Same options parser (`cli/ios_deploy.rs:243`) |
| SDK validation, registry, tool detection | `deploy/phonycode.rs:116-483` | PhonyCode | |
| Linker and `xcrun` shims, build environment | `deploy/phonycode.rs:485-633` | PhonyCode | Replace, see D1 |
| `validate_signing_policy` | `deploy/phonycode.rs:650-699` | **misplaced** | A Scion release rule, inside the toolchain module |
| `build_ios_app_bundle` | `cli/ios_deploy.rs:1059-1182` | **mixed** | Compile and staging: PhonyCode. Identity, plist, icon: Scion |
| Second `.app` assembler | `cli/ship.rs:2053-2260` | **duplicated** | Does not use PhonyCode (D4) |
| Xcode project generator | `cli/xcode.rs:64`, `:475-501` | Scion, as one builder | Runs only on a Mac |
| `.ipa` packaging in Rust | `deploy/ipa.rs:28` | PhonyCode | Works without outside programs |
| `.ipa` packaging with `zip` | `cli/ship.rs:1909` | **duplicated** | Needs a `zip` program (D8) |
| Bundle signing | `deploy/signing.rs:508`, `:644` | PhonyCode | |
| Bundle signing, release path | `cli/ship.rs:1805` | **duplicated** | A12 compares the paths. Not repeated here |
| Signer | `crates/scion-codesign` | PhonyCode | MPL-2.0. Its `README.md` lists the duties; see the licence matrix, §3 |
| List of forbidden symbols | `deploy/signing.rs:51` | **misplaced** | SCION016 is Scion's policy. PhonyCode should be told the policy, not hold it |
| SCION016 and its provenance test | `cli/release_audit.rs:314-379` | Scion | The contract extends it |
| `scion add` and module metadata | `cli/sdk_modules.rs` | Scion | Already the source of frameworks, keys and entitlements |
| `scion sdk status, verify, pin` | `cli/sdk.rs` | Scion | About Scion's runners. **Unrelated to the Apple SDK**, though it shares the word |
| `scion sdk import-ios, ios-status` | `cli/main.rs:1315-1399` | **misplaced** | Apple SDK handling under Scion's runner command |
| Native shell and shell cache | `templates/ios-shell.app`, `cli/shell_cache.rs` | Scion | |
| `scion ship --cloud` | `cli/ship.rs:1771`, `:2489` | Scion, as one builder | **Not remote**: a virtual machine on the same Mac (D9) |
| `IosTargetProvider` | `deploy/target.rs:104-149` | Scion contract | The seam for W22 and W23. Keep it |
| USB and Wi-Fi devices | `deploy/device.rs`, `target.rs:155` | Provider (W22) | |
| Simulator | `deploy/sim.rs` | Provider, macOS only | |
| `vphone` client | `deploy/vphone.rs` | Provider (W23) | Speaks its own JSON protocol (`:376`, `:489`, `:531`). No record of it against a real `vphoned` |
| Frame report parser | `deploy/logs.rs:15-60` | **misplaced** | Scion's benchmark format, in the deploy crate |
| MCP tools `scion_ios_*` | `cli/mcp.rs:372-374`, `:822` | Scion | Secrets are already refused as arguments (`:827`) |
| Build lock, Cargo runner, `toolchain.rs` | `cli/` | Scion | PhonyCode must be called under the lock, never take its own |

**Do not move code yet.** The boundary can be a contract between a caller and a module in this repository. A separate repository
adds a release to keep in step and answers no question in this document.

## Defects

Severity is my judgement. "Read" means the code path was followed; none was run, except the one line noted in D2.

### D1. Off a Mac, the linker is called with a flag it does not implement (critical)

The shim runs `clang -fuse-ld=<absolute path>` (`deploy/phonycode.rs:537`, `:576`).

- **[LLVM]** For an absolute path, clang does not learn that the linker is lld (`ToolChain.cpp:1148`; it is set only for the plain name
  or with `--ld-path=`, `:1117-1125`).
- Clang then chooses the flag by the linker's version (`Darwin.cpp:357-360`). That version is compiled in **only when clang was built on
  a Mac** (`clang/CMakeLists.txt:371-375`). Elsewhere it is empty, so clang sends `-iphoneos_version_min`.
- `ld64.lld` marks that flag "not yet implemented" and stops: `must specify -platform_version` (`lld/MachO/Driver.cpp:905`).

So every link should fail on Windows and on Linux. On a Mac the version is present and the same shim works. The comment at `deploy/phonycode.rs:23-28`
records links with `rust-lld` that worked; those were on a Mac and say nothing about Windows.

**Fix:** `-fuse-ld=lld --ld-path=<path>`, or no clang at all (contract §4).

### D2. The fallback linker refuses its own name (critical)

`find_lld` accepts `lld` and `rust-lld` (`deploy/phonycode.rs:448`, `:460`). lld picks its behaviour from the file name, and neither name is one it knows.
I ran this one on this Mac:

```
$ rust-lld
lld is a generic driver.
Invoke ld.lld (Unix), ld64.lld (macOS), lld-link (Windows), wasm-ld (WebAssembly) instead
```

`doctor` still reports `ready: true`. For use through clang, rustup ships the right name one directory down, `rustlib/<host>/bin/gcc-ld/ld64.lld` (seen here;
**[Rust]** `dist.rs:588-601` packages it for every host). The hint to run `rustup component add llvm-tools` is also wrong: that component holds no linker.

### D3. An SDK that cannot work passes validation (high)

`validate_ios_sdk` looks at four paths (`deploy/phonycode.rs:123-164`).

- **Broken links pass.** In the iOS 26.2 SDK, `usr/lib/libSystem.tbd` is a symbolic link, one of 84, of which 68 are `.tbd` files. A tool that writes links as
  small text files leaves a 15-byte file there, and `is_file()` accepts it.
- **The Simulator SDK passes.** `CanonicalName` is read and never compared with `iphoneos`.
- **Nothing is pinned.** Only the path is read back (`:299-338`). The recorded version is not compared, and no digest exists. An SDK replaced
  under the same path is used in silence.
- **A `#` in the path cuts it short** (`:309`), as in `C:\code\C#\sdk`.

### D4. `scion ship` never uses PhonyCode (high)

`scion build --release --platform ios` sets the PhonyCode environment (`cli/ship.rs:3096`). `ship_ios` does not (`:2129-2150`). Off a Mac it calls Cargo with no linker and no SDK.
Both also ask for a packed dSYM (`cli/symbols.rs:60`), for which **[Rust]** `rustc` runs `dsymutil` and stops if it is absent (`link.rs:1219-1233`). No check looks for that program.

### D5. A ready-made `.ipa` is not signed, and nothing says so (high)

`scion phonycode build --app X.ipa --p12 … --profile … --out Y.ipa` exits 0. Signing and packaging both sit behind `artifact.is_dir()`
(`cli/ios_deploy.rs:522-524`, `:605-608`; `cli/phonycode_cli.rs:176-184`), so an archive skips them. `Y.ipa` is never written. The only trace is `"signed": false` in the JSON.

### D6. The binary can carry the wrong SDK version, and no check looks (high)

`LC_BUILD_VERSION` holds two versions: the oldest iOS it runs on, and the SDK it was linked with. **[Rust]** Without clang, `rustc` writes the deployment target
in both places, and its source says "we lie about the SDK version" (`link.rs:3544-3578`). Scion's floor is 15.0, so such a binary would claim SDK 15.
**[Apple]** The new design applies to apps "linking against the latest SDKs". `audit_macho` reads only the first version (`cli/store_audit.rs:374-412`).
Today's clang route is not affected **[inferred]**; the contract's preferred route is, and it handles this.

### D7. Windows paths (medium, all inferred)

- `fs::canonicalize` gives `\\?\C:\…` on Windows (`deploy/phonycode.rs:130`). That form does not accept `/`, and the SDK's stub files name each other with `/`.
- `CFLAGS_aarch64_apple_ios` is one string with an unquoted path (`:629`). `cc` splits it at spaces unless `CC_SHELL_ESCAPED_FLAGS` is set, so `C:\Users\First Last\` breaks C crates.
- `xcrun.cmd` is never found. **[Rust]** `Command::new("xcrun")` looks for `xcrun.exe` only (`std/src/sys/process/windows.rs:515-517`). It is harmless while `SDKROOT` is set.
- `find_tool_in_path` does not add `.exe` (`cli/paths.rs:44-53`), so `clang` may be found by PhonyCode and reported missing elsewhere.

### D8. Release commands need Unix programs (medium)

`zip` and `unzip` are started by name: `cli/ship.rs:1926`, `cli/release.rs:806`, `:825`, `:1193`. The audit of a `--release` `.ipa` uses the last one (`cli/ios_deploy.rs:217`).
The `zip` crate is already a dependency.

### D9. Names and answers that mislead (medium)

| Where | What it says | What is so |
|---|---|---|
| `docs/IOS_DEPLOY.md:5` | deploys from "macOS, Linux, and Windows" | No Windows or Linux run is recorded. A1 found the same (C10) |
| `docs/BUILD_TOOLCHAIN.md:24-25` | on Linux and Windows, "iOS targets need a Mac" | Contradicts the line above. **This one agrees with Apple's terms** |
| `scion ship --cloud`, "remote Tart macOS VM" | a cloud | `tart` starts a virtual machine on this Mac. A PC cannot use it |
| `scion phonycode doctor`, `scion sdk ios-status` | exit 0 | Always, ready or not (`cli/phonycode_cli.rs:80-135`, `cli/main.rs:1398`) |
| `doctor` on Windows, provider `xcode_sim` | `ok: true, count: 0` | It is *unsupported* there (`deploy/sim.rs:258-261`) |
| `scion doctor` off a Mac | all required checks can pass | The iOS target is not in the list (`cli/doctor.rs:324-332`) |

### D10. SCION016 cannot recognise a PhonyCode release build (low)

The test asks Cargo again, without PhonyCode's environment (`cli/release_audit.rs:496-508`). **[Rust]** Cargo hashes the target's linker into the build unit (`fingerprint/mod.rs:1639-1645`), so it
should call the unit out of date. On Windows the stand-in compiler is a shell script (`:469`), which cannot start. **Both fail safely**: the result is DEGRADED, not passed. The contract supplies the missing facts.

## Where the brief is wrong

| The brief says | What I found |
|---|---|
| `scion build --ios` is a proposal | It exists (`cli/main.rs:1066`), and so does `--phonycode` |
| BYO-SDK "alone does not establish license compliance" | On a PC the terms exclude it outright. What is missing is Apple's written permission, not one more condition |
| WSL is a fallback | It runs on the same computer. The terms are about the computer, so WSL changes nothing |
| xtool is the technical reference for Windows | xtool supports Windows **only through WSL** [project]. `xcross` 2.2.0 is the one that claims native Windows. It is AGPL-3.0: read it, copy nothing |
| Each framework gets exactly one of five classes | The five mix two questions: where it is built, and how it is accepted. The matrix gives one class, and a separate column for acceptance |
| A10's prebuilt archive serves "Windows and Linux" (`storekit2-contract.md`, route C) | It replaces the Swift compile, not the final link. The link still needs the SDK, so route C alone opens neither host |
| Rax-vPhone is only a boundary question | The Developer Program agreement also bars running **iOS** on devices that are not Apple's. W23 and W24 need to see that clause |

## Order of work, if the owner agrees

1. **The ruling** (licence matrix, §6). Everything on Windows depends on it.
2. **Correct what is said today**, whatever the ruling: `docs/IOS_DEPLOY.md:5`, `:144-164`, and `--cloud`. Small.
3. **D5** and the exit codes in D9. They are wrong on a Mac too, and testable on any host.
4. **D3**: check the kind of SDK, check that links resolve, record a digest. Useful on a Mac.
5. **The split build**, contract §5. Its one unknown is a single experiment.
6. D1, D2, D7 **only** if Apple permits linking on a PC, or for a Mac without Xcode's build system.

## Not assessed

- Anything on Windows. No machine is attached. D1, D4 and D7 are read from source.
- Whether a Rust app linked by `ld64.lld` runs on a phone, on any host. No record exists.
- Whether App Store Connect rejects a binary not linked by Xcode. It needs an account and an upload.
- `deploy/vphone.rs` against any real guest.

## Sources

- **[LLVM]** `llvmorg-22.1.8`: [`ToolChain.cpp`](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.8/clang/lib/Driver/ToolChain.cpp), [`Darwin.cpp`](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.8/clang/lib/Driver/ToolChains/Darwin.cpp), [`clang/CMakeLists.txt`](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.8/clang/CMakeLists.txt), [`lld/MachO/Driver.cpp`](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.8/lld/MachO/Driver.cpp), [`DriverDispatcher.cpp`](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.8/lld/Common/DriverDispatcher.cpp). The same version as the `rust-lld` installed here. Other versions were not read.
- **[Rust]** 1.98.1: [`link.rs`](https://github.com/rust-lang/rust/blob/1.98.1/compiler/rustc_codegen_ssa/src/back/link.rs), [`dist.rs`](https://github.com/rust-lang/rust/blob/1.98.1/src/bootstrap/src/core/build_steps/dist.rs), `std` as installed; [Cargo 0.99 fingerprint](https://github.com/rust-lang/cargo/blob/0.99.0/src/cargo/core/compiler/fingerprint/mod.rs). Scion's Cargo fork was not compared.
- **[Apple]** [`UIDesignRequiresCompatibility`](https://developer.apple.com/documentation/bundleresources/information-property-list/uidesignrequirescompatibility); the iOS 26.2 SDK in Xcode 26.3 on this Mac, listed but not copied.
- **[project]** [xtool](https://github.com/xtool-org/xtool) 1.27.0, [xcross](https://github.com/arxdeus/xcross/tree/v2.2.0) 2.2.0: their own documentation. Neither was run.
