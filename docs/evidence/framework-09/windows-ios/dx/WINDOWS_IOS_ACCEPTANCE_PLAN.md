# Acceptance plan: iOS apps developed on Windows

W23, 2026-12-29. Addendum W9. Scion was read at `0315fec`. **This is a plan. Nothing in it has run**: no Windows PC and no iPhone is attached to this Mac.
Companions: [developer experience](windows-dx.md), [virtual target](../rax-vphone/RAX_VPHONE_INTEGRATION_CONTRACT.md), [toolchain contract](../phonycode/PHONYCODE_TOOLCHAIN_CONTRACT.md),
[remote Mac](../boundaries/REMOTE_MACOS_BUILD_PROVIDER_CONTRACT.md) (W24), [iPhone](../device-provider/SCION_IOS_DEVICE_PROVIDER_SPEC.md) (W22).
W22 §12 tests the provider itself. This plan tests apps, and starts after W22's rows 1 to 5 passed on a Mac.

## 1. Four statements that no result may cross

1. **No Windows verification may be claimed from macOS tests.** A pass on a Mac, or a unit test of Windows logic on a Mac, is a pass *there*. A Windows row passes on Windows 11 x64.
2. **No device frame rate may be claimed from a virtual device**, nor from a Simulator, a web preview, a headless run or a hot-reload guest. Frame rates come from an iPhone, with a release-type build.
3. **A virtual iPhone fills no physical row**, whatever becomes of the ruling. A mock provider fills no row but its own.
4. **What the Mac built, the Mac built.** "Built from Windows" means that a PC asked and a Mac linked. No report may say that Windows compiled or linked an iOS app.

## 2. Four tracks

| Track | Question | Runs on | Now |
|---|---|---|---|
| **W** Windows compilation | does the PC compile, test and drive a build? | Windows 11 x64 | **not executed** |
| **D** Physical device | does an iPhone, attached to the PC, install and run it? | PC and iPhone | **not executed** |
| **V** Virtual device | does it draw on a virtual iPhone? | nothing | **blocked**: the owner's ruling |
| **M** macOS distribution | will Apple take it? | a Mac with Xcode | **not executed** for this plan |

The tracks are independent. **There is no overall "Windows iOS: passed"**, only four answers. A track's state is that of its first row that is: failed, inconclusive, blocked, unsupported, not executed, passed (W21, §2).

The states are the project's six: passed, failed, unsupported, not executed, blocked, inconclusive. *Not executed* means it may be run and was not. *Blocked* means it may not, or cannot, and says what is missing.

## 3. The apps, in order

| | App | Why | May start when |
|---|---|---|---|
| 1 | `hello-lippie` | the smallest: one screen, a tap | the preconditions in §4 |
| 2 | `scion-finance` | 26 screens, passcode, forms, storage | app 1 passed W and D |
| 3 | `scion-travel` | 26 screens, pictures, map, long lists | app 1 passed W and D |

**Finance does not pass its own headless audit today**: P7's verdict is "Finance no", with six routes failing (`docs/SCION_FRAMEWORK_08_4_COMPLETION_REPORT.md`). That is not a Windows fault. Record the headless result of the same
commit first. A fault that is in it is *known*, one that is not is *new on this path*. Known faults still fail the row; they only keep Windows from being blamed.

## 4. Preconditions

| | Needed | Now |
|---|---|---|
| P1 | a PC: Windows 11 x64, administrator once for setup | **blocked**: none attached |
| P2 | an iPhone, unlocked, trusted by that PC, Developer Mode on; its number in the profile | **blocked**: none attached |
| P3 | a Mac the developer owns or leases alone (W24 §2), with a current Xcode, reachable by SSH from the PC | this Mac could be it; remote login and power are the owner's decision |
| P4 | a development certificate and profile, on the Mac | the owner's; not looked at |
| P5 | a checkout that is whole on Windows | *failed* as read: links and line endings (DX §2) |
| P6 | the gate for virtual targets is in the code | *failed*: the client is active (contract §6) |
| P7 | counsel's answer on storing and installing a development profile from a PC | open. W24's reading: acceptable to hold |

P5 and P6 come first and need neither PC nor phone.

## 5. The matrix

Each row is run for each app, unless it names one. "Evidence" is what must be on file for *passed*.

### W. Windows compilation

| # | Row | Evidence | Now |
|---|---|---|---|
| W1 | Clone, `scion doctor` | full JSON; every state right against the PC as found by hand | not executed |
| W2 | The same in `C:\Users\Ana Sørensen\Projekte\日本語 app`, and on a Dev Drive | as W1, and W3 to W5 repeated there | not executed |
| W3 | Host tests of the app and of `scion-cli` | counts of discovered, run, failed, ignored. Zero run is not a pass | not executed |
| W4 | `scion check --strict` **finds a planted fault** in a screen and in a domain crate | the diagnostics | not executed; as read it would miss both |
| W5 | `scion verify` | JSON; same routes and findings as the Mac at that commit, or the difference explained | not executed |
| W6 | `cargo check` for `aarch64-apple-ios` | exit 0, no Apple file on the PC | not executed |
| W7 | Static library for iOS, linked by the Mac (W21's experiment) | the library's digest on both sides; the Mac's link log | not executed |
| W8 | **Linking on the PC is refused**, even with an SDK path set | state *blocked*, `sdk-host-not-permitted`; no linker process started | not executed |
| W9 | Build through the Mac | receipt with a valid signature; digest and symbol UUIDs checked on the PC; the source commit is the one on the PC | not executed |
| W10 | The connection is cut during W9 | *inconclusive*, then settled by the job's digest; one build on the Mac, not two | not executed |
| W11 | Local build ended with Ctrl+C, and by killing `scion` | no `cargo` or `rustc` left after 5 s; the next build gets the lock | not executed |
| W12 | Disk below the reserve | refused with a number, not with "could not be measured" | not executed |

*The refusal in W8 is a pass of the row "is refused".* It does not turn linking on Windows into anything but *blocked*.

### D. Physical device, attached to the PC

| # | Row | Evidence | Now |
|---|---|---|---|
| D1 | Discovery: phone absent, locked, untrusted, ready | four outputs; the first three *blocked*, with the right next step | not executed |
| D2 | **Installation** of the Mac-built `.ipa` | the phone lists the bundle id and version; digest equal to the receipt's | not executed |
| D3 | Refused before the transfer: expired profile, phone not in it, changed file | *blocked*, *blocked*, *failed* (W22 §7) | not executed |
| D4 | **Launch** by tapping the icon | first screen seen, on video with a clock | not executed |
| D5 | Launch from the PC | process id, alive after 2 s | not executed. **Blocked** if it turns out to need the disk image (W22 §6) |
| D6 | **Rendering**: every declared route, light and dark, text at 100 % and the largest size | pictures from the phone itself; the route's name from the tree beside each. In-app pictures count, marked as such, except for safe area and keyboard | not executed |
| D7 | **Navigation**: tabs, push, back gesture, sheet, deep link cold and running | video; the route shown after each step | not executed |
| D8 | **Logs** for 10 minutes, cable pulled once | after W22's D1 is fixed; the break is reported as *inconclusive*; no other app's lines in the saved file | not executed |
| D9 | **Hot reload** over the cable: 20 edits of text, layout and state | log with compile, transfer, apply; state kept; no build on the Mac in that time | not executed |
| D10 | An edit that hot reload cannot take: a new SDK module | it says so and names the Mac; the old code still runs | not executed |
| D11 | A compile error, then a panic, in a reload | shown on PC and phone with file and line; the previous code runs | not executed |
| D12 | **Lifecycle**: background, return, lock, low memory, terminated and reopened, a call | events in order; what must survive did. Finance: passcode asked again | not executed |
| D13 | **Failure reporting**: a crash at start | *failed*, `app-exited`, and the crash's first line. Not "launched" | not executed |
| D14 | Uninstall | no longer listed | **unsupported** today (`crates/scion-ios-deploy/src/target.rs:218`) |
| D15 | Frame rate | **not in this plan.** It belongs to `benchmarks/compare`, a release-type build on an iPhone. The PC only carries the cable, so if it is run here the host is recorded | not executed |

D2 to D8, D12 and D13 use the Mac-built app **before** any hot reload. A guest is interpreted; it proves D9 to D11 and nothing else.

### V. Virtual device

| # | Row | Now |
|---|---|---|
| V1 | Every operation answers *blocked*; no process, no connection (contract, R1 to R4) | not executed. **The only V row that may run**, on any host |
| V2 | Installation, launch, rendering, navigation, logs, hot reload, lifecycle, failure reporting: `hello-lippie`, Finance, Travel | **blocked**, all of them: `virtual-ios-not-authorized` |
| V3 | **AMD RX 9060 XT**: does the graphics path draw correctly on the owner's card? | **blocked** pending the ruling. No driver, renderer or library is to be tried meanwhile, not in part either |
| V4 | Frame rate on a virtual device | **unsupported**: it answers no question about an iPhone |

If V is ever opened, V3 comes before V2, needs its own plan, and its result is about that card and driver only. The public project reports tests "on NVIDIA only", so there is no evidence for AMD to start from.

### M. macOS distribution

| # | Row | Evidence | Now |
|---|---|---|---|
| M1 | `scion ship` of the commit the PC developed | signed `.ipa`, SCION016 with digests, SDK version in the binary | not executed |
| M2 | Apple's validation | Apple's answer | not executed; needs the owner's account |
| M3 | Upload, TestFlight, install from TestFlight | build number, and the app opening | not executed; **each upload needs the owner's approval** |
| M4 | Upload asked for from the PC, done by the Mac with its key | W24's contract §7 and §10 | not executed; needs the owner's signed permission |

**D does not imply M.** A development profile, an app that runs, and no complaint from the phone say nothing about the store. M does not imply D either.

## 6. How a run is recorded

One JSON file for each row and app, in `acceptance/`, beside its pictures and logs, with a SHA-256 of each:

```json
{ "row": "D7", "app": "hello-lippie", "state": "not-executed", "reason": "no iPhone attached",
  "evidence": "device", "source": { "commit": "<id>", "dirty": false },
  "host": { "os": "Windows 11", "build": "<n>", "arch": "x86_64", "filesystem": "NTFS" },
  "builder": { "kind": "remote-macos", "xcode": "<v>", "sdk": "<name, build>" },
  "target": { "class": "physical", "product": "<type>", "os": "<version>" },
  "artifact_sha256": "<…>", "receipt": "<file>", "by": "<role>", "at": "<UTC>", "files": [] }
```

- `host.os` is read from the system and never typed in. **A W or D record whose host is not Windows is *not executed***, whatever it says. This is statement 1 as a check.
- `target.class` is `physical` for every D row. That is statements 2 and 3 as a check.
- A clean commit, or no pass. The binary must match the receipt.
- No device number, name, computer name or home directory. Look at pictures and video before keeping them: a phone shows notifications.
- *Failed* and *inconclusive* runs stay on file. A row passes when its **last three runs** in a row did, on two days. Fewer: *inconclusive*.
- Whoever wrote the code does not sign the row. A20 reads the records and changes none.

## 7. What may be said when

| Rows passed | Sentence allowed |
|---|---|
| none (today) | "Scion has contracts and a plan for developing iOS apps on Windows. Nothing has been run on Windows." |
| W1 to W6 | "Scion's host tools work on Windows 11 x64." No mention of iPhones |
| and W9, D1 to D4, for app 1 | "An app built by a Mac on request from a PC was installed on an iPhone from that PC", naming model and versions |
| and D6 to D13, for all three apps | "Scion apps can be developed on Windows with an iPhone and a Mac that builds." **The Mac is in the sentence, always** |
| and M1 to M3 | "… and were accepted by TestFlight", with the build number |
| any V row but V1 | nothing |

`docs/IOS_DEPLOY.md` and the release notes use these sentences.

## 8. What stops this, in order

1. P5 and P6: code changes, possible now, no hardware.
2. P1 and P2: a PC and an iPhone. Every W and D row waits for them.
3. P7, and the terms of the disk image: W22's questions 2 and 3, for counsel. They can take D2 or D5 away.
4. V: the legal review. **No work in this plan waits for it**, and none of it may be used to hurry it.
