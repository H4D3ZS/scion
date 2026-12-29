# Android: credentials, biometrics, keys and proof of a genuine app

A13, 2026-12-29. Code read at `07f0bf1`; the commits since `32ec6c7` changed documents only. Nothing was built or run. Companion documents:
[signing-and-play.md](signing-and-play.md), [gap-matrix.md](gap-matrix.md).

**Sources.** `file:line` is Scion at HEAD. `Store` is `ScionSecureStorage.java`, `Host` is `ScionHost.java`. **[Google]** is Google's documentation, listed at the end. **[measured]** was read out of
published archives ([closure-cost.txt](../commerce/android/data/closure-cost.txt)). **[P2]** is P2's emulator evidence. **[inferred]** is reasoning nothing here confirmed.

## Summary

- **A new defect: secrets are backed up without their key.** After moving to a new phone, `SecureStorage::get` will return an error for every stored value (§1). No Scion manifest sets backup rules. **Fix this before any app stores a session.**
- **Biometrics proves nothing to the app's data.** The prompt answers yes or no, and no key is tied to it (§2).
- **Passkeys: I disagree with A14's "platform API first".** Google tells apps to use the library, and the platform class documents only a type for passwords (§3).
- **Play Integrity is not Android's App Attest.** They answer different questions. The closer match is hardware key attestation, a platform API that needs no library (§4).
- **`EncryptedSharedPreferences` stays unused, rightly.** Google has deprecated it.

## 1. `SecureStorage` and the Android Keystore

### What it does

An AES-256-GCM key that never leaves the Keystore encrypts each value, and the result is stored in the private preferences file `scion_secure` (`Store:32-77`). P2 saw it work on the real Keystore of an emulator, **across a restart of the app** **[P2]**. It adds no library.

`EncryptedSharedPreferences` would have been the usual choice. Google deprecated it in version 1.1.0, and its own page warns about the same backup problem as below **[Google]**. Do not adopt it.

### C1. Backup copies the values and not the key (high)

| Step | Evidence |
|---|---|
| Android backs up an app's preferences files by default. `allowBackup` is `true` unless the manifest says otherwise | **[Google]** |
| Scion writes no `allowBackup`, no `dataExtractionRules` and no `fullBackupContent`, in any manifest | no match in `crates`, `templates`, `scripts`, `examples`; the manifest is `ship.rs:1534-1577` |
| So `scion_secure` is copied to the cloud, or to the new phone. The Keystore key is not | Google's warning for `EncryptedSharedPreferences` describes exactly this |
| On the new phone `get` finds the value, finds no key, **makes a new one**, and fails to decrypt | `Store:36-48`, `:80-92` |
| Rust receives `PlatformError::System("Keystore JNI: …")`, not `None` | `secure_storage.rs:24-32` |

**[inferred: the chain was read, a restore was never run.]** An app that treats an error as "try later" is stuck: it can neither read the session nor see that it is gone. Writing a new value repairs that one key.

The same backup carries `scion_permissions`, which records which permissions the user has answered (`Host:906-907`). On the new phone an unanswered permission can then read as `Denied`, and the app sends the user to Settings instead of asking.

**Fix, in three parts:**

1. **Exclude both files.** `write_android_resources` (`app_icon.rs:134`) writes `res/xml/scion_backup.xml` and `scion_extraction.xml`, and the manifest names both: `fullBackupContent` for Android 11 and older, `dataExtractionRules` for 12 and later. Exclude for the cloud **and** for device transfer. Setting `allowBackup="false"` is not enough: on some makers' phones it does not stop a direct transfer **[Google]**. It would also throw away the user's ordinary data.
2. **A lost key is an answer.** `get` must not create a key. If a value exists and cannot be decrypted, delete it and return `Ok(None)`, with one log line. A lost session means sign in again.
3. **A test**: write with one key, delete the key, read. P5's stand-in Keystore on a desktop JVM can run it. Then once on the emulator with `bmgr`, which is the only proof of part 1.

**Embedding.** In a host app the host's manifest decides, so the rules must be documented for hosts. Merging them from the library would conflict with the host's own.

### Other gaps

| # | Sev. | Gap | Note |
|---|---|---|---|
| C2 | medium | `delete` cannot report a failed write (`Store:95`). Known, and confirmed by P2 | A sign-out that did not happen matters. Return a message, as `set` does |
| C3 | medium | The name of the value is stored in clear, and is not tied to the ciphertext. Someone who can edit the file can swap two values | Pass the name as GCM's associated data. **It changes the format**: use a new alias, `scion.secure.v2`, and read the old one once |
| C4 | low | No option for values that only an unlocked phone, or a fresh biometric, may open | See §2 |
| C5 | low | No StrongBox, and no way to know what protects the key | Offer it as a preference. Many phones have none, and asking for it can fail |

**Do not turn on `setUnlockedDeviceRequired` for everyone.** On Android 12 to 14 it has bugs: removing the screen lock deletes the keys **[Google]**.

## 2. Biometrics

| | At HEAD | Evidence |
|---|---|---|
| The prompt, platform `BiometricPrompt` | works from API 28, by reading | `Host:1442-1477` |
| Can it be used? | from API 29. API 28 always says no, though the prompt would work | `Host:1430-1436` |
| PIN fallback | from API 30 | `Host:1452-1455` |
| Late answers from a closed activity | handled, by request id | `sdk/mod.rs:840-859` |

| # | Sev. | Defect | Fix |
|---|---|---|---|
| **B1** | **high for finance apps** | **No key is tied to the prompt.** It answers yes or no in Java. On a tampered phone that answer can be faked, and the secret was never locked | Below |
| **B2** | medium | **Weak face unlock is accepted without a word.** With no PIN fallback the code sets no authenticator, and the default is then the weaker class **[Google]** | Ask for the strong class by default. Weak only by request |
| **B3** | medium | **"Can authenticate" and the prompt ask different questions.** The check always asks about biometrics, so a phone with only a PIN says no, though the prompt with fallback would accept it | Ask with the same set, as Google says to |
| **B4** | low | `AuthenticatedWithFallback` is never returned on Android: every success is sent as 0 (`Host:1464`), while the Rust side expects 1 for a PIN | Android 11 and later says which one was used |
| **B5** | low | Failures lose their reason. "No finger enrolled", "locked out" and "hardware busy" all become `Failed` | Pass the code. Lockout is `Blocked(Lockout)` |

**The contract.** Two calls, and their names must not blur the difference:

```rust
/// Asks the person. Good for hiding a screen. It protects no data.
biometrics::confirm(Prompt) -> Outcome<Method>            // Method::{Strong, Weak, DeviceCredential}

/// Opens one stored secret. Without the finger, the Keystore refuses to decrypt.
secure::open_locked(key, Prompt) -> Outcome<Secret>
```

`open_locked` uses a key made with `setUserAuthenticationRequired(true)` and passes the cipher to the prompt as a `CryptoObject`. A key like that is **destroyed for good when a new finger is enrolled** **[Google]**. That is the point of it, and it needs an outcome of its own: `Blocked(KeyInvalidated)`, on which the app asks for the password once and stores the secret again.

| Outcome | When |
|---|---|
| `Passed` | Confirmed, or decrypted |
| `NotExecuted(UserDeclined)` | Cancelled |
| `Blocked` | Nothing enrolled, locked out, key invalidated, app not in front |
| `Unsupported` | No hardware, or the phone is too old |
| `Failed` | Anything else, with Android's code |

There is no `Inconclusive` here: the answer is local and final.

## 3. Signing in: passkeys, passwords, Google

### Library or platform

A14 recommends the platform's `android.credentials` first, and "unsupported" below API 34. Two facts from Google's reference speak against that:

- The class page says "an application should call the Jetpack CredentialManager apis instead of directly calling these framework apis".
- The platform's `Credential` class has **one** type constant, for passwords. A passkey request is a type string and a bundle of keys whose names are defined **in the library**. Using them directly means copying the library's private contract.

| | Platform only | Library |
|---|---|---|
| Works from | API 34 | API 28 for passkeys, 23 for passwords |
| Cost | none | 11.0 MB in 53 archives, before shrinking. 35 are androidx **[measured]** |
| Sign in with Google | not documented | yes, with a third library, `googleid` |
| Risk | Google can change the contents | Google's supported path |

**Recommendation:** the library, in the existing `passkeys` and `google-auth` plugins, on the Gradle path. **If the owner rules out androidx in every app, passkeys become platform-only and experimental**, and Sign in with Google goes to the browser. The catalogue pins library 1.3.0 (`catalog.toml:476-512`); the current one is 1.6.0.

### The contract

```rust
credentials::sign_in(&[Passkey(request_json), Password, Google { server_client_id, nonce }]) -> Outcome<Credential>
credentials::create_passkey(request_json) -> Outcome<ResponseJson>
credentials::signed_out()                 -> Outcome<()>
```

- **One call with several options**, because Android shows one sheet for all of them. Apple's works differently. A shared name is fine; the options are not the same list.
- `request_json` comes from the server and `ResponseJson` goes back unread. **Scion must not parse, check or log either.** The server owns the challenge.
- A Google sign-in returns an ID token. **The app must never trust its contents**: the server checks the signature, the audience and the nonce. The nonce comes from the server.
- `signed_out()` clears the automatic choice, or the next user of the phone is signed in as the last one.
- The bottom sheet can be empty: Google leaves out accounts that need attention. So a plain "Sign in with Google" button must exist beside it **[Google]**.
- Needs an activity. Google warns of a leak if the activity is replaced during the call, and gives a wrapper for it.

| Outcome | When |
|---|---|
| `NotExecuted(UserDeclined)` | The sheet was closed |
| `NotExecuted(NothingSaved)` | No credential. **Not an error**: show the sign-up form |
| `Blocked(Association)` | `assetlinks.json` is missing or has the wrong fingerprint. The commonest failure in production, because Google holds up to three keys ([signing-and-play.md](signing-and-play.md) §3) |
| `Blocked(Provider)` | No password manager on the phone |
| `Unsupported` | Too old |
| `Inconclusive` | The server did not answer. **The account may exist**: ask before creating another |

**Restoring a session on a new phone.** Google's Restore Credentials does it with a key that Play services carries over, whatever the backup setting. It is the right companion to C1: **do not back up the session, restore it.** Later, and only with the library.

**If an app creates accounts, Play requires a way to delete them**, inside the app and on a web page **[Google]**. That is work for the app, and worth a line in the scaffold.

## 4. Is this a genuine app on a genuine phone?

The brief calls Play Integrity the counterpart of App Attest. **It is the nearest product, but it answers a different question.** App Attest makes a key on the phone and signs with it, with no fresh call to Apple each time **[general]**. Play Integrity asks Google for an opinion each time. Android has both ideas, separately:

| | **Play Integrity** | **Key attestation** |
|---|---|---|
| Says | The app is the one Play knows, was installed by Play, and the phone is certified | This key lives in this phone's secure hardware, and the system was booted unmodified |
| Kind | A verdict from Google, for one request | A chain of certificates, for one key |
| Needs | `play:integrity` 1.7.0: 2.0 MB in 21 archives, 17 androidx **[measured]**. A Google Cloud project | **Nothing.** Platform API from 24, required of phones since 26 |
| Phones without Google | no | mostly yes |
| Limit | 10,000 requests a day by default | none |
| Who checks | Google's server, through yours | Your server: the chain, Google's roots, the revocation list |
| Like App Attest | in purpose | **in mechanism** |

**Recommendation: Play Integrity as a plugin, for apps that need it. Key attestation later**, as `secure::device_key()`, because it serves payments and enterprise sign-in and costs nothing to apps that do not use it.

### Contract for Play Integrity

```rust
integrity::prepare(cloud_project: u64)   -> Outcome<()>              // early; takes seconds
integrity::token(request_hash: [u8; 32]) -> Outcome<IntegrityToken>  // for one server request
```

1. **The app never sees a verdict.** The token is opaque and goes to the server, which asks Google to open it. There must be no `is_genuine() -> bool` in Scion, because the attacker owns the phone that answers.
2. **The hash covers the request it protects.** The server recomputes it. Otherwise a good token from one phone serves another. The standard request also stops replays; the classic one leaves that to you.
3. **The server decides in steps**: allow, ask for more, or refuse. A verdict is one signal.
4. **No answer is `Inconclusive`, never "genuine" and never "attacker".** Google can be down, and people have old Play apps.

| Verdict, on the server | Meaning |
|---|---|
| `PLAY_RECOGNIZED` | The binary is Play's. **An app you install by hand is not**, so development and CI builds need their own rule |
| `LICENSED` | This account got it from Play |
| `MEETS_DEVICE_INTEGRITY` | A certified phone. From Android 13, with proof from the hardware |
| `MEETS_STRONG_INTEGRITY` | From Android 13 it also needs a security update from the last year. Many honest people have none |
| nothing | Rooted, tampered, **or an emulator** |

So an emulator can never show `Passed` here, and neither can P2's setup.

## 5. Order of work

1. **C1.** Small, needs no ruling, no library and no account.
2. C2, then B2, B3, B4.
3. `open_locked`, which is B1. Then C3, which changes the stored format, so do it once.
4. The Maven path ([play-billing-contract.md](../commerce/android/play-billing-contract.md) §2), then the passkey plugin.
5. Play Integrity, when an app asks for it.

Items 1 to 3 use only platform APIs, so **the androidx ruling does not hold them up**.

## 6. How to test it

| Test | Needs | State now |
|---|---|---|
| Key lost, then `get` | The JVM harness | not executed |
| Backup and restore with `bmgr` | The emulator, when free | not executed |
| Biometric success, cancel, PIN, new finger enrolled | The emulator has a pretend sensor | not executed |
| Passkey, whole round | A domain with `assetlinks.json`, a test server, an image with Google services | **blocked** |
| Play Integrity | A Google Cloud project; for `PLAY_RECOGNIZED`, an app installed from Play | **blocked** |
| Hardware-backed keys, StrongBox, real sensors | A phone | **blocked** |

## Sources and limits

**Google, read 29 December 2026:** [Auto Backup](https://developer.android.com/identity/data/autobackup) ·
[`EncryptedSharedPreferences`](https://developer.android.com/reference/androidx/security/crypto/EncryptedSharedPreferences) ·
[`KeyGenParameterSpec.Builder`](https://developer.android.com/reference/android/security/keystore/KeyGenParameterSpec.Builder) ·
[biometric guide](https://developer.android.com/identity/sign-in/biometric-auth) ·
[`BiometricPrompt.Builder`](https://developer.android.com/reference/android/hardware/biometrics/BiometricPrompt.Builder) ·
[Credential Manager](https://developer.android.com/identity/credential-manager) ·
[its prerequisites](https://developer.android.com/identity/credential-manager/prerequisites) ·
[platform `CredentialManager`](https://developer.android.com/reference/android/credentials/CredentialManager) ·
[platform `Credential`](https://developer.android.com/reference/android/credentials/Credential) ·
[passkeys](https://developer.android.com/identity/passkeys) ·
[Sign in with Google](https://developer.android.com/identity/sign-in/credential-manager-siwg) ·
[Restore Credentials](https://developer.android.com/identity/sign-in/restore-credentials) ·
[Play Integrity](https://developer.android.com/google/play/integrity/overview) ·
[verdicts](https://developer.android.com/google/play/integrity/verdicts) ·
[limits](https://developer.android.com/google/play/integrity/setup) ·
[key attestation](https://developer.android.com/privacy-and-security/security-key-attestation) ·
[account deletion](https://support.google.com/googleplay/android-developer/answer/13327111).

**From general knowledge:** how App Attest works; that StrongBox is missing on many phones; that the emulator has a pretend fingerprint sensor.

**Not assessed:** any of it on a phone; whether a provider accepts a request made through the platform API alone; what the libraries add to an app's size.
