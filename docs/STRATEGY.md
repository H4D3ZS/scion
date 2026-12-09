# Scion — Strategy: what we solve, why we don't compete, how we prove it

_Drafted 2026-12-09 from a survey of the cross-platform landscape (sources at the end) and from
what the `scion-commerce` device rounds proved about our own gaps._

## 1. The category

Every cross-platform framework puts **something between your code and the OS toolkit**:

| Approach | Examples | What sits in between | What the user feels |
|---|---|---|---|
| JS bridge / JSI + native views | React Native | Hermes JS engine, Yoga, Fabric/TurboModules | Native widgets, foreign runtime; migrations, single-threaded JS |
| Own renderer | Flutter, Compose Multiplatform (iOS) | Impeller / Skia draws every pixel | Pixel parity, **re-implemented** platform behavior (text selection, VoiceOver rotor, context menus, scroll feel) |
| Build-time codegen | RealNative, Skip | A Rust/Swift *subset* transpiled to SwiftUI/Compose source | Real toolkit, but no hot reload, a crippled UI language, iOS 18+, framework-drawn components |
| WebView | Capacitor, Dioxus (mobile) | HTML/CSS in a WKWebView | Web ceiling: no native widgets |

Scion is **none of these**. It is a *native UI runtime*: the OS toolkit (UIKit / Android Views)
owns every pixel, every glyph, every accessibility node, every scroll curve; Rust owns **state and
geometry** (a flat `SlotMap` arena + taffy + a diffed `MutationOp` stream). There is no JS engine,
no renderer, no transpiler, no WebView — and unlike codegen, the UI is **real executed Rust**
(closures, match, iterators, hot-reloaded in place with state preserved).

**Positioning line:** *Not cross-platform UI. Native UI, cross-platform state.*

**Why we don't compete:** RN/Flutter sell "write once, looks the same". RealNative/Skip sell
"generate native source". We sell the thing native developers refuse to give up — the platform's
own controls, verified headlessly by a machine — to teams that still want one Rust codebase and
an agent-driven workflow. Different buyer, different promise.

## 2. Pain points we exist to erase (and where we honestly stand)

Legend: ✅ shipped · 🟡 partial · ⬜ planned. "Proof" is how a reviewer can check it.

| Pain (who feels it) | Scion answer | Status | Proof |
|---|---|---|---|
| "Doesn't feel native" — reimplemented widgets, Material-on-iOS (Flutter; CMP on iOS) | Authentic `UILabel`/`UIButton`/`UITextField`/`UIScrollView`; OS draws text, selection, menus | ✅ | `scion-ios` mounter maps every `WidgetKind` to a UIKit class |
| Accessibility is a bolt-on layer (Flutter semantics tree; RN quirks) | VoiceOver/TalkBack read the real views; `a11y_label`/`a11y_role` map to UIKit traits | 🟡 | mounter `set_accessibility`; needs VoiceOver flow audit in `scion verify` |
| Dynamic Type / font scale breaks layouts | Native text measurement at `font_scale`; default control insets scale with it | ✅ | `layout_tests::font_scale_1_5…` |
| Padding/pills/chips render wrong (our own round-3 bug) | Leaf padding laid out around measured text; true-capsule radius clamp | ✅ | layout dump widths; device screenshot |
| Taps only on "real" controls; gesture gaps | `.on_tap` on any node via `UITapGestureRecognizer`; long-press/swipe/pan | 🟡 | tap shipped; others unbound on iOS |
| List virtualization missing or janky (PlatformView jank; RN FlatList tuning) | Eager materialization today; `UICollectionView`/`RecyclerView` cell provider next | 🟡 | `Runtime::materialize_lazy_lists`; native pool pending |
| New-arch migrations / codegen churn (RN 0.82 forced migration) | No bridge to migrate; `MutationOp` is the only protocol, versioned | ✅ | `scion-wasm-abi`/`pack.rs` opcode tables |
| Debugging is `console.log` (RN) | Deterministic `VirtualClock`, store history, headless hit-test probes, `scion mcp` | 🟡 | `apps/shop-mobile/tests/hit_test_probe.rs` |
| No hot reload (RealNative, Skip) | Jump-table hot patch with live `SlotMap` state | 🟡 | `scion dev`; needs device-side loop |
| UI language crippled to a subset (RealNative: "the function is never executed") | Full Rust in builders | ✅ | any screen in `ui-screens` |
| Binary size / memory (Flutter engine, RN Hermes + 155 MB PSS) | No runtime besides the app; `opt-level=z`, thin LTO | 🟡 | measure (§3) — no numbers yet |
| Native SDK access lags / bridges are finicky (platform channels, TurboModules) | `.with_native_view` escape hatch; `scion-platform` ports | 🟡 | `with_native_view` shipped; module contract spec pending |
| Minimum OS too high (RealNative iOS 18) | UIKit path targets iOS 15+ | ⬜ | set and CI-verify deployment target |
| Native devs hate "a second bug surface" | One geometry authority (taffy), one state model, same ops on every platform | ✅ | `scion check` SCION001–014 |
| Android parity drifts (our own gap) | Shared engine fixes land everywhere; AAR must track new opcodes | 🟡 | opcodes 30/31/img-tag-3 need `ScionActivity.aar` |

## 3. Benchmarks — proper, reproducible, adversarial to ourselves

We adopt the two most rigorous public methodologies and publish scripts so anyone can rerun them.

**Apps.** One identical "shop" app (RealNative's spec: 3,000 products, grid, list, product page,
cart) implemented in Scion, React Native (Expo, New Architecture, Hermes), Flutter (Impeller),
RealNative, and hand-written native (SwiftUI/UIKit + Compose). Same data, photos, layout.

**Devices.** iPhone XR (2018, the floor of the premium tier — we own one) and a budget 2 GB
Android (ZTE Blade A51 class). Release builds only (R8 on Android, `-O3`/`z` on iOS).

**Runtime metrics** (SynergyBoat-grade): TTFF with std-dev over ≥5 cold launches; cold start to
*content on screen* (video-timed, median of 5, to exclude splash tricks); average + P95 frame time
and dropped/janky %, clamped and unclamped FPS at 60/120 Hz; memory delta and per-item memory
after 20 grid flings (`dumpsys meminfo` PSS / Xcode memory gauge); Play download + full APK size;
compressed IPA; battery per 10 min scroll.

**Fidelity metrics** (the ones nobody publishes): VoiceOver/TalkBack pass rate on 10 scripted
flows (rotor, text selection, context menu, modal dismiss); Dynamic Type at 1.5× and 2.0× with
zero clipping; keyboard avoidance on a form; scroll deceleration/rubber-band curve vs native
(measured from screen recordings); dark-mode and trait-change latency.

**DX metrics:** cold clean build, incremental build, hot-reload latency with state preserved,
LOC for the shop app, time-to-first-screen for a new contributor, and "agent completion rate"
(an LLM given `llms.txt` + `scion mcp` builds a feature end-to-end).

**Rules:** publish raw data + scripts (`scion bench`), state every version, never cherry-pick a
device, report where we lose. RealNative's own table shows frame drops *equal* to RN on a budget
phone — the honest row is the credible one.

## 4. What to take from RealNative (MIT/Apache — attribution required when code is copied)

- The **shop benchmark spec** and their start/memory/size methodology → our `scion bench` baseline.
- The **comparison-table framing** ("how UI reaches the screen", "runtime besides platform UI",
  "native look on new OS release") → our `/compare`, with Scion's rows filled honestly.
- `llms.txt` + an agents doc → extend `scion mcp`/skills (we already have `scion verify`, which
  they lack).
- The **module contract** idea (Rust trait + Swift package + Gradle module) → formalize
  `scion-platform` ports the same way.
- A `migrate-from-react-native` skill.

## 5. Roadmap (framework-first; the app is the test harness)

1. **Interaction parity** — long-press/swipe/pan on any view, pressed/highlight states, haptics
   on tap, native push/pop transitions, pull-to-refresh.
2. **Lists** — real `UICollectionView`/`RecyclerView` cell provider behind the existing
   `lazy_list` API (keep eager materialization as the headless fallback).
3. **Text & input traits** — alignment (done), secure (done), keyboard types, return keys, selection
   APIs, `UIMenu` context actions, Dynamic Type audit.
4. **Android parity** — update `ScionActivity.aar` for opcodes 30/31 and system icons; add an
   Android device to the verify loop.
5. **`scion bench`** — the §3 harness, published numbers, `/compare` page.
6. **Deployment floor** — iOS 15 / API 24 verified in CI.

## Sources

RealNative: site, `/compare`, docs and `ROADMAP.md` (https://realnative.dev, https://github.com/ovvyx/realnative).
React Native: State of RN survey coverage (devclass, 2025); Apiko "React Native Limitations 2025";
migration write-ups (daily.dev, RRG Tech, mefjudev). Flutter: devanddeliver, appluex, redwerk,
tftus, voxturrlabs, hysenlabs; flutter/flutter issues #197518, #168857, #169001, #170085,
#185230, #161561, #151029, #157376. Others: Uno Platform 2026 survey, TT Lab deep dive,
leobit (MAUI vs KMP), drizz.dev; Skip (Swift Forums, HN "Show HN: Skip"); Dioxus issue #3855 and
0.7 review (hysenlabs). Benchmarks: SynergyBoat Lab 2025 methodology; Dharma Yudistira RN vs
Flutter. Native-developer view: HN thread 41976726, Kanopy Labs, Fora Soft, Trevatt Design.
