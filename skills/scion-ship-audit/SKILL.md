---
name: scion-ship-audit
description: Pre-release verification checklist for a Project Scion app — run scion check/verify/identity, confirm Redacted<T> + SecureStorage secret hygiene, OtaLimits anti-downgrade, PrivacyInfo.xcprivacy, and 16 KB Android ELF alignment before shipping. Read before cutting a release.
---

# Scion Ship Audit — Pre-Release Checklist

Read before cutting a release build or TestFlight/Play upload. Work top to bottom;
every item must be green before `scion ship`.

## 1. Static & behavioral gates
- `scion check --strict` → 0 diagnostics, and `PASS` once the iOS release is built (SCION001–SCION028). No raw hex in
  UI (SCION009), no float money/domain floats (SCION010), 4-state Query and lists
  built with `virtual_list` (SCION011), pure domain crates (SCION012), generated docs
  up to date (SCION013), and a crate's dependencies obey its layer (SCION026–SCION027).
- `scion doctor` → `PASS`. Besides toolchains, it audits the app against App Store
  and Google Play rules; `scion ship` runs it too.
- `scion verify` → `"passed": true`, 0 violations, **P99 frame compute < 2.0 ms**
  across the device matrix, light/dark, and font scales. Investigate any
  truncation/overflow/overlap/zero-area/44x44 violations before shipping.
- `scion identity --tolerance 0.5` → cross-platform layout parity green and all
  interactive controls `>= 44 x 44`.
- `cargo clippy --workspace --all-targets --no-deps -- -D warnings` → 0 warnings.
- `cargo test --workspace` → all green (domain money math, checkout idempotency,
  prompt-injection/redaction, DDD boundary test).

## 2. Secret & PII hygiene
- Tokens, refresh tokens, API keys, passwords live in `SecureStorage`
  (Keychain / KeyStore) — NEVER plaintext `storage::kv()` (SCION008 enforces).
- PII and secrets in `Store`/`Signal` state and logs are wrapped in `Redacted<T>`
  so `Debug`/`Display`/serialization render `[REDACTED]`. Verify shipping address
  fields (recipient, phone, street) are `Redacted<String>`.
- No secrets in the repo, in `scion.toml`, or in OTA `.wasm` payloads.

## 3. Release binaries and OTA
- `scion check --strict --require-tools` → `release_binary_audit` is `pass`, not
  `skipped`: the audited binary is what this source builds. The receipt lists its SHA-256.
- The `scion ship --json` report lists `audited_binaries`, and the `sha256` of the package you
  upload is the one in `artifacts`. Read every `warning:` note.
- Release builds hold no `wasmi`, code loader or DevTools server (SCION016, both platforms;
  policy and limits in Scion's `docs/IOS_DEPLOY.md`). Never work around it. The rest of this
  section is for debug builds and development hosts, which can run a patch.
- Every patch is signed for one app, channel, minimum native version and ABI, and
  expires. Its version must exceed the native app's and every version the device has
  seen — confirm your release bumps it. `AppIdentity` gets the app's real version.
  Threats, key rotation and limits: Scion's `docs/OTA_SECURITY.md`.
- `OtaLimits` (fuel_per_dispatch, memory_pages, max_ops_per_frame) are set; the
  host falls back to native AOT on exhaustion.
- `[ota.allowed_plugins]` lists only plugins the patch is permitted to drive.
- The release `.wasm`/bridge ships zero `window.scionAgent` / inspection hooks
  (`scion web build --release` strips them).

## 4. Store/platform requirements
- iOS: `PrivacyInfo.xcprivacy` is present and lists every required-reason API and
  tracking domain; `Info.plist` has a non-empty usage description for every
  privacy-sensitive capability (camera, location, Face ID, Bluetooth, mic, speech,
  health, NFC, tracking) your plugins declare.
- Android: release ELF `.so` libraries pass **16 KB `PT_LOAD` page alignment**
  (`scion ship` verifies); `AndroidManifest.xml` declares exactly the permissions
  your plugins need, no more.
- App Tracking Transparency prompt precedes any tracking SDK init; GDPR consent
  gate precedes ad SDK init.

## 5. Supply chain
- Every `scion-plugin.toml` / `scion.lock` artifact URL is `https://` with a
  lowercase SHA-256 digest; runner SDKs / `.scion-pkg` carry a detached Ed25519
  `.sig`. Archive extraction rejects Zip-Slip entries.
- `cargo audit` / `cargo deny` clean (or every advisory explicitly justified in
  `deny.toml`, see docs/DEPENDENCY_ADVISORIES.md).

## 6. Ship
- `scion ship --platform ios` / `--platform android --format aab`
  (`--dry-run` first to inspect the generated `Info.plist` / manifest / signing).
- Re-run `scion verify` on the built artifact's app graph; archive the JSON report
  with the release.
