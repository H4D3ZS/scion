# OTA update security

How Scion protects updates that an app downloads itself: what is defended, against whom, by which
control, and what is not solved. The code is in `crates/scion-ota`.

**No release build runs a downloaded patch.** Release builds contain no interpreter, on either platform.
OTA patches run in debug builds and development hosts only. The controls below protect those, and are
what a release build would need if this ever changed. They are not a reason to change it.

## What can be updated, and where

| Kind of update | Debug build, development host | Release build, iOS | Release build, Android |
|---|---|---|---|
| Content and configuration: text, images, prices, flags that the app fetches and reads as data | Yes | Yes | Yes |
| Executable code, interpreted: a signed `app.wasm` | Yes, in the `wasmi` sandbox | **No** | **No** |
| Executable code, native: dylib, framework, `.so`, dex | Hot reload on the developer's own machine only | **No** | **No** |

- **Content** does not go through `scion-ota`. The app fetches it over HTTPS and must treat it as
  untrusted input. A flag may choose between features that were in the reviewed app; it may not bring a new
  one. Nothing here signs content or protects it from replay.
- **Code** is refused in release builds by two independent controls. The `ota` feature does not compile
  without debug assertions. SCION016 refuses `wasmi` and code loaders in the built binary, and again in the
  packaged app. Both have a limit: a release profile that turns debug assertions on passes the first, and
  the second knows interpreters and loaders by name, so it does not find one it has never heard of.
- A staged release may contain an `app.wasm`. In a release build it is data that nothing in the app runs.

### What the stores say

Read on 23 December 2026. This is an engineering reading, not legal advice.

- **Apple, [Developer Program License Agreement](https://developer.apple.com/support/downloads/terms/apple-developer-program/Apple-Developer-Program-License-Agreement-English.pdf)
  of 29 October 2026, section 3.3.1(B):** "Except as set forth in the next paragraph, an Application may
  not download or install executable code. Interpreted code may be downloaded to an Application but only
  so long as such code: (a) does not change the primary purpose of the Application by providing features or
  functionality that are inconsistent with the intended and advertised purpose of the Application (b) does
  not bypass signing, sandbox, or other security features of the OS; and (c) for Applications distributed
  on the App Store, does not create a store or storefront for other Applications."
- **Apple, [App Review Guideline 2.5.2](https://developer.apple.com/app-store/review/guidelines/#2.5.2):**
  apps may not "download, install, or execute code which introduces or changes features or functionality of
  the app, including other apps." Guideline 4.7 makes room for HTML5 and JavaScript mini apps and a few
  other kinds. A Wasm patch that replaces an app's own screens is not among them.
- **Google Play, [Device and Network Abuse](https://support.google.com/googleplay/android-developer/answer/16559646?hl=en):**
  an app "may not modify, replace, or update itself using any method other than Google Play's update
  mechanism" and "may not download executable code (such as dex, JAR, .so files) from a source other than
  Google Play." This "does not apply to code that runs in a virtual machine or an interpreter where either
  provides indirect access to Android APIs", but such code "must not allow potential violations of Google
  Play policies."

The Apple agreement and Google leave room for some interpreted code; Guideline 2.5.2 leaves much less.
Scion takes the strictest reading on both platforms. See also [IOS_DEPLOY.md](IOS_DEPLOY.md).

## What is protected

| Asset | If it is lost |
|---|---|
| The choice of code that runs in the app | An attacker controls the screens, and what the user types into them |
| The signing key | An attacker can sign patches for every app that trusts it |
| The record of versions seen | An old patch with a known hole can be brought back |
| The app starting at all | A bad patch locks the user out |

## Who is involved

| Actor | Trusted with |
|---|---|
| Developer holding the signing key | Everything a patch may do |
| Delivery server, CDN, network | Nothing. They may withhold a patch, not alter or choose one |
| The patch itself | Nothing beyond the sandbox, even when correctly signed |
| Another app on the device | Nothing. The OS keeps it out of the app's storage |
| Someone who controls the device or the app's private storage | Not defended against |

## Trust boundaries

1. **Build machine to delivery server.** The signature is made before this boundary.
2. **Delivery server to device.** Everything that crosses is untrusted until `verify_patch_manifest` has
   passed. The server's TLS certificate plays no part in that decision.
3. **App storage to the interpreter.** The installed patch is checked in full again on every start, before
   `wasmi` gets a byte.
4. **Interpreter to host.** The patch reaches the host through a fixed set of imports, with limits on
   work, memory and output, and through the plugins the app allowed by name.

The public keys, the app id, the channel and the native version are compiled into the app. They are the
root of trust, and the store's signature on the app protects them.

## Threats and controls

| Threat | Control |
|---|---|
| Altered manifest or payload | Ed25519 over every field, including the payload's SHA-256 and size. Unknown fields are refused |
| Text moved from one signed field to its neighbour | Each string is signed with its length before it |
| A signature made for something else is reused | The signed message starts with a tag for this format alone |
| A patch for another app, or a staging patch in production | App id and channel are signed and compared |
| A patch the native app cannot run | ABI version, ABI fingerprint and minimum native version are signed and compared |
| Downgrade or replay of an old patch | A patch must be newer than the native app and than every version seen on its channel from a key not revoked. This is stored on the device |
| One signature on a huge version blocks every later patch | A patch runs only on the major version of its native app. The next major version of the app outranks it |
| Two payloads under one version | A version seen before is accepted only with the same bytes |
| Freeze: the server withholds an update to keep a hole open | A patch expires, after 90 days by default and 366 at most. The built-in UI takes over |
| Clock moved back to revive an expired patch | The latest time seen is stored, and time never goes back past it, until a newer native app is installed |
| Signing key stolen | The app trusts a set of keys. A new app version adds one and revokes another |
| Download cut short | Size and hash do not match. The installed patch stays |
| Process killed during installation | A patch is written aside and becomes current by one rename |
| Power lost during installation | Contents are synced before the name that makes them count, and the name before the next step |
| Damaged state file | Its digest detects it, and a second copy takes over. If both are damaged, the built-in UI starts |
| Damaged patch file | Its digest detects it, and the built-in UI starts |
| A patch that fails or crashes on start | One that reports a failure is quarantined at once. One whose start is cut short is tried once more, because the user or the OS can end a start too. Then the built-in UI starts from then on |
| A huge file exhausts memory | At most 64 MiB of payload and 16 KiB of manifest are read |
| Delivery server compromised | It has no signing key, so it can only withhold or replay, both covered above |

### The signed message

`PatchManifest::signing_message` returns `scion-ota-manifest-v2` and a zero byte, then these strings, each
as its length in 8 bytes and its UTF-8 bytes: app id, channel, version, minimum native version, ABI
fingerprint, payload SHA-256, key id. Then come these numbers in 8 bytes each: format, ABI version,
payload size, issue time, expiry time. All integers are little-endian. Verification uses `verify_strict`
from `ed25519-dalek`; no primitive is Scion's own.

### Expiry, and what it costs offline

Without expiry, whoever controls the network can hold a device on an old patch for ever, and the device
cannot tell. So expiry is checked at installation **and on every start**, offline as well. A device that
stays offline past the date loses the patch, not the app: the built-in UI always works. To keep a patch
going, publish it again under a higher version before it expires.

### Keys

- **Rotate.** Ship an app that trusts both keys: `TrustedKeys::new(old).with_key(new)`. Once enough users
  have it, sign with the new key. A later app version may drop the old one. The versions it signed still
  count against downgrades.
- **Revoke after a theft.** Ship an app with `TrustedKeys::new(new).with_revoked(old)`. Patches of the old
  key stop at the next start. The versions it signed no longer count, so a thief cannot block your next
  patch by signing a high one.
- Both need a new version of the app. Until a user installs it, a stolen key works on that device.

### Installation

`staging/` receives the payload and then the manifest. It is renamed into `patches/<id>/`, the file
`current` is replaced to name it, and the version is recorded. A start that finds the last step missing
completes it. After an interruption anywhere, the device has the old patch or the new one.

Two kinds of interruption are tested, in `src/power_cut_tests.rs`:

- **The process dies.** A real child process is aborted after each single change to the disk. What it had
  written is still there, because the OS did not stop.
- **The power fails.** What was not synced may be missing, torn or out of order. The test logs every
  change, builds each directory that POSIX allows after a cut, and starts the app on it. This is a
  **model**: it shows that the code asks for the right syncs, not that a phone's storage obeys them. On
  Apple systems `sync_all` uses `F_FULLFSYNC`, which asks the drive to empty its cache as well.

### Rollback

A patch that fails to start falls back to the **built-in UI, not to the previous patch**, whose version is
by then too old. The remedy is a new patch with a higher version. The guard ends when the first frame is
mounted: a patch that crashes later starts again the next time. `OtaManager::uninstall` removes a patch
on purpose. Delete the downloaded bundle as well, or the next start installs it again.

## Acceptance criteria

Status is from tests on a macOS host, with the signed files on a real file system. **None of this has been
run on a phone.** Tests are in `crates/scion-ota/tests/attack_tests.rs` unless another file is named.

| # | Criterion | Test | Status |
|---|---|---|---|
| 1 | A genuine patch runs on every start, not only the first | `a_genuine_patch_runs_on_every_start` | Met |
| 2 | A patch for another app is refused | `a_patch_for_another_app_is_refused` | Met |
| 3 | A patch for another channel is refused | `a_patch_for_another_channel_is_refused` | Met |
| 4 | An app that does not state its id, channel and version accepts nothing | `an_app_that_does_not_say_what_it_is_accepts_nothing` | Met |
| 5 | Altering any signed field is detected | `altering_any_field_is_detected` | Met |
| 6 | An unsigned field cannot be added | `a_field_that_is_not_signed_cannot_be_added` | Met |
| 7 | The signed encoding is unambiguous and bound to its purpose | `text_cannot_move_from_one_signed_field_to_the_next`, `a_signature_over_the_message_without_its_domain_is_refused` | Met |
| 8 | A format 1 patch is refused | `a_format_1_patch_is_refused` | Met |
| 9 | A truncated or different payload is refused | `a_payload_that_is_not_the_signed_one_is_refused` | Met |
| 10 | An oversized file is refused without being read whole | `oversized_files_are_refused`, `install::tests::a_large_file_is_not_read_past_the_limit` | Met |
| 11 | A patch for a newer native app, or for another ABI, is refused | `a_patch_for_a_newer_native_app_is_refused`, `a_patch_for_another_abi_is_refused` | Met |
| 12 | The ABI fingerprint covers every tag of the network bridge | `net_tests.rs`: `the_abi_fingerprint_covers_every_tag_of_the_network_bridge` | Met |
| 13 | An older version is refused, after a restart too | `an_older_version_is_refused_after_a_restart` | Met |
| 14 | A patch no newer than the native app is refused on a fresh install | `a_patch_no_newer_than_the_native_app_is_refused` | Met |
| 15 | The same version with other bytes is refused | `the_same_version_with_other_bytes_is_refused` | Met |
| 16 | An expired patch is refused, and an installed one stops | `an_expired_patch_is_refused_and_an_installed_one_stops` | Met |
| 17 | Moving the clock back revives nothing | `moving_the_clock_back_does_not_revive_an_expired_patch` | Met |
| 18 | A patch from the future, or valid for too long, is refused | `a_patch_from_the_future_or_valid_for_too_long_is_refused` | Met |
| 19 | An unknown key is refused | `a_patch_signed_by_an_unknown_key_is_refused` | Met |
| 20 | A key can be rotated without losing the downgrade floor | `a_key_is_rotated_without_losing_the_downgrade_floor` | Met |
| 21 | A revoked key loses its patches and cannot block the next key | `a_revoked_key_loses_its_patches_and_cannot_block_the_next_key` | Met |
| 22 | A process killed after any change to the disk leaves the old patch or the new one, and keeps older ones out | `src/power_cut_tests.rs`: `killing_the_process_at_any_point_leaves_the_old_patch_or_the_new_one` | Met |
| 23 | An incomplete download leaves the installed patch | `an_incomplete_download_leaves_the_installed_patch` | Met |
| 24 | Two processes cannot install at once | `src/power_cut_tests.rs`: `another_process_cannot_install_at_the_same_time` | Met |
| 25 | A damaged state file is replaced from its copy. Two start the built-in UI. Neither lets an older patch in | `a_damaged_state_file_is_replaced_from_its_copy`; `pentest_tests.rs`: `a_torn_state_file_never_lets_an_older_patch_back_in` | Met |
| 26 | A damaged installed patch does not run | `a_damaged_installed_patch_does_not_run_and_is_replaced_by_a_good_one` | Met |
| 27 | A patch that fails to start rolls back to the built-in UI | `a_patch_that_fails_to_start_rolls_back_to_the_built_in_ui`; `ota_tests.rs`: `boot_crash_rollback_quarantines_trapping_wasm_and_falls_back_to_native` | Met |
| 28 | A patch cannot exceed its fuel (executed instructions; translating each function once is not charged) or memory, or use a plugin that was not allowed | `ota_tests.rs`: `wasmi_fuel_exhaustion_traps_and_rolls_back_to_native`, `wasmi_memory_cap_rejects_oversized_guest_and_rolls_back`; `pentest_tests.rs`: `plugins_outside_the_allowlist_are_refused_and_logged` | Met |
| 29 | The CLI signs only what a device would accept | `crates/scion-cli/tests/release_tests.rs`: `publish_signs_only_what_a_device_would_accept` | Met |
| 30 | A release binary or package with an interpreter or code loader is refused | `crates/scion-cli/src/release_audit.rs`: `finds_the_interpreter_and_dynamic_loaders_in_a_release_binary`, `a_packaged_app_with_a_loader_is_refused` | Met |
| 31 | A release build with `ota` does not compile | None. Checked by hand with `cargo check --release -p scion-ui --features ota` | Met, no automated test |
| 32 | Installation survives a real power cut | None. `src/power_cut_tests.rs`: `a_power_cut_at_any_point_leaves_the_old_patch_or_the_new_one` models one, but no device has lost power | **Not met** |
| 33 | Criteria 1 to 28 and 34 to 38 hold on an iPhone and on an Android phone | None | **Not met** |
| 34 | A patch for another major version is refused | `a_patch_for_another_major_version_is_refused` | Met |
| 35 | A staging patch does not raise the floor of production | `a_staging_patch_does_not_block_production` | Met |
| 36 | A newer native app recovers from a clock that was far ahead | `a_new_native_app_recovers_from_a_clock_that_was_far_ahead` | Met |
| 37 | A start cut short once is tried again, and twice in a row is not | `src/power_cut_tests.rs`: `a_start_cut_short_once_is_tried_again_and_twice_is_not` | Met |
| 38 | Each state a power cut may leave, by the rules of POSIX, has the old patch or the new one | `src/power_cut_tests.rs`: `a_power_cut_at_any_point_leaves_the_old_patch_or_the_new_one` | Met |

`python3 scripts/ota-controls.py` switches each control off in turn. The test named for that control has
to fail by its own assertion: a crash, a timeout or another failing test does not count. Run it after a
change to `crates/scion-ota`, after `cargo build -p scion-cli`, whose cleanup then removes each variant.

## Not solved

- **Someone who can write the app's private storage** (a rooted or jailbroken device, a restored backup)
  can delete the state files and so forget the versions and the time seen. The digest on those files finds
  damage, not tampering.
- **Damage to both state files** stops patches until the app is reinstalled. The built-in UI works.
- **Reinstalling the app** forgets them too. The floor is then the native version, and expiry limits
  which older patches are left.
- **A wrong clock.** A fresh device whose clock is behind, but not before the issue date, accepts a patch that
  has expired. A device once set far into the future refuses patches until a newer native app is installed.
- **A thief can still outrank you within a major version** by signing its highest one, until you revoke the
  key or raise the major version.
- **A crash after the first frame** does not quarantine the patch.
- **Reading the module is not metered.** Fuel limits what a patch runs, not the time `wasmi` takes to parse
  and compile up to 64 MiB of signed code.
- **A hostile server can stop `scion ota publish --push`** by claiming a high version is already there. The CLI
  reads that number to prevent a downgrade, and it is not signed. The server can withhold patches anyway.
- **A withheld update cannot be detected**, only outlived: a freeze lasts until the installed patch expires.
- **There is no remote revocation.** It takes a new version of the app.
- **One signature is enough.** Whoever holds the key can sign anything the sandbox allows, until it is
  revoked. There is no second signer and no public log.
- **The CLI reads the signing key from a file.** It does not use a hardware key or a key service.
- **A signed patch can still mislead the user** inside the sandbox, for example with a false login screen.
- **Scion does not download patches.** The app fetches the bundle, and decides when and over what.

## Moving from format 1

Format 1 was in no store release. Its patches are refused and the state it left is not read.

1. Pass the keys and the app's identity to `configure_patch`:
   `AppIdentity::new("com.example.app", "production", env!("CARGO_PKG_VERSION"))`. The version must be the
   one the app really has: it is the oldest patch the app will refuse.
2. Set `[app] bundle_id` and `[ota] min_native_version` in `scion.toml`, or pass `--app-id` and
   `--min-native`.
3. Build the native app again. The ABI fingerprint changed, so its `scion-abi.lock` does too.
4. Sign again, with a version above that of the native app and the same major version. `scion ship` with `[ship] guest` signs the
   guest with the app's own version, so a device refuses that one as no newer than itself; release a patch
   with `scion ota publish`.
