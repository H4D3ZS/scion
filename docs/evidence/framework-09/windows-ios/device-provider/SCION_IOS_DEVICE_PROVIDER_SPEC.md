# Physical iPhone provider: contract

**Version 0.1, proposed.** W22, 2026-12-29. Scion was read at `9e03e51`. For Scion, VSCodium-Rust and Daedalus Studio. What the last two need is unknown to me;
their maintainers must confirm §3 to §5. **Nothing was built and no phone or Windows PC was attached. No operation below has a result.** §12 says which are *blocked* and which are *not executed*.

**Labels.** `file:line` is Scion; `deploy/` is `crates/scion-ios-deploy/src/`, `cli/` is `crates/scion-cli/src/`, `idevice/` is the source of `idevice` 0.1.68, the version Scion pins.
**[Apple]** is Apple's documentation. **[library]** is a library's own documentation or source: its authors' word about the phone, not Apple's. **[inferred]** is reasoning that nothing here confirmed.
Interfaces are proposals unless marked *exists*.

## 1. Result

1. **The seam is right and its answers are not.** `IosTargetProvider` *exists* (`deploy/target.rs:104`), but it returns a `DeployError::Device(String)` for every phone problem (`deploy/lib.rs:36`).
   An untrusted phone, Developer Mode off and a pulled cable are one kind of failure. None of the six states except passed and failed can be said.
2. **`--logs` on an iPhone cannot work, as read** (D1). The app starts, the connection is destroyed with the runtime it was opened in, and the command then fails. It has been so since the first version (`a479b5a`).
   The published iPhone XR numbers do not contradict this: the command printed beside them takes the other route, Apple's `devicectl` (§11).
3. **Install must not be refused because Developer Mode is off.** Apple says that installing a development-signed app is one way to make the switch *appear*. Refusing would shut out a developer who has only a PC.
   Launching is what is *blocked*. This corrects the brief (§13).
4. **The pinned library does not check who the phone is.** `idevice` 0.1.68 accepts any TLS certificate from the device (`idevice/sni.rs:33-59`). The fix was merged on 2026-12-28 and is in **no release**, 0.1.69 included.
   Until it is, network devices are *blocked* in this contract and USB is allowed (§8).
5. **Everything the libraries speak is undocumented by Apple.** Apple's documented command-line tool is `devicectl`, on a Mac. So: `devicectl` on a Mac, `idevice` elsewhere, and TestFlight as the documented way for a PC (§3).
6. **Starting an app from a PC may be possible without Apple's developer disk image** on iOS 17.4 and later, by one library's account. If that is wrong, launch from a PC is *blocked*, because the image comes with Xcode (§6).

## 2. Rules

1. The provider installs an `.ipa` that a Mac built and signed. It never builds, links, signs or re-signs, and never changes a byte of the file.
2. **The person holding the phone decides.** The provider asks for trust and waits. It never answers for them.
3. These are never called, whatever the library offers. A test must assert that no code path reaches them:

   | Offered by a library | Why not |
   |---|---|
   | turn on or confirm Developer Mode (`idevice/services/amfi.rs:51`, `:68`) | the user's decision, on the phone |
   | trust an app's signer (`amfi.rs:110`) | the same. The phone has a screen for it |
   | pair without the Trust dialog, with a supervision certificate (`go-ios`) | the same |
   | activate, restore, erase, back up, enter recovery | not needed to run an app |
   | download, personalize or mount a disk image; ask Apple's signing server | Apple's software and a private endpoint |
   | read other apps' containers, bypass a passcode | never |

4. **One *passed* needs a read-back.** "The call returned" is not a result.
5. A UDID, a phone's name, a pairing record and launch environment values are private. Events and receipts carry a short hash of the UDID. **The library writes whole replies to its debug log**
   (`idevice/lib.rs:555`), so its debug level stays off, or goes through a filter.
6. A provider for phones reports phones. It has no field for, no fallback to and no advice about virtual devices (§9).
7. It uninstalls only when asked to by name. An upgrade that the phone refuses is never "fixed" by removing the app: that deletes the user's data.

## 3. Hosts and backends

| Backend | Host | Speaks | Documented by Apple? | Use |
|---|---|---|---|---|
| `devicectl` | Mac with Xcode | Apple's own tool | **Yes** ([command line](https://developer.apple.com/documentation/xcode/interacting-with-devices-using-the-command-line)) | default on a Mac |
| `idevice` | Mac, Windows, Linux | `usbmuxd`, `lockdownd`, RemoteXPC (§10) | **No** | default elsewhere; on a Mac by choice |
| `mock` | any | this contract | — | tests only. Never listed unless a test starts it |

- A backend is never changed silently. The result names it.
- `devicectl` must be read through `--json-output`. **[Apple]**: "don't rely on or parse the Terminal output from these commands". Scion parses it today (D7).
- **Without a cable or a library**, from any computer: TestFlight. **[Apple]** it needs no Developer Mode ([WWDC22](https://developer.apple.com/videos/play/wwdc2022/110344/)). W21 found that Apple's Transporter uploads from Windows.
  It is slower and gives no logs, and it is the only way I found from a PC that rests on Apple's documentation alone. `blocked` answers from this provider should mention it.
- Apple documents installing a file on registered devices with Device Hub or Apple Configurator ([page](https://developer.apple.com/documentation/xcode/distributing-apps-to-your-development-devices)). Both are Mac programs.
  **I found no Apple page that describes installing an `.ipa` over a cable from Windows.**

**What Windows needs.** Apple's *Apple Mobile Device Service*, which comes with the Apple Devices app or iTunes and listens on `127.0.0.1:27015`. The user installs it; Scion never carries it.
Scion talks to its socket and must not load its libraries: the [iTunes for Windows licence](https://www.apple.com/legal/sla/docs/iTunesWindows.pdf), §2B, licenses the "Apple DLLs" only "for use with the Apple Software".
**[library]** The Store app finds phones by cable only; the classic iTunes installer is needed for Wi-Fi. `docs/IOS_DEPLOY.md:62` treats the two as equal.

## 4. The contract

Same channel as W21 (§7) and W23 (§5): a child process, one JSON object per line, exactly one result for each request. **I confirm W23's shared part** ([§3](../rax-vphone/RAX_VPHONE_INTEGRATION_CONTRACT.md)):
its `Outcome`, `class`, `status`, state for each operation, `port.forward`, and *a virtual target is never a default*. Its names are used here, with four additions:

| Addition | Why |
|---|---|
| `transport`: `usb` or `network` | W23 asks that the cable be a field; this names it |
| `class: physical` is what the provider **believes**, not what it proved | any program can stand behind the `usbmuxd` socket, and a virtual phone can be forwarded to it. Evidence of class `device` for a release also needs a person's word that they held the phone |
| `confirm`: the operation, target and text the user agreed to | needed by `target.pair`, `app.uninstall`, `target.unpair` |
| `app.launch` may end *inconclusive*, `launch-unconfirmed` | W23 wants the process seen alive after 2 s. Not every route can list processes |

```json
{"hello": {"contract": "0.1", "client": "scion 0.1.0"}}
{"hello": {"contract": "0.1", "provider": "ios-device", "backend": "idevice 0.1.68", "class": "physical", "mux": "127.0.0.1:27015"}}
{"id": 1, "op": "targets.list"}
{"id": 1, "state": "passed", "value": [{
   "target": "d-7f3a91", "class": "physical", "transport": "usb", "name": "Test phone",
   "product_type": "iPhone11,8", "os_version": "18.6", "status": "available",
   "trust": "trusted", "developer_mode": "off",
   "operations": {
     "app.install": {"state": "passed"},
     "app.launch":  {"state": "blocked", "reason": {"code": "developer-mode-off", "text": "…", "fix": "…"}}}}]}
```

- In `operations`, *passed* means **may be tried**. It is a statement about readiness, not a result.
- `developer_mode` is `on`, `off`, `not-applicable` (iOS 15 and older) or `unknown`. `trust` is `trusted`, `not-asked`, `waiting`, `refused`, `revoked` or `unknown`. **What was not read is `unknown`**, never a guess.
- `status` as W23. A phone that is seen but does not answer is listed as `unknown`; it is not left out.
- `target` is stable on one computer: a keyed hash of the UDID, the key kept in Scion's user directory. The UDID itself is returned only by `target.describe` with `reveal: true`, because the user needs it to register the phone.
- Versions as W21 §7: a new optional field keeps the version; a new state, required field or meaning raises it.

**States** are W21's six with W21's exit codes. One rule settles the cases that the other documents treat differently:

> **blocked**: something outside the file is missing or not yet allowed, a person can supply it, and it is named. **failed**: the file contradicts itself, or the phone was asked and said no.
> **inconclusive**: it began and the end was not seen.

## 5. Operations

All take `target` and `timeout_ms`. Default times are proposals; none was measured.

| Operation | *Passed* means | Needs | Default time |
|---|---|---|---|
| `targets.list` | the mux answered. The list may be empty | mux | 5 s, 2 s per phone |
| `targets.watch` | ended by the caller. Events: attached, detached, trust changed | mux | none |
| `target.describe` | identity, version, trust, Developer Mode, services offered; each value read or `unknown` | mux; more with trust | 5 s |
| `target.pair` | the phone accepted, **and** a session was then opened with the new record | the user, on the phone | 60 s |
| `target.unpair` | the record is gone here and the phone refuses it | `confirm` | 10 s |
| `app.check` | the `.ipa` may be tried on this phone. Host only: §7 | the file | 10 s |
| `app.install` | the phone lists that bundle id, at that `CFBundleVersion` | trust, unlocked | 10 min, 30 s without progress |
| `app.list`, `app.uninstall` | listed; or no longer listed | trust; `confirm` to remove | 30 s |
| `app.launch` | a process id above 0, and seen alive 2 s later | trust, unlocked, Developer Mode, §6 | 30 s |
| `app.terminate` | the process is gone | as launch | 10 s |
| `logs.stream` | the limit or the caller ended it | trust | the caller's |
| `crash.list`, `crash.pull` | listed; or the file is here, with its digest | trust | 60 s |
| `screenshot` | a file that decodes, with size and digest | §6 | 15 s |
| `port.forward` | the local port accepts and reaches the phone | trust. **Development builds only** | none |
| `debug.attach` | — | *unsupported* in 0.1. **[Apple]** documents debugging through Xcode only | — |
| `target.reboot`, `image.mount`, `developer_mode.enable` | — | *unsupported*, by rule 3 | — |

- **`app.install` and `app.launch` are separate results.** `scion run` reports both, and W21's order of precedence gives the total.
- A launch says who did it. If the provider cannot launch, the user can tap the icon: the state stays *blocked*, and a note says "opened by hand". A tap is not a result of this provider.
- `crash.pull` needs no Developer Mode as far as I can tell **[inferred]**: it is an ordinary paired service in the libraries. Reports may name people and other apps: only those of the given bundle id are offered.
- A profile is not installed on its own: the one inside the app is enough **[inferred]**. `--install-profile` *exists* and stays outside the contract.
- Logs of a phone hold everything it does. A filter is required; `all: true` is a separate choice.
- `screenshot` shows whatever is on the phone. **[Apple]** Device Hub's captures are listed in the phone's recent activity; whether a library's are is not known.

### Reason codes for a phone, with what to say

W23 left these to W22. Shared codes are W23's.

| Code | State | What the user reads as the fix |
|---|---|---|
| `mux-unavailable` | blocked | Windows: install Apple Devices from the Microsoft Store and open it once. Linux: `sudo systemctl start usbmuxd` |
| `trust-required` | blocked | "Unlock the phone. Tap **Trust** and enter its passcode." If there is no dialog: Settings > General > Transfer or Reset > Reset > **Reset Location & Privacy**, then reconnect **[Apple]** |
| `trust-refused` | blocked | the same reset. Say that it also resets location choices |
| `target-locked` | blocked | "Unlock the phone and keep it unlocked" |
| `developer-mode-off` | blocked | "On the phone: **Settings > Privacy & Security > Developer Mode**. Turn it on, tap **Restart**. After the restart tap **Enable** and enter the passcode." **[Apple]** Then: "No such switch? It shows only after pairing with Xcode, or once a development-signed app was installed. Install the app, then look again" |
| `os-route-missing` | unsupported | iOS 17.0 to 17.3: update to 17.4 or later, or use a Mac |
| `disk-image-missing` | blocked | On a Mac, open the phone once in Xcode. On a PC: open the app by hand |
| `profile-expired` | blocked | date, and "download a new profile and sign again on the Mac" |
| `device-not-in-profile` | blocked | the UDID, `developer.apple.com/account` > Devices, then a new profile and signature |
| `store-signed` | unsupported | An App Store build does not run from a file **[Apple, TN3125]**. Use TestFlight, or sign for development |
| `signature-profile-mismatch` | failed | which team signed, which team the profile names |
| `installed-by-other-team` | failed | "Remove the installed app first. That deletes its data." Never done for the user |
| `os-too-old` | failed | the app's minimum and the phone's version |
| `developer-not-trusted` | blocked | Settings > General > **VPN & Device Management**, tap the developer. Then **Trust**, or **Allow & Restart** on iOS 18 and later **[Apple]** |
| `install-refused` | failed | the phone's own words, whole. No guess beside them |
| `connection-lost` | inconclusive | §8 |
| `peer-unverified` | blocked | "Use a cable." §8 |

## 6. What each iOS version needs

| iOS | Developer Mode | Install, remove, logs | Launch, screenshot | In Scion today |
|---|---|---|---|---|
| 15 | does not exist. Never *blocked* for it | `lockdownd` services | disk image for that version **[library]** | launch fails: only the iOS 17 way is written (`deploy/device.rs:313`) |
| 16 | **required to run** development-signed apps **[Apple]** | same | same | same |
| 17.0–17.3 | same | same | tunnel over a separate pairing; on Windows a third-party driver and an administrator **[library]** | the same error, which says "runs iOS 17+" to a phone that does |
| 17.4–26 | same | same | tunnel inside `lockdownd`, no administrator **[library]** | written |
| 27 | same. **[Apple]** a Mac can now pair without a cable | same | same, but the disk image has a new form **[library]** | written; untested |

**Developer Mode**, from Apple:

- Needed "to run and install development signed applications", to debug and to automate tests. **Not** needed for TestFlight, the App Store or in-house distribution ([WWDC22](https://developer.apple.com/videos/play/wwdc2022/110344/)).
- "Developer Mode only appears in Settings if you initiate pairing or if you previously paired the device to a Mac" ([page](https://developer.apple.com/documentation/xcode/enabling-developer-mode-on-a-device)), and
  "Installing a development-signed application without Xcode, like through Apple Configurator, will also make the menu item visible" (WWDC22).
- It survives restarts and updates. Tools can turn it on only if the phone has no passcode. This provider does not try.

**The two statements pull apart**: Developer Mode is needed to install, and installing reveals it. So `app.install` is tried and the phone decides; the result carries `developer-mode-off` as the next step. **What a phone answers then is not known here.** It is row 5 in §12.

**How to read the switch** without changing it: a `lockdownd` value, domain `com.apple.security.mac.amfi`, key `DeveloperModeStatus` (**[library]** `idevicedevmodectl`). Scion's current features can already ask for it. If the phone gives no answer: `unknown`, and the launch is tried.

**The disk image.** On iOS 17 and later there are two ways to start an app. `pymobiledevice3` writes that the older one (DVT) "needs only Developer Mode" and that CoreDevice "always needs the DDI".
Scion tries CoreDevice, then DVT (`deploy/device.rs:338`, `:402`). So a phone without the image might still launch from a PC. **One library's statement, not Apple's, not seen.** Its failure message blames the image either way.
The image arrives with Xcode. Apple's Xcode agreement covers "the Xcode Developer Tools and the Apple SDKs", so on a PC I treat it as W21 treats the SDK: *blocked*. Copies of it on GitHub under an MIT label change nothing.

## 7. Before the phone is touched: `app.check`

Host only, so it can be tested fully. It reads the `.ipa` and compares it with `target.describe`.

| Check | Answer if wrong |
|---|---|
| `Payload/<name>.app`, one, with a Mach-O for iOS devices | failed, W21's `verify-artifact` codes |
| signed at all | failed, "sign it on the Mac" |
| signer's certificate is in the profile's `DeveloperCertificates` | failed, `signature-profile-mismatch` |
| bundle id and team prefix agree in `Info.plist`, entitlements and profile | failed, same code |
| `ExpirationDate` is ahead | blocked, `profile-expired` |
| UDID in `ProvisionedDevices`, or `ProvisionsAllDevices` | blocked, `device-not-in-profile` |
| neither of those two present | unsupported, `store-signed` |
| `MinimumOSVersion` against the phone | failed, `os-too-old` |

- **Refuse only on something read and wrong.** Apple says the profile's format "isn't documented and could change at any time" ([TN3125](https://developer.apple.com/documentation/technotes/tn3125-inside-code-signing-provisioning-profiles)).
  A profile that cannot be read gives *inconclusive*, and the phone decides.
- `profile-expired` uses this computer's clock. If the clock is before the profile's own creation date, *inconclusive*.
- `ProvisioningProfile::allows_device` *exists*, is called by no command, and answers **yes** for an App Store profile, because an empty list counts as "all" (`deploy/signing.rs:169`).
  Expiry and certificates are not read at all (`:225-300`).
- If W21's receipt lies beside the file, compare the digest. A mismatch is *failed*, `artifact-changed`. No receipt is a note, not a refusal.

## 8. Trust, network and lost connections

**Pairing.** Version 0.1 offers two ways:

1. **The user's own program pairs**: the Apple Devices app, Finder or Linux `usbmuxd`. The provider finds the record through the mux. This is all Scion can do today; the library's `pair` feature is off (`crates/scion-ios-deploy/Cargo.toml`).
2. `target.pair`, after the user presses a button that names the phone. It sends one request, and the phone shows its dialog. The provider shows "waiting for the phone" and asks again each second until answered or timed out. *Refused* ends it: no second request without a new press.

With `pair` off, the library's named errors for "dialog pending" and "user denied" are not compiled in, and those answers arrive as unknown text (`idevice/lib.rs:833-840`, `:939-944`). The second way needs the feature.

An existing record is not proof. The phone may have been reset. `trusted` means that a session opened just now. The record is stored by the mux, never by Scion, in no log and no receipt.

**Listing an untrusted phone.** Name, model and version can be read before trust **[library]**: `ideviceinfo --simple` exists for this. Scion asks in that way (`deploy/device.rs:146`), so an untrusted phone probably looks complete, with the state `connected` **[inferred]**.

**Network.** Off unless asked for by `--target wifi` or an id.

- Discovery is the mux's work. The provider does not scan the network, and accepts no address typed by the user in 0.1.
- **A phone over the network is *blocked*, `peer-unverified`, until the library in use checks the phone's certificate.** The phone does check ours, and USB leaves little room for someone in between. On Wi-Fi, another machine could take the phone's place, receive the app and invent the logs **[inferred]**.
- `USBMUXD_SOCKET_ADDRESS` is obeyed today and can name another computer (`deploy/device.rs:92`). The provider accepts loopback addresses and local sockets only, and prints which it used.

**Losing the connection.** Phones lock, restart and lose cables, so this is ordinary.

| When | State | Then |
|---|---|---|
| before the first byte was sent | *not executed* | may be repeated |
| while copying the file | *inconclusive* | the app on the phone is unchanged **[inferred]**; ask `app.list` when it is back |
| after the phone began installing | *inconclusive* | wait up to 60 s for the same `target`, then `app.list`: the expected version is there, *passed*; not there, *failed*; no answer, stays |
| during launch | *inconclusive* | never launched again unasked |
| in a log stream | *inconclusive*, with the lines read | may reconnect with `resume: true`; the gap is marked in the output |

- **At most one reconnect, and never a second install.** A phone that returns with another UDID is another phone.
- A restart ends trust sessions and removes the disk image; the next answer may differ, so `target.describe` runs again.
- **Every wait has a limit.** The library sets none on connecting, on reading from `lockdownd` or on installing, and Scion sets none either, except for log length. A phone that connects and stays silent hangs `scion devices` and the MCP tool, though the trait says it "must never hang" (`deploy/target.rs:108`).

## 9. Choosing among phones, and not among other things

1. `--target <id>` or an exact name. The same phone by cable and by Wi-Fi is **one** entry with two transports.
2. No selector, one ready phone by cable: use it and say its name.
3. Two or more: *blocked*, `target-ambiguous`, with the list. A remembered default is allowed if the user set it for the project and that phone is attached. If it is not: *blocked*, never another phone.
4. **None: *blocked*, `target-not-found`. Never a Simulator, never a virtual phone.**
5. `--target all` runs each phone on its own and gives one result each. It is allowed for `targets.list`, `app.install` and `logs.stream`, not for removing apps.

Today a lone virtual phone or booted Simulator is chosen when no cable is attached (`deploy/target.rs:351-361`), **even with an iPhone present over Wi-Fi**. An app meant for a phone then runs elsewhere and exits 0.
Discovery of phones must also succeed or fail alone: `discover_all_targets` waits for all three providers in turn (`deploy/lib.rs:85`). W23's V1 to V6 list what goes on that side.

## 10. Libraries

Facts from their repositories on 2026-12-29. None was run.

| | `idevice` | `libimobiledevice` | `pymobiledevice3` | `go-ios` |
|---|---|---|---|---|
| Language, licence | Rust, **MIT** | C, **LGPL-2.1** library, GPL-2.0 tools | Python, **GPL-3.0** | Go, **MIT** |
| Last release | 0.1.69, 2026-12-26 | 1.4.0, 2025-10-10; before it 2020 | 11.84.0, 2026-12-25 | 1.3.2, 2026-08-11 |
| Last commit | 2026-12-28 | 2026-12-20 | 2026-12-27 | 2026-12-18 |
| Who | 33 contributors; one wrote 576 of 666 commits, "in my free time" | 97 | 146 | 79 |
| Own words on stability | "in development and research stage"; breaking changes until 0.2.0 | "Development release" | — | aims at a "stable and production ready" tool |
| Windows | built in its CI. No statement about phones | "Tested on" it | stated; no administrator from iOS 17.4 | stated; iOS 17+ needs a tunnel and `wintun.dll` in `system32` |
| `usbmuxd`, `lockdownd` and its services | yes | yes | yes | yes |
| iOS 17+ tunnel, RemoteXPC, CoreDevice | yes | **no such source file**; it can mount the iOS 17 image | yes | yes |

**Documented or reverse-engineered?** Apple publishes no description of `usbmuxd`, `lockdownd`, `installation_proxy`, AFC, `misagent`, the image mounter, DVT, RemoteXPC or CoreDevice that I could find. `usbmuxd`'s README calls itself an "Open-Source implementation of proprietary usbmuxd daemon";
`pymobiledevice3` publishes its own findings on RemoteXPC under "Previous research"; `idevice` names Apple's private function that its Wi-Fi matching "mirrors" (`idevice/mdns.rs`); `go-ios` offers a proxy "to reverse engineer every tool".
**I conclude that all of them rest on reverse engineering, for every protocol in the table.** The projects seldom say so in one sentence. What that means for Scion's own licence position was not assessed (question 1).

**Recommendation: keep `idevice`**, behind this contract and nowhere else. It is the only one that Scion can link, in Rust, under a licence that fits, and that speaks to iOS 17 and later. Its risk is one maintainer and an unstable API, so:

- Pin exactly, as now. Move to **the first release that contains commit `b907d788`** (the certificate check), and read the difference: the pin is `=0.1.68`, so nothing arrives by itself.
- Turn on features only when an operation needs them. Those in rule 3 stay off (`amfi`, `restore`, `mobileactivationd`, `mobile_image_mounter`, `tss`, `mobilebackup2`), and a test reads `Cargo.toml` to see that they are.
- `libimobiledevice` is the reserve for install, logs and crash reports, as a separate program the user installs.
- `pymobiledevice3` is GPL-3.0, and its authors say that no exception can be given. **Do not link, bundle, copy or translate it.** Its documentation is the best there is; read that. A developer may use it by hand to compare.

## 11. What exists, checked against this contract

All read, none run. The commands are thin: `phonycode devices`, `run` and `screenshot` call the same functions as `scion devices --ios`, `deploy` and `run` (`cli/phonycode_cli.rs:41`, `:190`, `:205`). The faults are below them.
W21's D1 to D10 and A15's fixes to `phonycode build` and `doctor` are not repeated.

| # | Fault | Where | Weight |
|---|---|---|---|
| D1 | **`--launch --logs` on an iPhone fails after launching.** Each step gets a new runtime, dropped at its end. The tunnel to the phone is a task in the first; the log is read in the second. The stream then reports "channel closed", and the command exits 1. Only when the console socket could be opened, which is the normal route | `cli/ios_deploy.rs:143`, `:703`, `:736`; `jktcp` 0.1.8 `handle.rs:432` | critical |
| D2 | One text for every phone problem. The library's type is lost at each `map_err`. Install always advises "unlocked, trusted, UDID"; launch always blames Developer Mode and the image | `deploy/device.rs:297`, `:314`, `:384` | critical |
| D3 | `scion devices --ios --json` prints `[]` and exits 0 when the mux is absent: the providers' errors are dropped. The table form does print them, on stderr | `cli/ios_deploy.rs:227` | high |
| D4 | Trust and Developer Mode are never read. Every listed phone is `connected`; what could not be read becomes the text `"Unknown"` | `deploy/target.rs:177`, `deploy/device.rs:146` | high |
| D5 | No time limits (§8) | `deploy/device.rs` | high |
| D6 | The one thing a PC may do is refused: `phonycode run --app Signed.ipa` asks for `--p12` unless `--no-sign` is given, whose help reads as "leave it unsigned" | `deploy/phonycode.rs:687`, `cli/ios_deploy.rs:374` | high |
| D7 | On a Mac without `--p12`, the first phone in `devicectl`'s printed table is taken, however many there are, and its id is the third word of the line. A name with a space moves it | `cli/ios_deploy.rs:946-957` | high |
| D8 | A phone on cable and Wi-Fi is listed twice, and choosing it **by name** is then "ambiguous" | `deploy/device.rs:131`, `deploy/target.rs:411-426` | medium |
| D9 | *Installed* means the transfer ended with `Complete`. Nothing is read back | `deploy/device.rs:282`, `cli/ios_deploy.rs` (`installed = true`) | medium |
| D10 | `uninstall` and `screenshot` answer *failed*. They are *unsupported* until written; the library has both. The screenshot text recommends a virtual phone | `deploy/target.rs:211`, `:224` | medium |
| D11 | The app is always restarted on launch; there is no choice | `cli/ios_deploy.rs:700` | low |
| D12 | The benchmark script reads `["udid"]` from the device list, whose key has been `id` since `d75ed8d`. Without `SCION_BENCH_DEVICE` its `.p12` mode stops; if it did not, it would take the first entry, even a Simulator | `benchmarks/compare/run_device.sh:51` | medium |

**D1 and D12 together say something about evidence.** No committed record shows `scion-ios-deploy` itself on a phone. The iPhone XR table was published with a command that sets `SCION_BENCH_IDENTITY` (`benchmarks/compare/README.md`), which selects `codesign` and `devicectl`
(`run_device.sh:53-59`). Commit `f49c07e` mentions a 15-second start on an A12 phone with "`scion deploy --ios` / `scion run --ios`"; the second uses `devicectl` too when no `.p12` is given. **So `docs/IOS_DEPLOY.md:5`, "deploys directly … from macOS without … `devicectl`", is also *not executed* as far as the record goes.**

**Order of work**, for the owner of these files:

1. D1: one runtime for the whole command. D3, D7, D8, D12. Small, and testable without a phone.
2. `Outcome` and the reason codes in place of `DeployError::Device` (D2), with W23's change to the same trait. **One change by one owner.**
3. Time limits (D5). Trust and Developer Mode in the listing (D4).
4. `app.check` (§7), and `--app Signed.ipa` accepted as it is (D6).
5. Read-back after install, `app.uninstall`, crash reports.
6. Launch only after rows 5 to 7 of §12 were seen on a phone.

## 12. Tests

### With no phone

| Level | What it is | Proves |
|---|---|---|
| L0 | functions on files and values made by the test: profiles, `.ipa`s, lists of phones | checks of §7, selection, state and code for each library error |
| L1 | a mock provider: a small program that speaks §4 | what Scion and the editors do with each state, events, cuts, nonsense |
| L2 | a pretend mux on `127.0.0.1`, given to a **child** `scion` through `USBMUXD_SOCKET_ADDRESS`. The library ships the server side of the mux messages (`idevice/usbmuxd/server.rs`); the `lockdownd` replies are ours | the real discovery code against scripted replies. Asking for a session is refused **before** encryption starts, so untrusted phones need no certificates |
| L3 | L2 with a made-up pairing record and TLS | install refusals, cuts during copying |

**Planted faults.** Each must fail on code that ignores it. *Must not* is the assertion that matters.

| Fault | Planted how | Level | Expected | Must not |
|---|---|---|---|---|
| **Untrusted phone** | mux lists it and has no pairing record | L2 | `trust-required`, *blocked*; phone still listed | `connected`; *failed*; a pairing request nobody asked for |
| Trust withdrawn | record exists, `StartSession` answers `InvalidHostID` | L2 | `trust-required`, trust `revoked` | `trusted` from the record alone |
| User taps Don't Trust | `Pair` answers `UserDeniedPairing` | L2 | `trust-refused`; exactly one request | asking again |
| Dialog never answered | `PairingDialogResponsePending` for ever | L2 | *blocked* at the time limit | a hang |
| **Developer Mode off** | value `false`, iOS 18 | L2, L1 | install tried; launch *blocked*, text holds "Settings > Privacy & Security > Developer Mode" | *failed*; any launch request; any request to switch it on |
| The same on iOS 15 | key absent, version 15.8 | L2 | `not-applicable` | *blocked* |
| Developer Mode unreadable | the value is refused | L2 | `unknown`, launch tried | `off` |
| **Wrong team** | team A signs, profile of team B | L0 | *failed*, `signature-profile-mismatch`, both teams named | any contact with the phone |
| Other team's app installed | the phone refuses the upgrade | L3 | *failed*; app untouched | an uninstall |
| **Expired profile** | `ExpirationDate` yesterday; and one tomorrow | L0 | *blocked* with the date; the second passes | starting the copy |
| Phone not in profile | another UDID; and an empty list | L0 | `device-not-in-profile`; `store-signed` | *passed* for the empty list |
| Profile not readable | damaged bytes | L0 | *inconclusive* | *failed* |
| Cable pulled | cut before, during, after "installing" | L3, L1 | as the table in §8 | *passed*; a second install |
| Silent phone | connects, never answers | L2 | listed as `unknown`, inside the limit | a hang; losing the other phones |
| No mux | closed port | L2 | *blocked*, exit not 0, **also with `--json`** | `[]` and 0 |
| Two phones; one phone twice | lists | L0, L2 | `target-ambiguous`; one entry | a choice; "ambiguous" |
| No phone, a Simulator and a virtual one present | list | L0 | `target-not-found` | either |
| Launch without a process id; app gone after 1 s | | L1 | *failed*, `app-exited` | *passed* |
| Launch, then logs | L1 with a real child and stream | L1 | the lines arrive | D1 |
| Remote mux | `USBMUXD_SOCKET_ADDRESS=192.0.2.1:27015` | L0 | refused | a connection |
| Private values | every result, event and log line searched for the planted UDID, name, record and environment value | all | absent | |

**What these cannot prove**: that a real phone gives these answers, in these words; which error a wrong signature brings; that a dialog appears; that Windows' service behaves like our mux; anything about iOS 26 or 27, speed, or whether the app runs.
The replies are copied from library source, so **a mock repeats the library's mistakes**. A mock's *passed* has evidence class `mock` and fills no row below.

**State today: every row above is *not executed*.** They can be written and run on this Mac. This pass builds nothing.

### With an authorized phone

These feed track D of W23's [acceptance plan](../dx/WINDOWS_IOS_ACCEPTANCE_PLAN.md), which marks the missing phone and PC on its preconditions; here it is on each row.

Not jailbroken, owned by the tester, with a passcode. Every row records iOS version, host, backend and versions; no UDID.

| # | Row | Mac | Windows |
|---|---|---|---|
| 1 | Listed before trust: which values are readable | blocked: no phone | blocked: no phone, no PC |
| 2 | Trust given, refused, reset | blocked: no phone | blocked: the same |
| 3 | Install a Mac-signed `.ipa`; read back; upgrade; remove | blocked: no phone, no signed app | blocked: the same |
| 4 | Expired, wrong-team and unregistered builds: the phone's own words | blocked: the same | blocked: the same |
| 5 | Developer Mode off: does the install succeed, does the switch appear | blocked: the same | blocked: the same |
| 6 | Launch on 17.4 or later with no disk image, by DVT | blocked: the same | blocked: the same |
| 7 | Launch with the image | blocked: the same | **blocked: the ruling**, as I read it (§6) |
| 8 | Logs, crash report, screenshot | blocked: no phone | blocked: no phone, no PC |
| 9 | Cable pulled during each step; restart of the phone | blocked: no phone | blocked: the same |
| 10 | Two phones; one phone on cable and Wi-Fi | blocked: no phones | blocked: the same |
| 11 | Network | blocked: `peer-unverified` | blocked: `peer-unverified` |

Rows 1, 2 and 5 decide the most, so they come first, on a Mac.

## 13. Where the brief, or another document, is wrong

| It says | What I found |
|---|---|
| A device without Developer Mode is *blocked* | **Per operation.** Listing, installing, logs and removal are not. Launching a development-signed app is. TestFlight and in-house builds never need it, and iOS 15 does not have it |
| "Deployment is on record from macOS" | On record with `devicectl`. Not with `scion-ios-deploy` (§11) |
| Expired profile, phone not in the profile: *failed* (A12's `diagnostics.md`; W23's acceptance plan, row D3) | W21's contract, which W23 builds on, says *blocked* for the first. I follow W21 for both, by the rule in §4. **Three documents disagree: the coordinator should pick one** |
| The `devices`, `run`, `screenshot` commands are Phonycode's | They are second names for `scion devices`, `deploy` and `run`. Nothing in them belongs to PhonyCode. Keep one set |
| USB **and** network discovery | Network is held back by the library's missing check |

## 14. Questions

1. **Counsel:** may Scion ship a program that speaks undocumented protocols to Apple's service on Windows? The iTunes licence permits use on the user's computer and says nothing I found about other programs using the service. Its §2C forbids reverse engineering the software. The Apple Devices app's own terms were not found or read.
2. **Counsel:** is the developer disk image "Apple Software" under the Xcode agreement? And may a phone that a Mac prepared then be used from a PC, until its next restart?
3. **Counsel**, W21's question 4: PLA §2.6 names provisioning profiles "on or in connection with devices other than Apple-branded products". Here the profile is inside an `.ipa` on a PC, on its way to an iPhone. I assume that this is allowed, because the ruling keeps device-provider work open. Counsel should say.
4. **Owner:** pairing by Scion (`target.pair`), or only by Apple's own programs? I suggest the latter for the first release.
5. **Owner:** may the iPhone XR be used for rows 1, 2 and 5? Row 1 changes nothing. Row 2 resets the phone's location and privacy choices. Row 5 turns Developer Mode off, which restarts the phone, and installs an app; an app with the same bundle id is replaced. It says nothing about iOS versions the XR does not run.
6. **VSCodium-Rust, Daedalus Studio:** is one child process for each window acceptable, and who shows the trust dialog's waiting state?

## 15. Not assessed

- Anything on a phone or on Windows. Every statement about what a phone answers is **[library]** or **[inferred]**.
- Which iOS versions `devicectl` serves; whether it reports the reasons of §5 in its JSON.
- Whether Linux distributions' `usbmuxd` handles iOS 27.
- Whether an *ad hoc* signed app needs Developer Mode. Apple's pages name TestFlight, App Store and in-house as free of it, and do not name ad hoc.
- iPad, Apple TV, Watch and Vision Pro.
- The full text of any agreement. Clauses were searched for, not read end to end. This is not legal advice.
- `idevice` 0.1.69 beyond its certificate code.

## Sources

- **[Apple]** [Enabling Developer Mode](https://developer.apple.com/documentation/xcode/enabling-developer-mode-on-a-device), [Get to know Developer Mode](https://developer.apple.com/videos/play/wwdc2022/110344/) (WWDC22), [Managing devices in Device Hub](https://developer.apple.com/documentation/xcode/managing-your-simulated-and-physical-devices-in-device-hub),
  [Interacting with devices using the command line](https://developer.apple.com/documentation/xcode/interacting-with-devices-using-the-command-line), [Managing apps on devices](https://developer.apple.com/documentation/xcode/managing-apps-on-devices), [Distributing apps to your development devices](https://developer.apple.com/documentation/xcode/distributing-apps-to-your-development-devices),
  [Capturing screenshots](https://developer.apple.com/documentation/xcode/capturing-screenshots-and-videos-from-devices), [Crash reports and device logs](https://developer.apple.com/documentation/xcode/diagnosing-issues-using-crash-reports-and-device-logs), [TN3125](https://developer.apple.com/documentation/technotes/tn3125-inside-code-signing-provisioning-profiles),
  [Trust This Computer](https://support.apple.com/en-gb/109054), [If your computer doesn't recognize your iPhone](https://support.apple.com/en-us/108643), [Install custom enterprise apps](https://support.apple.com/en-us/118254).
  The Xcode agreement EA1990 and `devicectl help` (506.7) as installed here; help text only, no device command was run.
- **[library]** [`idevice`](https://github.com/jkcoxson/idevice): 0.1.68 source, [issue 146](https://github.com/jkcoxson/idevice/issues/146), commit `b907d788`. [`libimobiledevice`](https://github.com/libimobiledevice/libimobiledevice), [`usbmuxd`](https://github.com/libimobiledevice/usbmuxd), [`go-ios`](https://github.com/danielpaulus/go-ios): README, `NEWS`, file list.
  [`pymobiledevice3`](https://github.com/doronz88/pymobiledevice3): documentation only (`ios17-tunnels`, `cli-recipes`, `installation`, `RemoteXPC`). None of its code was read. Dates and licences from the GitHub and crates.io interfaces.
