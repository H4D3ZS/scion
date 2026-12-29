# Developing a Scion iOS app from a Windows PC

W23, 2026-12-29. Addendum W8. Target: **Windows 11, x64**. Scion was read at `0315fec`; five files in the checkout carried other people's uncommitted edits, so line
numbers are the committed ones. **Nothing here ran on Windows**, and nothing was built. Companions: [acceptance plan](WINDOWS_IOS_ACCEPTANCE_PLAN.md),
[toolchain contract](../phonycode/PHONYCODE_TOOLCHAIN_CONTRACT.md) (W21),
[remote Mac](../boundaries/REMOTE_MACOS_BUILD_PROVIDER_CONTRACT.md) (W24), [iPhone](../device-provider/SCION_IOS_DEVICE_PROVIDER_SPEC.md) (W22), [virtual target](../rax-vphone/RAX_VPHONE_INTEGRATION_CONTRACT.md).

**Labels.** `file:line` is Scion; `cli/` is `crates/scion-cli/src/`, `deploy/` is `crates/scion-ios-deploy/src/`. **[seen]** I ran a small check on this Mac.
**[Microsoft]**, **[Rust]**, **[project]** are listed at the end. **[inferred]** nothing here confirmed. *Exists* means the command is there today; everything else is a proposal.

## Result

1. **The daily loop looks possible without an Apple SDK on the PC.** A Mac builds and signs a development app once. The PC installs it, and from then on compiles
   each edit to WebAssembly and pushes it over the cable. Scion has almost all of this: `scion dev --device ios` attaches to a running app and builds only a `wasm32` guest. The one
   missing piece on Windows is a program called `iproxy` (§7). **[inferred]**: no run is on record.
2. **A Windows checkout of this repository is probably broken before the first build.** It holds 96 symbolic links and no `.gitattributes`. Without link support Git writes a
   48-byte text file where the Android runner's `classes.dex` should be, and Scion embeds it. With line-ending conversion, `scion sdk verify` refuses the runner. Both **[seen]** with Git on this Mac (§2).
3. **Two checks can pass on Windows without checking**: `scion check` looks for `/screens/` in paths written with `\`, and `scion doctor` takes a disk it cannot measure for an infinite one.
4. Linking for iOS on the PC stays **blocked** by the ruling. So does a virtual iPhone. No command below works around either.

## 1. What a PC can do

| Task | State | Why |
|---|---|---|
| Write, `cargo check`, host tests, `scion verify`, web preview | **not executed** | plain Rust; blocked by nothing but §2 and §3 |
| Android build and run | **not executed**; as read it fails (§3, W6) | |
| `cargo check --target aarch64-apple-ios` | **not executed** | Rust needs no SDK for it (W21). A crate with C code that wants Apple headers is *blocked* |
| Static library for iOS | **not executed** | W21's option B, still one experiment |
| Link, asset catalog, Swift, extensions | **blocked** on the PC | the licence. A Mac does them |
| Sign for iOS | **blocked** on the PC until counsel answers W21's question 4 | keys stay on the Mac. A15 has written the refusal |
| Build through a Mac | proposed | §5 |
| Install a Mac-built `.ipa`, read logs | code *exists*; **not executed** | W22. Today a signed `.ipa` is refused unless `--no-sign` is given (W22, D6), and `--launch --logs` fails after launching (D1) |
| Launch from the PC on iOS 17 and later | may be **blocked** | Apple's developer disk image may be needed, and W22 treats it as *blocked* on a PC. One library says there is a way without it. Tapping the icon needs none |
| Hot reload on an iPhone | code *exists* but for §7; **not executed** | |
| Virtual iPhone, Simulator | **blocked**; **unsupported** | the ruling; macOS only |
| Upload to Apple | W24 | licence matrix, §7 |

### Commands: what is there already

| The brief proposes | State | Decision |
|---|---|---|
| `scion doctor` | *exists*; off a Mac it asks only for the Android target (`cli/doctor.rs:324`) | extend (§4) |
| `scion devices` | *exists* as `scion devices --ios`. Without `--ios` it is `scion device list`, which cannot list an iPhone (`cli/main.rs`, `cmd_devices`) | make plain `scion devices` list everything |
| `scion dev --ios --device …` | *exists* as `scion dev --device ios` or `--device <host:port>`. **There is no `--ios`** (`cli/hot_dev.rs:53-71`) | keep the existing form; do not add a second spelling |
| `scion build --ios` | *exists*; it is `phonycode build` | add `--builder`, from W21. On a PC without one: *blocked*, which A15 has written; the text should name `remote-macos` once it exists |
| `scion ship --ios --builder remote-macos` | `scion ship --platform ios` *exists*; `--builder` does not | add the builder only. `--platform` is the spelling |
| `scion phonycode …`, `scion sdk import-ios` | *exist* | off a Mac, `import-ios` must answer *blocked*; it does not yet. `phonycode doctor` no longer exits 0 when not ready (A15: written, not built, `../../tooling/correctness-fixes.md`) |
| managing the Mac | new | W24's `scion provider …`. No second name for it (§5) |

## 2. The checkout itself

| Fault | Evidence | Fix |
|---|---|---|
| **R1. 96 symbolic links in Git**: 92 in `crates/scion-cli/bundled`, 2 in `crates/scion/bundled`, `CLAUDE.md`, and Finance's `tests/common` | **[seen]** with `core.symlinks=false`, `classes.dex` comes out as 48 bytes of text instead of 262,452 bytes | below |
| … `include_bytes!` puts that text in `scion.exe` (`cli/android_package.rs:25`) | it compiles without a word, and Android packages would carry it **[inferred]** | a compile-time assertion on the first bytes, `dex\n` and `PK` |
| … `tests/common` becomes a file | `scion-finance`'s tests cannot compile **[inferred]**; `docs/TESTING.md` already plans one shared harness | carry out that plan |
| **R2. No `.gitattributes`** | **[seen]** with `core.autocrlf=true` the runner's source digest is `34884d7e…`; `scion.lock` wants `f8bb28b6…`, which I reproduced from the plain files | `* text=auto eol=lf`, and `binary` for `dex`, `aar`, `png` and fonts |
| Names Windows forbids, or that differ only in case | none **[seen]**. The longest path is 115 characters | keep it so: one line in CI |

**For R1, replace the links by copies made by a script and compared in CI.** Developer Mode with `core.symlinks=true` also works, but then a correct build depends on a setting nobody sees.
This affects people who work **on** Scion, and every app that uses a Scion checkout, which is all of them today: a prebuilt SDK is not built yet.

## 3. Faults in `scion` on Windows

All read, none run there. The order is the order to fix them.

| # | Where | On Windows | Weight |
|---|---|---|---|
| W1 | `cli/check.rs:714` keeps `\` in the relative path; `is_ui_module`, `is_domain_crate`, `is_test_path` (`:1235-1256`) look for `/` | SCION009, 011 and 012 never match, and SCION010 loses its domain-crate half: **a pass that checked nothing**. Test files are judged as production code. Other modules already use `.replace('\\', "/")` | critical, one line |
| W2 | `cli/doctor.rs:262` runs `df`; on failure free space is infinite | `build:disk` always passes. `storage guard` does the opposite and refuses to start anything (`cli/storage/guard.rs:61`), which is safe but unusable | high |
| W3 | `cli/build_lock.rs`, `mod process` for non-Unix | ending a build ends `cargo` alone. `rustc` goes on, and `has_survivors` answers *no*, so the lock is released while files are still written | high |
| W4 | `cli/paths.rs:44` looks for `tool`, never `tool.exe` | installed tools are reported missing. `docs/BUILD_TOOLCHAIN.md` says so already | high |
| W5 | `deploy/lib.rs:89` | probes for a virtual iPhone on every listing | the ruling; [contract](../rax-vphone/RAX_VPHONE_INTEGRATION_CONTRACT.md), §6 |
| W6 | Android: SDK looked for under `Library/Android/sdk` and `Android/Sdk` (`cli/paths.rs:80`), not `%LOCALAPPDATA%\Android\Sdk`; `adb`, `aapt2`, `d8`, `apksigner`, the NDK's `clang` and `llvm-ar` without `.exe`, `.bat` or `.cmd` (`:128`, `:135`, `:173`, `:192`); `gradlew` (`cli/gradle.rs:86`) | no Android build | high |
| W7 | `zip`, `unzip` (`cli/release.rs`, `cli/ship.rs`; W21's D8) | the audit of a release `.ipa` cannot run. The `zip` crate is already a dependency | high |
| W8 | `cli/release_audit.rs`, the stand-in compiler is a shell script (W21's D10) | SCION016 is DEGRADED. Fails safely | medium |
| W9 | `cli/hot_dev.rs:857` needs `iproxy`; `:762` and `cli/devtools.rs:321` open pages with `xdg-open` | no USB reload; the dashboard does not open | medium, §7 |
| W10 | `cli/hot_dev.rs:287`, `:341` and `cli/verify.rs:2013` write paths into TOML with Rust's debug format | Backslashes survive. **A letter with a separate accent does not**: Rust writes `\u{301}`, which TOML rejects **[seen]**. A folder `é` typed as one character is fine. This fault is on every system | medium |
| W11 | `canonicalize` gives `\\?\C:\…`, which allows no `/` **[Microsoft]**. The lock, `verify` and the MCP workspace use it | odd paths in messages; tools that refuse them **[inferred]** | medium: one function that takes the prefix off when the path is short and ordinary |
| W12 | `HOME` is read before `USERPROFILE` (`cli/paths.rs:10`) | a shell that sets `HOME` gets a second `~/.scion`, with other locks **[inferred]** | medium: on Windows, `USERPROFILE` first |
| W13 | `fix` texts are for a Mac: `brew install`, `export ANDROID_HOME="$HOME/Library/…"` (`cli/doctor.rs:14`) | advice that cannot be followed | medium |
| W14 | `scion dev --token` puts the pairing token in the argument list (`cli/main.rs:937`) | other programs of that user can read it. True on every system. `refuse_secret_arguments` covers deploy and ship only | medium |

**None of W1 to W14 needs a PC to fix or to unit-test**: each has a pure function to pull out. Only a PC can show that they are fixed. A CI job on `windows-latest` with `cargo test -p scion-cli` would have found most
of them; there is none today. It costs CI minutes and nothing on this Mac. Recommended first.

## 4. Setup

```
winget install Rustlang.Rustup Git.Git
                                       Visual Studio Build Tools, "Desktop development with C++"
rustup target add aarch64-apple-ios wasm32-unknown-unknown aarch64-linux-android
scion doctor
```

Scion installs nothing by itself and prints the command. Checks to add, each with one of the six states (A12 proposes the field, `apple-distribution/diagnostics.md`):

| Id | *Passed* when | Otherwise |
|---|---|---|
| `windows:version` | Windows 11, x64 | *unsupported*; ARM64: *inconclusive*, never tried |
| `windows:linker` | `rustc` finds `link.exe` for its own host | *blocked*, the Build Tools workload by name |
| `windows:symlinks` | the checkout's `classes.dex` starts with `dex\n` | *failed*: R1 |
| `windows:line-endings` | the runner's digest equals the lock | *failed*: R2, not "tampered" |
| `windows:long-paths` | both conditions hold: the registry value and an aware program **[Microsoft]** | *passed* with a note while paths are short |
| `windows:apple-device-service` | `127.0.0.1:27015` answers | *blocked*: install Apple Devices from the Store. Test the **port**, not a service name: with the Store app there may be no service, only a process **[project]** |
| `ios:rust-target`, `ios:wasm-target` | installed | *blocked*, the `rustup` line |
| `ios:sdk`, `ios:virtual` | never | *blocked*, with the ruling. Not a missing tool, so no `fix` |
| `ios:remote-mac` | §5's check passed within a day | *not executed*, or *blocked* with the reason |

`doctor` must not fail a PC for lacking what the licence keeps on a Mac. It ends with one sentence for each goal: *web, Android, iPhone with a Mac*: ready or not, and the next step.

**SDK and dependency validation.** The PC never holds an Apple SDK, so it validates the Mac's by identity: name, build and digest from the Mac's answer against the project's pin (W21 §6). Different: *blocked*,
both shown. Crates: `cargo metadata --locked` for `aarch64-apple-ios` lists those with a C build step before anything is sent.

### Files, caches, paths

| Rule | |
|---|---|
| Root | `%USERPROFILE%\.scion`. Propose `SCION_HOME`, which does not exist: with it, all caches fit on a Dev Drive (`D:\scion`). `CARGO_TARGET_DIR` moves only the artifacts |
| Dev Drive | recommend, never require. Build 22621.2338 or later, 50 GB, administrator rights; Microsoft names the Cargo cache as a use **[Microsoft]**. Any speed gain is **not measured** |
| Antivirus | do not tell people to switch it off or to exclude folders |
| Long paths | below 260 characters without any setting: short cache roots, package names not doubled, tested with a 60-character project path |
| Spaces, Unicode | every path goes through `Command::arg` or an environment variable of its own. Never a joined string: that rules out `RUSTFLAGS`, which splits at whitespace **[Rust]**, in favour of `CARGO_ENCODED_RUSTFLAGS`. TOML through a TOML writer (W10) |
| Comparison | ignore ASCII case, both separators. Windows treats a name as opaque units **[Microsoft]**, so two spellings of `é` are two folders. Never normalise a name on disk |
| Batch files | `d8.bat`, `apksigner.bat` go through `cmd.exe`, which parses arguments its own way **[Rust]**. Pass paths, never text a user typed |
| Files in use | a running `.exe` or a mapped file cannot be replaced or removed. Rename to a trash directory, retry, then report the holder; never *passed* with files left |
| Test matrix | `C:\Users\Ana Sørensen\Projekte\日本語 app\`, a decomposed `é`, 200 characters, another drive |

**Reproducible caches.** A key is: source tree id from Git (§5), `Cargo.lock`, features, profile, target, `rustc -vV`, Scion version. No user name, drive letter or time. A PC and a Mac are different builders, so
their caches are never shared, and W21's claim stays as it is: same inputs, same builder, same digest before signing.

**Incremental compilation.** The existing profile is right for a PC. Two rules: an editor and `scion` must agree on target directory and flags, or each throws away the other's work; and the
`wasm32` guest keeps its own directory (*exists*, `cli/build_cache.rs`). Times on Windows are **not measured**. Report compile, transfer and apply apart, as `scion dev` does already.

**Process control (W3).** Start each build in a job object. Children join it by default, and with `KILL_ON_JOB_CLOSE` they end when `scion` does, however it dies **[Microsoft]**. `scion-cli` forbids `unsafe`, so this needs a small audited crate with a
safe interface. The same goes for free disk space (W2) and stored secrets.

### Secrets

| Secret | On the PC? | Where |
|---|---|---|
| Apple signing key, `.p12`, profile | **no** | the Mac. The PC sends the *name* of an identity |
| SSH key to the Mac | yes | Windows' `ssh-agent`, which stores it for the Windows account; the service is disabled by default **[Microsoft]**. `doctor` gives the command |
| App Store Connect key | **no** (W24 §7) | the Mac, which hands out short read-only tokens |
| Android keystore password | yes | Credential Manager |
| Pairing token for hot reload | yes, one session | made by Scion, kept in memory. Not needed over USB |

- Credential Manager: generic credentials, `CRED_PERSIST_LOCAL_MACHINE`, not `ENTERPRISE`, which roams. **It holds 2,560 bytes at most [Microsoft]**: a password fits, a `.p12` file does not.
- It guards against other users and a stolen disk, not against another program of the same user. Say that.
- Order: `<NAME>`, `<NAME>_FILE` (both *exist*, `cli/signing.rs:336`), then the store. `scion secret set <name>` asks without echo. Never an argument, also not `--token` (W14).

## 5. A Mac as the builder

**W24's [provider contract](../boundaries/REMOTE_MACOS_BUILD_PROVIDER_CONTRACT.md) decides** the protocol, who may own the Mac, the two accounts, keys and permissions. This is only what the developer at the PC does and sees.

```
scion provider add studio ana@mac-studio.local --kind own     the user types the fingerprint read on the Mac
scion provider probe studio                                   versions, Xcode, SDK identity, disk, identities by name
scion build --ios --builder remote-macos                      or  [build] ios_builder = "remote-macos"  in scion.toml
```

| Step | Rule |
|---|---|
| Transport | the `ssh.exe` that comes with Windows. **Name it by its full path**: Git brings another one, which does not use Windows' agent **[inferred]** |
| **Send Git objects, not files** | W24 sends a bundle of one commit. For a development build with unsaved work in the tree, make that commit with a private index file; the receipt says `dirty: true`, and a store build refuses it. Path dependencies outside the repository, such as the Scion checkout, need their own bundles. The clean filter turns CRLF into LF, modes and links survive, and R1 and R2 cannot reach the Mac. The user's index, branches and stash are not touched |
| Before sending | list new and changed files. A key among them is *failed*, by name (W24) |
| Job | named by the digest of commit, lock file and options, so asking twice gives the same job and not two builds |
| While it runs | the same event lines as a local build. A Mac path in a message is turned back into the PC's |
| Artefact | arrives under a temporary name; the PC computes its SHA-256, compares, then renames. Different: *failed*, file removed |
| Checked on the PC | digest, the receipt's signature, the symbols' UUIDs (W24), and also bundle id, platform and SDK version in the binary, profile expiry, that this iPhone is in the profile (`allows_device`, *exists*), SCION016 for a release (after W7) |
| Connection lost | *inconclusive*; asking the Mac by the job's digest settles it. Nothing is built again unasked |
| Kept | the last three artefacts of each app, with receipts and symbols. The Mac deletes a job after the PC has confirmed every digest |

An `.ipa` with a development profile lies on the PC while it is being installed. W24 reads holding one as acceptable, because Apple's own Transporter for Windows takes an `.ipa`, and signing there as still blocked. Neither is legal advice.

## 6. Choosing a device, logs, pictures

`scion devices` prints one table for iPhone and Android: name, system, cable or Wi-Fi, status in words, next step. **The virtual class is one line: *blocked*.**

| Situation | Says |
|---|---|
| No answer on port 27015 | *blocked*: Apple Devices is not installed or not running |
| Plugged in, not trusted | *blocked*: unlock the phone and tap Trust |
| Two iPhones | asks, or `--target <name>`, as `scion deploy` has it. `scion dev --device <name>` would take a name for a host address (`cli/hot_dev.rs:57`). The choice is kept for the project, on this PC only |
| Phone not in the profile, or profile expired | *blocked* **before** the transfer (W22 §7), with the device number and where to add it, or the date |

- **Selection never crosses classes.** No iPhone means *blocked*, not another target.
- **Logs**: *exist* (`deploy/device.rs`, `stream_logs`), and are not usable together with `--launch` until W22's D1 is fixed. A phone's log names other apps and people. Filter by the app by default, and save only what the filter kept.
- **Screenshots of a real iPhone: *unsupported* today** (`deploy/target.rs:232`), and the usual service may need the disk image. Propose a picture **of the app's own window**, taken in the app by a debug build and sent over
  the DevTools socket. No disk image, no Apple program on the PC. It shows neither status bar nor keyboard, so the file and the receipt say `in-app`. It cannot support a claim about safe areas.
- Pairing, trust, Developer Mode and the disk image belong to W22.

## 7. Hot reload on an iPhone

```
Mac, once:   development build with `hot-reload`, profile `ios-deploy`, signed    -> .ipa + receipt
PC:          install it. Tap the icon.
             scion dev --device ios
                 cargo build --target wasm32-unknown-unknown      no Apple SDK, no linker of Apple's
                 port 9339 on the phone's loopback, over the cable
                 push the module; state, routes and scroll positions stay
```

| Part | State |
|---|---|
| Attaching without building the app | *exists*: `--device ios` only prints what to install (`cli/hot_dev.rs`, `run`) |
| Guest build and push | *exists* |
| Reaching the phone | needs `iproxy` (`:857`). **Replace it with `idevice`**, already linked into `scion`: its provider has `connect(port)`, and the connection gives up its socket (W22's `port.forward`; 0.1.68, `provider.rs:33`, `lib.rs:246`). Fixes the Mac too, where `iproxy` is an extra install |
| Launching | not needed: tap the icon. So the disk image is not needed either **[inferred]** |
| Wi-Fi | The provider's own Wi-Fi route is *blocked* until its library checks the phone's certificate (W22 §8). `scion dev --host` is another route: it *exists*, with a token of 16 characters or more and an address given in the app's environment. An app started by a tap has no such environment, so **over the cable is the way** |

**When the Mac is needed again.** The guest replaces Rust UI code only. A new SDK module, plugin, permission, icon, Scion version or Cargo feature changes the native app. The receipt gets
a `native_fingerprint` of `Cargo.lock`, `scion.toml`, features and Scion version. `scion dev` compares it at start and on every save, and says "this change needs a new build on studio" instead of reloading
something that cannot work. The app must report the same fingerprint in its `hello` message, else it is *inconclusive* which app is attached.

- The development app contains an interpreter. SCION016 keeps it out of every release, unchanged.
- What was seen in a guest is **evidence about the guest**. A release is compiled ahead of time. Acceptance runs on the Mac-built app.
- `scion go` also works from a PC on paper. It listens on every interface unless `--host` is given (`cli/go.rs`, `bind_address`), so Windows will ask about its firewall. Give the PC's own address by default.

## 8. What went wrong

`scion doctor` for before, `scion diagnose` for after (*both exist*). Windows needs signatures for:

| Symptom | Id | Says |
|---|---|---|
| `linker 'link.exe' not found` | `windows.no-msvc` | the Build Tools workload |
| `linker 'cc'`, or an undefined framework, with `aarch64-apple-ios` | `ios.link-on-windows` | *blocked*: "the PC does not link for iOS. Use `--builder remote-macos`". **Not** "install an SDK" |
| Missing header in a `-sys` crate for iOS | `ios.c-crate-needs-sdk` | the crate, and that the Mac must compile it |
| Path too long; file in use; access denied | `windows.path-too-long`, `windows.file-in-use` | the path, the program that holds it |
| Exit 0 and no artefact | `build.no-artifact` | *inconclusive*. Never *passed* |

**Signing.** The PC reads, and does not sign: from a `.ipa` it can tell team, certificate name and expiry, profile kind and expiry, devices, entitlements, and whether they agree. The parser *exists* and is plain Rust
(`cli/signing.rs`, `deploy/signing.rs`). What a PC cannot tell is always listed: *that Apple accepts it*, *that it starts*. A12's table has the messages.

`scion diagnose --save` collects versions, states and the filtered log. It leaves out user name, computer name, device number and tokens.

## 9. Editors

One contract for VS Code, VSCodium-Rust, Daedalus Studio and others. What each one needs is **unknown to me**; their maintainers must confirm it.

| | |
|---|---|
| Form | `scion ide --stdio`: W21's lines, the same six states. No port, no logic in the extension |
| Reads | `capabilities`, `doctor`, `devices`, `project` (packages, entry, builders), `explain <diagnosis>` |
| Acts | `build`, `install`, `attach` (hot reload), `logs`, `picture`, `cancel`. Each names device and builder; nothing is picked silently |
| Pushes | device changes, build events, state of the reload session |
| Shows | **the state's word**. *Blocked* and *not executed* are never green, and never just hidden |
| Compiler errors | Cargo's JSON messages, with paths as the editor opened them |
| Code analysis | `rust-analyzer` with target `aarch64-apple-ios` and a target directory of its own, because it does not take Scion's lock |
| Trust | an untrusted folder gets the reads that start no project code. Building runs build scripts |
| Agents | `scion mcp` *exists* and stays the interface for agents. Both call the same functions |

Debugging with breakpoints on an iPhone from a PC is **not assessed**: it needs the disk image and a debugger (W22). Offer logs and the DevTools view first.

## 10. Order of work

| | What | Can be done on this Mac | Proof |
|---|---|---|---|
| 1 | R1, R2, W1, W4, and a Windows CI job | written, unit-tested | the CI job |
| 2 | The virtual-target gate | yes | host tests |
| 3 | W2, W3, W7, W10 to W14; `doctor` rows | written, unit-tested | CI, then a PC |
| 4 | Port forwarding through `idevice` | yes, with an iPhone | a phone on this Mac first, then on a PC |
| 5 | `remote-macos`, PC side against a stand-in Mac | yes | W24's tests 1 to 6; then two computers |
| 6 | `native_fingerprint`; in-app picture | yes | a phone |
| 7 | `scion ide --stdio` | yes | one editor |
| 8 | Android on Windows (W6) | in part | a PC |

Steps 1 and 2 are worth doing whatever becomes of iOS on Windows.

## Where the brief is wrong

| It says | I found |
|---|---|
| `scion devices` and `scion dev --ios --device …` are proposals | both exist in another spelling (§1). A second one would be the duplicate it warns about |
| Hot reload is one item in a list | it is the centre: it lets the PC compile every edit without Apple's SDK |
| The virtual provider is a future thing to specify | a client for it is already in the product and active by default |

## Not assessed

Anything on Windows. Compile and reload times. Whether every `scion-cli` dependency builds there. `idevice` against Apple's software for Windows. Company policies that forbid Developer Mode, the Store or SSH. Windows on ARM.

## Sources

- **[seen]**, at `0315fec`: `git -c core.symlinks=false checkout-index`, the same with `core.autocrlf=true`, the lock file's digest computed again in Python, `tomllib` for W10. They show what **Git and TOML** do with those settings, not what a PC does. Whether a given PC has those settings depends on its installation.
- **[Microsoft]**: [maximum path length](https://learn.microsoft.com/en-us/windows/win32/fileio/maximum-file-path-limitation), [Dev Drive](https://learn.microsoft.com/en-us/windows/dev-drive/), [credentials](https://learn.microsoft.com/en-us/windows/win32/api/wincred/ns-wincred-credentialw), [job objects](https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects), [OpenSSH keys](https://learn.microsoft.com/en-us/windows-server/administration/openssh/openssh_keymanagement).
- **[Rust]**: `core::fmt` and `std::process` of the installed toolchain; [Cargo's environment variables](https://doc.rust-lang.org/cargo/reference/environment-variables.html); `idevice` 0.1.68 as downloaded.
- **[project]**: [restorekit #84](https://github.com/fcjr/restorekit/pull/84), on Apple Devices holding the port without a service. From a search summary. No Apple page on this was found.
