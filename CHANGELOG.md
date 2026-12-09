# Changelog

All notable changes to Project Scion. This project follows [Semantic Versioning](https://semver.org).

## [0.3.0] — 2026-12-09 — Open-Core Framework Freeze

The first open-core release: a frozen, audited, dual-licensed (`MIT OR Apache-2.0`) framework
surface that user apps (e.g. `scion-commerce`) build against as path/pinned dependencies.

### Core runtime & layout (`scion-core`, `scion-layout`)
- Flat `SlotMap<NodeId, UiNode>` arena, `Copy` `Signal<T>` with fine-grained dependency tracking,
  BLoC `Store<B>` / `Selector<T>` / `Effect`, seekable `VirtualClock`, and minimal-delta `MutationOp`
  frame diff queue.
- 120–200 FPS engine: `DirtyKind::PaintOnly` + `MutationOp::SetTransform` GPU fast path,
  velocity-retaining `SpringSpec`, `.on_pan` with deterministic axis lock, `.shared_element` hero
  transitions, `.keyboard_docked()`, `Shimmer`, `entrance_stagger`, haptics; 2.0 ms P99 frame budget gate.
- `Store::then_if(event, predicate, callback)` post-mutation conditional dispatch.
- Cross-platform layout-identity & accessibility engine (`audit_identity`): parity/spacing/alignment
  drift + `44×44` touch-target detection (`scion identity`).
- `Query<T>` declarative async data (`Idle/Loading/Ready/Stale/Error`, stale-while-revalidate).
- `MainThreadWaker` + `Effect::task` executor-agnostic async; `FocusManager` + keyboard avoidance;
  `FontAsset`/`register_font`; bounded LRU `ImageCache`; `Redacted<T>` secret masking; `tr!`/`LocaleStore`.

### Navigation (`scion-router`)
- `Router<R>` native stack/tabs/bottom-sheet router over `Store<RouterBloc<R>>`.
- `Router::gate(predicate_fn, fallback)` auth gate with primary-stack save/restore (`refresh_gate`, `is_gated`).
- Macro-free typed `DeepLinkTable` (`.link0/.link1/.link2` over `FromSegment` for `String`/`i64`/`u64`/`bool`).

### Platform & networking (`scion-platform`)
- OS-native `http::Api` (NSURLSession / HttpURLConnection — zero `rustls` bloat) with `HttpRequest`/
  `HttpResponse` builders and a deterministic `MockHttp`.
- Tier-A capability traits + mocks: `SecureStorage`, `Clipboard`, `Haptics`, `WebAuth`, `Location`,
  `CameraCapture`, `Biometrics`, `PushToken`, `DeepLinks`, `QrScanner`, `PhotoPicker`, `ShareSheet`.
- `storage::kv()` typed key-value + `storage::open_db` versioned WAL SQLite (feature `sqlite`).

### Native AI (`scion-ai`)
- Zero-bridge `LlmEngine` + `AiEffect::stream_chat` + `HybridRouterEngine` (Apple FM → local llama →
  remote) with `thinking_budget`, `CancelToken`, `ModelManager` (atomic SHA-256-verified GGUF),
  `DeviceMemoryGuard` quant/context sizing. Heavy backends (`local-llama`, `local-candle`) opt-in only.

### Plugins (`scion-plugin`)
- 150-plugin curated catalog (`plugins/catalog.toml`, 12 categories) with typed `PluginCatalog` search.
- Deterministic Tier A (pure-Rust `http::Api`) / Tier B (built-in OS framework bridge) / Tier C
  (external artifact manifest) crate generator with `MockPlugin` doubles.
- `scion plugin search | info | add` (wires `Cargo.toml`, `scion.toml`, `[ota.allowed_plugins]`).

### OTA & Web (`scion-ota`, `scion-wasm-abi`, `scion-web`)
- Ed25519 + SHA-256 + ABI-fingerprint-verified `.wasm` hotfixes in the `wasmi` pure interpreter;
  monotonic anti-downgrade; `OtaLimits` fuel/memory/op-cap sandbox with native AOT fallback.
- Browser/wasm preview bundles; release builds strip the `window.scionAgent` bridge.

### Security hardening
- MCP loopback lock + `SCION_MCP_TOKEN` bearer auth; HTTPS-only + SHA-256 + Ed25519 supply-chain
  artifacts; Zip-Slip-safe archive extraction; bounds-checked decoders with adversarial tests;
  `SCION008` forbids secrets in plaintext `storage::kv()`.

### Tooling (`scion-cli`)
- `scion new | doctor | check | docs | device | dev | mcp | verify | identity | ship | sdk | skills |
  plugin | cache | clean | go | gc`.
- `scion check` guardrails `SCION001–SCION012` incl. anti-slop/DDD lints: `SCION009` no raw hex in
  UI, `SCION010` no float money / domain floats, `SCION011` 4-state `Query<T>` + pooled `LazyList`,
  `SCION012` pure `domain-*` crates.
- `scion verify` Universal Device Matrix audit (21 scenarios, light/dark, font scales, 44×44, overlap,
  truncation) + 42 parity cases + interaction + P99 frame-budget report.
- `scion go` live device preview (tokenized LAN QR + `adb reverse` / `iproxy` USB forwarding, no
  `.ipa`/`.apk` rebuild). `scion dev` / `scion verify` `--screen <route>` deep-launch.
- `scion docs --llms [--index | --topic <name>]` structured `llms.txt` (API/Rules/Parity/Migration topics).
- Progressive-disclosure agent skills (`scion-ui-craft`, `scion-rust-ddd`, `scion-ai-patterns`,
  `scion-ship-audit`, + React Native / Flutter migration) and a lean `<100`-line `AGENTS.md`
  (`scion skills list | install`, `scion new --with-skills`).
- Build acceleration: zero-bloat `[profile.*]`, `ScionCargoRunner` shared versioned
  `~/.scion/cache/target`, isolated `wasm-target`, `sccache`/`lld`/`mold` auto-detect,
  `scion cache status | prune` with an 8 GB LRU ceiling.
- `scion ship` pure-Rust iOS/Android signing, auto `PrivacyInfo.xcprivacy`, 16 KB Android ELF
  alignment, `[links]` → `CFBundleURLTypes` / `<intent-filter>`.

<!-- FREEZE-FILL: preventative-hardening (TextMeasurer+RTL, SemanticsNode, Lifecycle/StateSnapshot,
     PlatformView/WebView/RichTextInput/ScrollAxisLock, ELF64 doctor preflight, AOT-vs-wasmi
     dual-target parity, docs --write + SCION013, --strict spanning SCION001-015) -->
<!-- FREEZE-FILL: release-pipeline (--stage dev|post-dev|production, content-addressed native shell
     cache, cache-hit .wasm re-sign, scion ota publish, scion open ios, scion ship --status) -->
### Security audit — adversarial pentest (failing-then-passing regression per finding)
Reference app `scion-commerce` (commerce logic, indirect prompt injection, secret redaction) —
4 confirmed findings fixed, 9 probes clean:
- **Stripe lost-reply double charge**: a payment whose gateway reply was lost could be re-submitted
  and charged twice; the `IdempotencyKey` is now honored across the lost-reply path.
- **Stale price on same-variant merge**: merging a cart line for an already-present variant kept
  the old unit price; totals now re-derive from the current catalog price.
- **Negative stored prices/totals accepted**: negative `Money` could enter via stored/offline
  catalog data and drive a negative charge; domain constructors now refuse negative minor units
  and the gateway refuses non-positive amounts.
- **Confirm-card spoofing via product name**: untrusted product text could impersonate the
  concierge confirmation card; the confirmation UI now renders only structured
  `ProposedToolAction` fields, never free text.

<!-- FREEZE-FILL: framework trust boundaries (FFI bounds/callbacks, archive Zip-Slip, wasmi
     fuel/re-entrancy, [ota.allowed_plugins] enforcement, OtaManager anti-downgrade persistence) -->
<!-- FREEZE-FILL: ui-beautification (capsules, press states, haptics, SF Symbols, card shadows,
     responsive ZStack fill, editorial storefront motion) -->
<!-- FREEZE-FILL: measured benchmarks (scion verify P99, release artifact sizes) -->

### Verification
- Every release passes: `cargo clippy --workspace --all-targets --no-deps -- -D warnings` (0),
  `cargo nextest run --workspace` (green), `scion check --strict` (0 diagnostics), `scion verify`
  (`passed`, P99 < 2.0 ms), `scion doctor` (PASS).

[0.3.0]: https://github.com/H4D3ZS/scion/releases/tag/v0.3.0
