---
name: scion-ship-audit
description: Pre-release verification checklist for a Project Scion app — run scion check/verify/identity, confirm Redacted<T> + SecureStorage secret hygiene, OtaLimits anti-downgrade, PrivacyInfo.xcprivacy, and 16 KB Android ELF alignment before shipping. Read before cutting a release.
---

# Scion Ship Audit — Pre-Release Checklist

Read before cutting a release build or TestFlight/Play upload. Work top to bottom;
every item must be green before `scion ship`.

## 1. Static & behavioral gates
- `scion check --strict` → `PASS`, 0 diagnostics (SCION001–SCION015). No raw hex in
  UI (SCION009), no float money/domain floats (SCION010), 4-state Query + pooled
  LazyList (SCION011), pure domain crates (SCION012), generated docs up to date
  (SCION013).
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

## 3. OTA safety (if OTA is enabled)
- Every patch is Ed25519 + SHA-256 + ABI-fingerprint verified AND passes the
  monotonic anti-downgrade check (version strictly exceeds
  `max(base_version, last_installed_version)`) — confirm your release bumps it.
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
  `.cargo/audit.toml`).

## 6. Ship
- `scion ship --platform ios` / `--platform android --format aab`
  (`--dry-run` first to inspect the generated `Info.plist` / manifest / signing).
- Re-run `scion verify` on the built artifact's app graph; archive the JSON report
  with the release.
