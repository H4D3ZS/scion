# Project Scion — Security Audit (2026-12-09)

Scope: the Scion framework **and** the iOS/Android apps it generates. Source-level review
of the security-critical surfaces. Severity = practical impact × exploitability for a Rust
mobile UI framework that ships signed apps and runs signed OTA WASM.

## Verdict
The security-sensitive core is **well-built**. OTA update verification, the wasmi sandbox, the MCP
auth model, and the **pinned-hash supply-chain** are genuinely strong. After a second pass
distinguishing *defects* from *intended design*, the real surviving findings are small: a CI-only
signing-secret hardening nit (H1, since fixed for the signing tools) and a latent `Debug` key leak (M1). Items originally flagged as
M2/L2 were **withdrawn** as intended design (see "Reassessment"). Remaining items are decisions for
the app author, not framework bugs.

## Reassessment (after design review — corrections to the first pass)
- **WITHDRAWN — "optional signature" (was L2):** `scion.lock` pins the artifact SHA-256 in a trusted,
  developer-managed lockfile (like `Cargo.lock`/`go.sum`); the expected digest comes from there, and
  `validate_fetch_url` enforces **https-only** for production fetches. Pinned-hash *is* authenticity;
  the optional Ed25519 is defense-in-depth. Correct by design — not a weakness.
- **WITHDRAWN (mostly) — "enforce https for remote AI" (was M2):** LAN inference over `http://` to a
  local `llama-server`/Lemonade/FastAPI is an explicit, documented feature; the supply-chain path
  separately forces https, proving the http-allowance here is deliberate. Residual: a *cloud* key over
  http is the operator's choice; a request timeout is a minor robustness add. No framework fix needed.
- **DECISIONS, not defects:** M3 (`allowBackup` default) and L1 (`autoVerify`) may be intentionally
  left to the app author; L3 (router gate is UI-level) was always advisory.

---

## Findings

### H1 → reclassified MEDIUM/CI-only (was HIGH)

**H1 — [FIXED for the signing tools] Release signing passwords exposed via process arguments** · `crates/scion-cli/src/ship.rs:1811-1814`
> Reassessed: negligible on a single-user dev machine; only matters on shared CI runners / multi-user
> hosts where `ps` or job logs are readable. Not a feature (no upside to `pass:{cleartext}`), but
> not HIGH. Keep as CI hardening.
`apksigner sign` is invoked with `--ks-pass pass:{ks_pass}` **and** `--key-pass pass:{key_pass}`,
interpolating the cleartext **release** keystore + key passwords into argv. Any local user can read
them via `ps`/`/proc/<pid>/cmdline`; they also land in CI job logs and shell history. This is the
production upload key.
*Fix:* the passwords already resolve from env (`SCION_ANDROID_KEYSTORE_PASS`/`SCION_ANDROID_KEY_PASS`),
so pass `pass:env:SCION_ANDROID_KEYSTORE_PASS` / `pass:env:SCION_ANDROID_KEY_PASS` (apksigner reads the
env var itself), or `pass:file:<path>`/stdin. Never `pass:<cleartext>`.
*Status: fixed for the signing tools.* `apksigner` and `jarsigner` now read release passwords from their
environment, so the passwords are not in those tools' arguments. `scion ship` refuses
passwords as flags (`--ks-pass`, `--key-pass`, `--p12-password`); it takes `SCION_ANDROID_KEYSTORE_PASS`,
`SCION_ANDROID_KEY_PASS` and `SCION_IOS_P12_PASSWORD`, or each name with `_FILE` for a file to read. Still
open: `scion deploy` accepts `--p12-password`.

### MEDIUM

**M1 — Remote AI API key leaks through `Debug`** · `crates/scion-ai/src/remote.rs:37-43`
`RemoteOpenAiEngine` derives `Debug` while holding `api_key: Option<String>` in cleartext, so
`{:?}` (logs, `panic!`, error chains, `#[derive(Debug)]` parents) prints the bearer key. The
workspace already has `scion_core::Redacted<T>` built for exactly this.
*Fix:* store the key as `Redacted<String>` or hand-write `Debug` to mask it.

**M2 — [WITHDRAWN: intended LAN feature — see Reassessment] Remote AI allows cleartext endpoints + no request timeout** · `crates/scion-ai/src/remote.rs:95-101,130-138`
`base_url` may be `http://…` and the code sends `Authorization: Bearer <key>` regardless → key sent
in cleartext on LAN/cloud. `ureq` calls also set no timeout, so a hung endpoint blocks the caller
indefinitely.
*Fix:* reject (or loudly warn) `http://` when an API key is set; set connect/read timeouts. Consider
that `ureq` follows redirects — ensure the `Authorization` header isn't replayed cross-host.

**M3 — Generated Android app allows backup by default** · `templates/android-runner/AndroidManifest.xml` (and the ship-rendered manifest)
`android:allowBackup` is not set, so it defaults to **true**. App-persisted data is extractable via
`adb backup` and cloud backup — meaningful for a framework whose selling point includes token
storage.
*Fix:* set `android:allowBackup="false"` (or ship explicit `dataExtractionRules`/`fullBackupContent`)
in both the runner template and the `scion ship` manifest renderer.

### LOW / HARDENING

- **L1 — App Links verification / custom-scheme trust** · `crates/scion-cli/src/links.rs:106-131`
  The https App Link `<intent-filter>` should carry `android:autoVerify="true"`, otherwise other apps
  can also claim the host (link hijack). Custom schemes (`lippie://`) are inherently claimable by any
  installed app — document that deep links must never carry auth tokens/secrets. (Good: `xml_escape`
  is applied to scheme/host, so no manifest injection.)
- **L2 — [WITHDRAWN: pinned-hash via scion.lock IS authenticity — see Reassessment] Plugin/runner authenticity is optional** · `crates/scion-cli/src/supply_chain.rs`
  Integrity (SHA-256) is required but the Ed25519 detached signature is *optional*. SHA-256 alone is
  integrity, not authenticity — if the expected digest travels with the artifact it proves nothing.
  Require the signature (or a digest pinned via a trusted channel) for anything fetched remotely.
- **L3 — Router gate is a UI guard, not an authz boundary** · `crates/scion-router/src/lib.rs:99-136`
  `apply_gate` correctly re-runs after deep-link navigation (no deep-link bypass), but it only swaps
  the visible stack. Sensitive data/actions must still enforce real (server-side) authorization; the
  gate predicate must not be treated as a security boundary.
- **L4 — Dev APK packager uses a well-known debug key via argv** · `scripts/package-android-apk.sh:84-90`
  `pass:android` on argv is fine for a throwaway debug keystore, but it's the same anti-pattern as H1;
  keep it strictly dev-only and never reuse the shape for release.
- **L5 — MCP HTTP server is single-threaded/blocking** · `crates/scion-cli/src/mcp.rs:119-140`
  One slow client blocks the accept loop (dev server, loopback-default, token-gated off-loopback) —
  acceptable, noted for completeness.

---

## What's solid (verified, not assumed)

- **OTA crypto** (`scion-ota/src/crypto.rs`): Ed25519 `verify_strict` (rejects non-canonical/
  small-order), signing message binds version + ABI version + native-ABI fingerprint + wasm SHA-256;
  both the wasm hash *and* the signature are checked **before** any byte reaches wasmi.
- **OTA manager** (`manager.rs`): monotonic **anti-downgrade** floor = `max(base, last_installed)`,
  rejects `<=` (version is signed ⇒ unforgeable), boot file-lock, crash-loop quarantine
  (`bad_patches.json` + `pending_patch.lock`), `catch_unwind`, atomic temp-rename writes.
- **wasmi sandbox** (`runtime.rs`): pure interpreter (no JIT), `consume_fuel` refilled per dispatch,
  `StoreLimits` memory/table caps, exactly **3 bounded host imports** (measure_text / emit_effect /
  log) — no filesystem or network exposed to guest wasm; every guest-memory read is bounds-checked
  and outputs are size-capped.
- **MCP** (`mcp.rs` + `main.rs`): constant-time bearer compare (`bytes_eq_ct`); non-loopback bind
  generates and requires a random 32-byte `SCION_MCP_TOKEN`; store/history exposure is
  `#[cfg(debug_assertions)]`-only; web dev-bridge gated behind `cfg!(debug_assertions)`.
- **iOS app** (`Info.plist`): no `NSAppTransportSecurity` → ATS stays on (HTTPS enforced, no cleartext
  exceptions).
- **General**: `unsafe` quarantined to FFI crates; `scion-router` is `#![forbid(unsafe_code)]`;
  `Redacted<T>` secret type exists; `verify_release_profile` enforces `strip=symbols` + size opt
  (debug_assertions stripped from release).

---

## Coverage & what remains
Audited: OTA (crypto/manager/wasmi runtime), MCP server + CLI wiring, AI remote path, generated
iOS/Android artifacts, the release signing path, router/deep-link auth, supply-chain verify.

Not yet deep-audited (recommended next): `scion-platform` SecureStorage concrete Keychain/KeyStore
backends; `scion-android` JNI packed-array decode bounds; `scion-wasm-abi` `decode_*` bounds on
host↔guest wire; `scion-ios` objc2 FFI internals; `scion-web`. Also run `cargo audit` + `cargo deny`
against `Cargo.lock` for dependency CVEs (the `scion ship` pre-flight expects cargo-audit).
