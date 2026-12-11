# Scion Framework

**Direct-runtime native mobile UI framework in 100% Safe Rust.**

Scion Framework drives authentic OS views directly at runtime—`UIView`, `UILabel`, `UIButton`, `UITextField`, and `UIScrollView` on iOS via `objc2-ui-kit`, and `FrameLayout`, `TextView`, `Button`, `EditText`, and `ScrollView` on Android via a single-call direct-`ByteBuffer` JNI bridge—with zero Swift/Kotlin transpilation, zero Xcode/Gradle files in your repo, zero proc-macros in user code, and `taffy 0.16.1` as the single geometry authority.

Dual-licensed **MIT OR Apache-2.0**. Public release: **v0.1.0** — see [CHANGELOG.md](CHANGELOG.md).

## Quickstart

```bash
cargo install scion-cli                        # installs the `scion` toolchain (or `--path crates/scion-cli` from source)
scion doctor                                   # verify Xcode CLI tools / Android SDK+NDK, print exact fixes
scion new my-shop --with-skills                # Safe-Rust app + .mcp.json + 6 agent skills + AGENTS.md
cd my-shop
cargo add scion-framework                      # exposes `use scion::prelude::*;` (lib name `scion`)
scion plugin add revenuecat paymongo posthog   # from the 150-plugin catalog; wires Cargo.toml + scion.toml
scion dev --platform ios                       # shared-cache incremental build → simulator, no DerivedData
scion go                                       # live preview on a real phone: scan the QR or `iproxy`, no .ipa
scion check && scion verify && scion identity  # static guardrails · device-matrix audit · layout parity
```

> **Crate & checkout note:** The umbrella crate is published on crates.io as `scion-framework` with `[lib] name = "scion"`, so app code imports `use scion::prelude::*;` directly. When working from a local git checkout (`--scion-path <dir>` or `$SCION_SRC`), `scion new` writes a local path dependency (`scion = { package = "scion-framework", path = "..." }`).

Write screens in plain Rust:

```rust
use scion::prelude::*;

pub fn build_app(rt: &mut Runtime) {
    let count = rt.create_signal(0i32);
    rt.build(|cx| {
        cx.screen(|cx| {
            cx.reactive_text(move || format!("Count: {}", count.get()));
            cx.button("Increment").on_tap(move || count.update(|n| *n += 1));
        });
    });
}
```

## Measured performance

Numbers below are **measured by `scion verify`** on the reference app, not estimated.

| Metric | Measured | Budget |
| --- | --- | --- |
| P99 frame compute (layout + diff, 100 frames) | **0.262 ms** | 2.0 ms |
| Device-matrix scenarios passing | **21 / 21** (320×568 → 1024×1366, light/dark, 1.0–2.0× font scale) | 0 violations |
| Parity conformance cases | **42 / 42** | — |

| Release artifact (hello-lippie, `opt-level = "z"` + thin LTO + stripped) | Measured |
| --- | --- |
| Browser / OTA guest `app.wasm` | **536,754 B raw · 191,138 B gzip** (0.51 MiB / 0.18 MiB) |
| iOS release binary (`aarch64-apple-ios-sim`) | **1,125,536 B** (1.07 MiB) |
| Android release `libhello_lippie.so` (`aarch64-linux-android`) | **1,010,032 B** (0.96 MiB) |

Native figures are the bare binaries before `.ipa` / `.apk` packaging (which adds only metadata and resources); all are well under the sub-2 MB release target. Measured at `main` `1690a92`.

The Rust side stays this cheap because standard widgets are real OS views composited by the platform render server; Scion only computes frames and emits a minimal `MutationOp` delta. GPU-only transforms (`DirtyKind::PaintOnly`) skip the layout pass entirely for drags, springs, and hero transitions.

## How it compares

| | **Scion Framework** | React Native | Flutter | RealNative-style |
| --- | --- | --- | --- | --- |
| Language | 100% Safe Rust | JS/TS + native modules | Dart | Swift / Kotlin per platform |
| Widgets | Authentic OS views, mounted at runtime | OS views via JS bridge / JSI | Custom Skia/Impeller canvas | Authentic OS views |
| Repo contains Xcode/Gradle projects | **No** (ephemeral, cache-only) | Yes | Yes (`ios/`, `android/`) | Yes |
| Layout authority | `taffy` in Rust, pixel-snapped | Yoga | Flutter engine | Auto Layout / Compose |
| Hot UI updates | Signed `.wasm` OTA in a `wasmi` sandbox + anti-downgrade | CodePush / EAS Update (JS) | Shorebird (native patch) | Store release |
| On-device AI | Zero-bridge `LlmEngine` (Apple FM / llama.cpp / remote) | Native module bridge | Platform channel | Native |
| Agent-driven QA | `scion mcp` + `scion verify` deterministic `VirtualClock` | Manual / Detox | Manual / integration_test | Manual / XCTest |
| Plugins | 150-entry catalog, Tier A/B/C generator, `MockPlugin` doubles | npm ecosystem | pub.dev | Hand-written |

## 150-plugin catalog

`scion plugin search | info | add` draws from a curated, typed registry (`plugins/catalog.toml`) across 12 categories: payments, auth, backend/sync, push & messaging, analytics & flags, maps, camera/media/AR, on-device AI, realtime voice/video, deep linking & growth, device hardware, and ads/consent/attestation.

| Tier | What it is | Binary overhead |
| --- | --- | --- |
| **A** | Pure-Rust client over OS-native `http::Api` / WebSocket | **0 KB** |
| **B** | Built-in iOS/Android OS framework bridge (StoreKit, PassKit, CoreLocation, BiometricPrompt, …) | **~0 KB** |
| **C** | External `.xcframework` / Maven `.aar` vendor SDK, pinned by SHA-256 | Native artifact |

Every entry carries the exact `Info.plist` usage descriptions, entitlements, Android permissions, Maven deps, and `SecureStorage` env keys it needs, and generates a deterministic `MockPlugin` so the whole app runs under `scion verify` with zero vendor keys.

```bash
scion plugin search payments --tier a --json
scion plugin info biometrics
scion plugin add stripe supabase-auth sentry
```

## Architecture

```text
USER APPLICATION (100% Safe Rust)
  Flat NodeId Arena • Copy Signal<T> • Fluent NodeBuilder<'_> • Zero Generics
        │
        ▼
scion-core & scion-layout
  SlotMap<NodeId, UiNode> + Viewport + VirtualClock
    ──▶ taffy 0.16.1 + Native Text Measure + DPI Pixel Snap
    ──▶ Flat Vec<MutationOp> Frame Diff Queue
        │
        ├──▶ scion-ios      (objc2 / objc2-ui-kit, UIScene lifecycle, CAMetalLayer)
        ├──▶ scion-android  (Single-call 3-buffer packed-array JNI + precompiled ScionActivity.aar)
        └──▶ scion-web      (wasm32 guest + browser loader; also the `scion go` live-preview target)
```

Apps built on Scion follow an inward-only Clean Architecture (`domain-*` → `app-*` → `infra-*` → `ui-*`), enforced by `scion check` (`SCION012`). See [`scion-rust-ddd`](skills/scion-rust-ddd/SKILL.md).

## Workspace crates

| Crate | Purpose |
| --- | --- |
| `crates/scion-core` | Flat `SlotMap<NodeId, UiNode>` arena, `Copy` `Signal<T>`, BLoC `Store<B>`/`Selector<T>`/`Effect`, `Query<T>`, `VirtualClock`, `MutationOp`, `Redacted<T>`, layout-identity audit engine. |
| `crates/scion-layout` | 1:1 `TaffyTree<NodeId>` sync (`taffy 0.16.1`), safe-area & IME padding, `AutoGrid` reflow, `TextMeasurer`, DPI pixel snapping, hit-testing. |
| `crates/scion-router` | `Router<R>` native stack/tabs/sheets, `.gate()` auth gate, typed `DeepLinkTable`. |
| `crates/scion-platform` | OS-native `http::Api`, `SecureStorage`, biometrics, location, camera, QR, photo picker, share sheet, `storage::kv()`/`open_db`. |
| `crates/scion-ai` | Zero-bridge `LlmEngine`, `AiEffect::stream_chat`, `HybridRouterEngine`, `ModelManager`, `DeviceMemoryGuard`. |
| `crates/scion-plugin` | 150-plugin catalog, Tier A/B/C crate generator, `PluginClient`/REST runtime. |
| `crates/scion-ota` / `scion-wasm-abi` / `scion-web` | Signed `wasmi` hotfixes with `OtaLimits`, binary ABI codec, browser preview. |
| `crates/scion-ios` / `scion-android` | Quarantined FFI mounters (`objc2-ui-kit`; packed-array JNI + zero-Gradle runner). |
| `crates/scion-ui` | Public facade: `use scion_ui::prelude::*;`. |
| `crates/scion-cli` | `scion new · doctor · check · docs · device · dev · mcp · verify · identity · ship · sdk · skills · plugin · cache · clean · go · gc`. |
| `examples/hello-lippie` | Reference counter + two-way `TextInput` + responsive `AutoGrid` app. |

## Verification gate

Every change must pass the same gate CI runs (no `RUSTFLAGS` toggling — it invalidates Cargo fingerprints):

```bash
cargo clippy --workspace --all-targets --no-deps -- -D warnings   # 0 warnings
cargo nextest run --workspace                                     # all green
scion check --strict                                              # SCION001–015 guardrails (incl. SCION013 docs-sync), 0 diagnostics
scion verify                                                      # "passed": true, P99 < 2.0 ms, AOT-vs-wasmi dual_target_parity green
scion identity --tolerance 0.5                                    # cross-platform layout parity + 44×44 targets
scion doctor                                                      # store preflight: ELF64 16 KB pages, android:exported, PrivacyInfo.xcprivacy
```

`scion check --strict` adds `SCION013`, a docs-sync drift guard that fails CI whenever `ARCHITECTURE.md` / `llms.txt` (regenerated by `scion docs --write` from live crate metadata, the plugin catalog, and the lint definitions) go stale. `scion doctor` is the zero-Xcode / zero-Gradle store-submission preflight (also run automatically inside `scion ship`): a pure-Rust ELF64 `PT_LOAD` 16 KB page-alignment verifier, an `android:exported` + SDK-bounds manifest audit, and an iOS `PrivacyInfo.xcprivacy` / `MinimumOSVersion` / entitlements / Mach-O `LC_BUILD_VERSION` audit. `scion verify` additionally runs `dual_target_parity`: the same deterministic event script against the native AOT `Store<B>` and the `wasm32` guest under `OtaManager` (`wasmi`), asserting identical render trees.
Releases are staged: `scion ship --stage dev|post-dev|production` caches each signed native shell by a `native_fingerprint` under `~/.scion/cache/ship/…` — a cache hit swaps in the new `app.wasm`, re-signs, and ships in seconds with no Xcode or Gradle; a miss runs the genuine `xcodebuild` / Gradle build *inside the cache* (never in your repo), so stores receive a standard archive and you pay the native build cost once per native-dependency change. `scion ota publish --stage …` pushes a signed `.wasm` live patch to existing users with no packaging at all, and `scion open ios` materializes `.scion/ios/App.xcodeproj` (gitignored) so you can Cmd+R on a device, profile with Instruments, or Product → Archive from Xcode whenever you want the GUI. *0.3.0 limit: full `-exportArchive` with distribution signing is not yet exercised end-to-end.*

`scion check` guardrails include anti-slop and DDD lints: `SCION009` no raw hex colors in UI (use `ThemeStyle` tokens), `SCION010` no floating-point money (use `i64` minor units), `SCION011` every `Query<T>` screen handles all four states with a pooled `LazyList`, `SCION012` pure `domain-*` crates.

## Agent skills (progressive disclosure)

Six `SKILL.md` skills ship in the binary and install into `.claude/`, `.codex/`, and `.agents/`, plus a lean `<100`-line `AGENTS.md` that tells an agent *when* to read each:

| Skill | Read before… |
| --- | --- |
| `scion-ui-craft` | writing any screen/component (tokens, 4/8pt spacing, 4-state screens, 120–200 FPS motion) |
| `scion-rust-ddd` | designing crates, domain types, or a `Store<B>` (pure domain, `i64` money, newtypes) |
| `scion-ai-patterns` | wiring any LLM feature (streaming, `thinking_budget`, confirmation-gated tool calls) |
| `scion-ship-audit` | cutting a release (check/verify/identity, secret hygiene, OTA, privacy, alignment) |
| `migrate-from-react-native` / `migrate-from-flutter` | porting an existing app route-by-route behind parity gates |

```bash
scion skills list
scion skills install                       # all six + references + AGENTS.md
scion skills install --skill scion-ui-craft --target claude
scion docs --llms --topic navigation       # machine-readable API/Rules/Parity/Migration reference
```

## Development & AI-assisted workflow

This project is built with an **AI-assisted development workflow**: AI tooling accelerates implementation, boilerplate, and test coverage, while **every architectural decision, code change, runtime verification, and commit undergoes human review before approval**. The framework's own `scion verify`, `scion identity`, and `scion check` gates are what make that review deterministic.

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option. See [TRADEMARKS.md](TRADEMARKS.md) regarding the "Scion" and "Lippie" brand marks.
