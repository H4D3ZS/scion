# Rax-vPhone: contract for an external virtual iPhone

**Version 0.1, proposed.** W23, 2026-12-29. Scion was read at `0315fec`. Nothing was built, started or connected to.

**Current answer to every operation in this document: *blocked*.** The owner ruled that virtual iOS execution waits for qualified
legal review (`docs/SCION_FRAMEWORK_08_4_COMPLETION_REPORT.md`, "Owner rulings received"). This document describes an interface. It is not a
plan to run iOS, and it gives no permission to.

**Labels.** `file:line` is Scion at that commit; `deploy/` is `crates/scion-ios-deploy/src/`, `cli/` is `crates/scion-cli/src/`.
**[project]** is a public README. **[inferred]** is reasoning that nothing here confirmed. Everything named as an interface is a proposal
unless marked *exists*.

## Result

1. **Scion does today what the ruling blocks.** `VPhoneProvider` is in every device listing, every deploy and three MCP tools. It opens a socket to
   `127.0.0.1:1339` without being asked, and an app goes to a virtual iPhone by default when one answers and no USB iPhone is attached (§6). A document
   does not block that. A code change does, and it comes before any provider work.
2. The contract has two parts: what every iOS target shares (§3), and what only a virtual one has (§4). W22's [physical provider](../device-provider/SCION_IOS_DEVICE_PROVIDER_SPEC.md) confirms §3
   and adds four points, taken over below.
3. The gate is **in Scion, before the provider is started** (§2). So a provider cannot unblock itself, and no user setting can.
4. "Scion needs no change if execution is authorized" holds for commands, types, protocol and receipts. It cannot hold for the gate itself: **one reviewed row
   changes**. If nothing had to change, there would be no wall.

## 1. What is excluded, and what separation does not do

W21 quotes the clause ([licence matrix](../phonycode/APPLE_SDK_AND_LICENSE_BOUNDARY_MATRIX.md), §1). PLA §2.6: "not to install, use or run iOS … and
Provisioning Profiles on or in connection with devices other than Apple-branded products, **or to enable others to do so**". That is an engineer's reading, not legal advice.

**Running the provider as a separate program does not establish licence compliance.** Separation keeps two code bases, two licences and two
crash domains apart. The clause is about the device iOS runs on, and about enabling others. A process boundary changes neither.

| Excluded, now and as future work | |
|---|---|
| Protection bypass, jailbreak, patched firmware | not requested, not carried, not documented |
| Firmware, IPSW, ROM, disk image: download, creation, path, link | Scion has no field for any of them |
| Apple ID sign-in, anisette, device identity, attestation | no operation, no pass-through |
| App Store apps, encrypted apps | a provider takes only an app the developer built |
| Code from Rax-vPhone, ChefKiss, QEMU, `reims_vgpu_c.dll` | none read, linked, bundled or started |

A provider that offers one of these keeps it on its own side. The protocol has no pass-through call: an operation that is not in §3 or §4 is *unsupported*.

## 2. The gate

```
command -> policy -> host -> registered provider -> handshake -> capability -> target state -> operation
              |
              +-- blocked: virtual-ios-not-authorized   (today, always, for every operation)
```

The first step that says no gives the answer. **No provider process is started, no socket opened, no provider file read, before policy passes.**

```rust
/// Whether a class of target may be used at all. A row changes only in a commit that cites the ruling.
struct TargetPolicy {
    class: TargetClass,            // Physical | AppleSimulator | Virtual
    decision: Decision,            // Permitted | Blocked { code, text, ruling }
}
```

- `Virtual` is `Blocked`, ruling "owner, 2026-12-29". There is **no flag, environment variable or `scion.toml` key** that changes it. A test must assert this.
- It applies on **every** host. The ruling says "virtual iOS execution" without naming one, and the clause leaves a virtual iPhone on a Mac unclear. Question 1 in §9.
- Xcode's Simulator is another class: Apple's own tool, on a Mac. It is not affected.
- When a ruling arrives it may be conditional (hosts, device models, purposes). `Decision` then gains `PermittedWhen`. That is a new contract version, on purpose.

**What the user sees**, for example from `scion run --ios --target virtual`:

```
blocked: virtual iOS execution is not authorized (virtual-ios-not-authorized)
  Scion does not run iOS on a virtual device while the licence question is under review.
  Nothing was started. Use an iPhone (--target usb), or `scion verify` for layout.
```

## 3. Shared with every iOS target, confirmed by W22

The seam *exists*: `IosTargetProvider`, `IosTarget`, `select_target` (`deploy/target.rs:104`, `:84`, `:323`). Keep it. Both kinds of target need these changes. **They touch one trait, so one owner makes them in one change** (W22 §11).

### Six states

As in W21's contract, §2: **passed · failed · unsupported · not executed · blocked · inconclusive**. Unknown means inconclusive. The state is in the result, not in the exit
code. Today the trait returns `Result<(), DeployError>`, which can say two of the six. Replace it:

```rust
struct Outcome<T> {
    state: State,
    value: Option<T>,              // Some for passed; may be Some for inconclusive
    reason: Option<Reason>,        // required unless passed: stable code, text, fix
    evidence: EvidenceClass,       // device | apple-simulator | virtual | mock
}
```

`evidence` is set by Scion from the provider's registration, never by the provider. **A mock's *passed* is a *passed* of class `mock`**, and no report may drop the class.

### Target

| Field | Rule | Today |
|---|---|---|
| `provider`, `target` | together they are the identity. An id is opaque and stable across restarts | one `id`; for a virtual target it can be the socket address (`deploy/vphone.rs:418`) |
| `class` | `physical`, `apple-simulator`, `virtual` | `IosTargetKind` mixes class and cable (`usb`, `wifi`). Make the cable a field |
| `os_version`, `product_type` | what the target said, or **absent** | a silent target becomes `iPhone17,1` (`deploy/vphone.rs:392`) |
| `transport` | `usb`, `network`; absent for a virtual target (W22) | part of the kind |
| `status` | `available`, `starting`, `locked`, `unpaired`, `off`, `unknown` | a silent target becomes `ready` (`:403`) |
| `operations` | state and reason for **each** operation | four booleans (`deploy/target.rs:70`) that cannot say why |

### Operations

| Operation | Input | *Passed* means | Must not pass when |
|---|---|---|---|
| `targets.list` | — | the provider answered; the list may be empty | the provider is absent, or the gate is shut |
| `app.install` | `.ipa` path, its SHA-256, bundle id | the target lists that bundle id at that version afterwards | only the transfer ended |
| `app.uninstall` | bundle id, and `confirm`, the text the user agreed to (W22) | it is no longer listed | the call returned |
| `app.launch` | bundle id, arguments, environment | a process id above 0 came back **and** the process lived for 2 s | the id is 0 or missing. If the route cannot list processes: *inconclusive*, `launch-unconfirmed` (W22) |
| `app.terminate` | bundle id | the process is gone | |
| `logs.stream` | bundle id, since, limit | the limit or the caller ended it | the connection broke: *inconclusive*, with what was read |
| `screenshot` | output path | a file that decodes, with its size in pixels and its digest | the file is empty or one colour throughout: *inconclusive* |
| `port.forward` | port on the target | the local port accepts connections | hot reload needs this. New; today `iproxy` or `adb` by hand (`cli/hot_dev.rs:849`) |

- **Environment values are secrets until shown otherwise** (`SCION_DEV_TOKEN` is one). They never enter an event, a log line or a receipt.
- **`class` is what the provider believes, not a proof** (W22). A virtual iPhone can be forwarded to the socket where real ones appear, so release evidence of class `device` also needs a person's word that they held the phone.
- W22's line between two states: *blocked* is something missing that a person can supply; *failed* is a file that contradicts itself, or a target that was asked and said no.
- Paths are absolute and native. Digests are computed by both sides; a difference is *failed*, `artifact-changed`.
- Cancelling before work began is *not executed*; after that, *inconclusive*.

### Choosing a target

Today's order prefers one USB iPhone, then one virtual iPhone, then a Simulator (`deploy/target.rs:333-365`). The rule should be: **a virtual target is never a default.** It is
used only when named by id or by `--target virtual`, and with the gate shut it is refused before the list is even read. A physical iPhone
and a virtual one are not substitutes, in either direction. A virtual result must never fill a physical row.

### Reason codes, first set

Shared: `provider-absent`, `provider-version`, `target-not-found`, `target-ambiguous`, `target-locked`, `artifact-changed`, `app-not-installed`, `app-exited`, `connection-lost`, `timeout`, `operation-unknown`.
Physical only (W22 owns): pairing, trust, Developer Mode, disk image, profile. Virtual only: `virtual-ios-not-authorized`, `target-start-failed`, `host-not-capable`.

## 4. Only a virtual target

**Every row answers *blocked*, `virtual-ios-not-authorized`.** The last column is what the word would mean later, so that it is not chosen in a hurry.

| Operation | Now | Would mean *passed* |
|---|---|---|
| `provider.hello` | blocked | one common contract version |
| `provider.capabilities` | blocked | a state and reason for each operation, the host's limits included |
| `targets.list` | blocked | as §3 |
| `target.start` | blocked | `status` reached `available` within the time the caller gave |
| `target.stop` | blocked | no process of the target is left |
| `app.install`, `app.uninstall`, `app.launch`, `app.terminate` | blocked | as §3 |
| `logs.stream`, `screenshot`, `port.forward` | blocked | as §3 |
| `ui.tree`, `ui.tap`, `ui.type`, `ui.swipe`, `ui.wait` | blocked | the tree changed as the script expected; a delivered tap alone is not a pass |

- **`capabilities` is blocked too.** Asking means starting the provider. `scion phonycode doctor` prints the policy row, not a probe.
- `target.start` never creates a target, and has no field for an image. Making one is the provider's affair and outside this contract.
- `target.stop` is graceful, with a time limit. A forced end is a separate, explicit call. What Scion did not start, it does not stop.
- `ui.*` uses the names and roles that Scion gives native views, so that a script written for the headless runtime (`scion mcp`'s `tap_node`, `type_text`) reads the same.
- **No frame rate.** There is no operation for performance, and a frame report read from a virtual target's log is kept as a log line and never as a measurement.

## 5. Form

W21's channel ([contract](../phonycode/PHONYCODE_TOOLCHAIN_CONTRACT.md), §7), so that Scion has one: a **child process, one JSON object per line on stdin and stdout, UTF-8**, diagnostics on stderr. No
port, no daemon.

```json
{"hello": {"contract": "0.1", "client": "scion 0.1.0"}}
{"id": 3, "op": "app.launch", "params": {"target": "t-1", "bundle_id": "dev.scion.hello"}}
{"id": 3, "event": "progress", "text": "waiting for the process"}
{"id": 3, "state": "failed", "reason": {"code": "app-exited", "text": "…", "fix": "…"}}
```

- **Exactly one result for each request.** End of the stream without one: *inconclusive*, `connection-lost`.
- **Large things go by path and digest**, never inside the JSON. Today a whole `.ipa` is one base64 string (`deploy/vphone.rs:492`).
- A socket between the provider and its own virtual machine is the provider's business. If it exists, it needs a secret: any program on the PC can open `127.0.0.1`.
- **Registration** is explicit: `scion target add <manifest>` (`scion provider` is W24's word for build Macs) writes id, class, program path and SHA-256 of the program to Scion's user directory. Nothing is
  looked up on `PATH`, in the project, or on a well-known port. A changed digest is *blocked* until it is added again. With the gate shut, `add` for class `virtual` is *blocked* as well.
- On Windows the child runs in a job object that ends with Scion, except targets the user asked to keep.
- **Versions:** as W21: a new optional field keeps the version; a new state, required field or meaning raises it.

A receipt for a target operation adds to W21's §8: `provider` (id, version, digest), `target` (class, product, OS version), `policy` (decision and ruling), `evidence`.
It holds no device number, computer name or home directory.

## 6. What Scion does now, against the ruling

All read, none run.

| # | Where | What happens | Weight |
|---|---|---|---|
| V1 | `deploy/lib.rs:89`, `deploy/vphone.rs:157-163` | `scion devices --ios`, `phonycode doctor`, `phonycode screenshot`, `deploy`, `run --target` and the three `scion_ios_*` MCP tools each send a request to `127.0.0.1:1339`, configured or not | **ruling** |
| V2 | `deploy/target.rs:351` | no USB iPhone, one virtual one: it is the default for install and launch | **ruling** |
| V3 | `cli/ios_deploy.rs:678`, `:711`, `:812`, `:839` | install, launch, logs and screenshot are carried out | **ruling** |
| V4 | `deploy/vphone.rs:132`, `:886` | with `SCION_VPHONE_HOME` set, merely *listing* devices starts `python3 vphoned.py` | **ruling** |
| V5 | `docs/IOS_DEPLOY.md:142-217`, `ai/SKILL.md:1178-1187`, `skills/scion/references/ios-deploy.md`, the website (`website/src/content/docs/guides/phonycode-vphone.mdx`, a whole guide, and two pages under `migrate/`), `cli/main.rs:221-231`, `cli/mcp.rs:1318-1339` | documentation, the public website, help and agent tools tell people to use it. "Or to enable others to do so" is about exactly this | **ruling** |
| V6 | `deploy/target.rs:232` | a failed screenshot on a real iPhone advises "use Xcode Simulator or vphone" | **ruling** |
| V7 | `deploy/vphone.rs:281`, `deploy/target.rs:285` | every connection error is dropped, so an absent provider reports `ok: true, count: 0` | false pass |
| V8 | `deploy/vphone.rs:517`, `:538` | no process id in the answer: 0, and the launch succeeds | false pass |
| V9 | `deploy/vphone.rs:648` | a broken log connection ends as success | false pass |
| V10 | `deploy/vphone.rs:41`, `:492` | the app goes in clear, unauthenticated, to whatever answers on the port, or to another computer if `SCION_VPHONE_ADDR` names one | security |

**Smallest change that carries out the ruling** (owner of `scion-ios-deploy`, contract from W22, coordinator to schedule):

1. `discover_all_targets` stops constructing `VPhoneProvider`, and reports the class as *blocked* with its reason.
2. The four branches in `ios_deploy.rs`, and `--target vphone`, answer *blocked* before anything is built.
3. `select_target` loses the virtual default.
4. Documentation, website, help, `ai/SKILL.md`, the skill and MCP descriptions say *blocked*. The `SCION_VPHONE_*` table goes.
5. The client and its mock tests stay, unreachable from the command line. They test Scion's side against a server Scion wrote, and say nothing about any real guest.
   Whether shipping even that is acceptable is question 3 in §9.

Steps 1 to 3 are a few dozen lines and are testable on any host. V7 to V9 then matter only for the shared part, where the same three mistakes must not be repeated.

## 7. Contract tests, with a mock provider

The mock is a small program in the test directory that speaks §5. It holds no iOS and imitates none. Every result it gives is class `mock`.

| # | Test | Why |
|---|---|---|
| R1 | Every operation, on each of the three host names: *blocked*, `virtual-ios-not-authorized` | the current answer |
| R2 | The same with a registered mock, all `SCION_VPHONE_*` set, and a listener on 1339: the mock **was not started, the listener saw no connection** | "never attempted" is a fact, not a sentence |
| R3 | No environment variable, flag or `scion.toml` key changes the decision | no override |
| R4 | One mock virtual target and nothing else: `run --ios` without `--target` does not choose it | V2 |
| R5 | With a policy given by the test, each operation reaches each state that applies | the interface is complete before it is needed |
| R6 | Two results, no result, unknown state, cut stream, process id 0, digest mismatch, 2 MB on stderr | *inconclusive* or *failed*, never *passed*, never a hang |
| R7 | A mock *passed* does not satisfy any physical row of the [acceptance plan](../dx/WINDOWS_IOS_ACCEPTANCE_PLAN.md) | no substitution |

R5 needs the policy to be a parameter of the function under test. It must not be reachable from the program.

## 8. What the public project teaches about experience

`atomsprout/vphone-windows` was used for user experience only: its README, on 29 December 2026, through a page summary. No source was opened, and no setup or firmware step is repeated here. All of this is **[project]**.

| Seen there | Take it for physical devices, now |
|---|---|
| One status line in words: starting, ready, installing, and "plain failure reasons" | `scion devices --ios`: a status and the next step on every row |
| Each start failure has its own message and a suggested action | the reason codes of §3, each with a `fix` |
| "Save logs for a report" gathers the files | `scion diagnose --save` *exists*; add the device session to it |
| Drag an `.ipa` onto the window; a list of installed apps with removal | an IDE command "install this `.ipa`"; `app.uninstall`, which physical devices lack today (`deploy/target.rs:218`) |
| A control script with a button, unlock, screenshot and raw calls | the `ui.*` names in §4, but no raw call |
| Limits stated in the README, such as a camera that "opens but shows no picture" | every *unsupported* operation is listed before use, not found by failing |
| The installer is unsigned, so SmartScreen warns | sign `scion.exe` before publishing it for Windows |
| Tested "on NVIDIA only" | it says nothing about an AMD card. The owner's RX 9060 XT is *blocked* by the ruling, and unproven besides |

Its speed figures are its author's. They are not repeated, and support no claim about Scion.

## 9. Questions

1. **Owner:** does the block cover a virtual iPhone on a **Mac**? Until answered, yes.
2. **Counsel:** does writing, shipping or documenting an *interface* for a virtual iPhone "enable others"? This contract assumes that an interface which refuses everything does not. That is an assumption.
3. **Counsel:** may the existing client code stay in a published crate, unreachable (§6, step 5)? The cautious answer is to delete it; Git keeps it.
4. **Owner:** is the name "Rax-vPhone" to appear in public documentation while the answer is *blocked*? I suggest not.

## Not assessed

Rax-vPhone itself: its interface, licence and state are unknown to me, so **whether it could speak §5 is unknown**. Whether a virtual target could ever meet §4 on any graphics card. The law.
