# Project Scion

**Direct-runtime native mobile UI framework in 100% standard Rust.**

Project Scion drives authentic OS views directly at runtime—`UIView`, `UILabel`, `UIButton`, `UITextField`, and `UIScrollView` on iOS via `objc2-ui-kit`, and `FrameLayout`, `TextView`, `Button`, `EditText`, and `ScrollView` on Android via a single-call 3-buffer packed-array JNI bridge—with zero Swift/Kotlin transpilation, zero Xcode/Gradle user projects, zero proc-macros in user code, and `taffy 0.16.1` as the single geometry authority.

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
        └──▶ scion-android  (Single-call 3-buffer packed-array JNI + precompiled ScionActivity.aar)
```

## Workspace Crates

| Crate | Purpose |
| --- | --- |
| `crates/scion-core` | Flat `SlotMap<NodeId, UiNode>` arena, `Copy` `Signal<T>` handles with fine-grained dependency tracking, responsive `Viewport`, seekable `VirtualClock`, and minimal-delta `MutationOp` emission. |
| `crates/scion-layout` | 1:1 `TaffyTree<NodeId>` synchronization (`taffy 0.16.1`), safe-area & IME keyboard padding, `AutoGrid` responsive reflow, `TextMeasurer`, physical DPI pixel snapping, and deterministic hit-testing. |
| `crates/scion-ios` | Pure-Rust UIKit runtime (`UIApplication::main`, `ScionSceneDelegate`, `IosMounter`, `UILabel::sizeThatFits` text measurement, live safe-area/dark-mode/Dynamic Type/keyboard observers). |
| `crates/scion-android` | Packed-array JNI wire protocol (`int[]`, `float[]`, `String[]`), `jni 0.22.4` bridge, `StaticLayout` text measurement, and precompiled zero-Gradle runner (`templates/android-runner/`). |
| `crates/scion-platform` | Cross-platform secure storage, clipboard, haptics, and lifecycle traits. |
| `crates/scion-plugin` | 150-plugin catalog (`plugins/catalog.toml`), plugin crate generator, and the `PluginClient` / REST runtime generated plugins use. |
| `crates/scion-ui` | Public user-facing facade (`use scion_ui::prelude::*;`). |
| `crates/scion-cli` | Toolchain (`scion new`, `scion check`, `scion docs --llms`, `scion dev`, `scion mcp`, `scion verify`, `scion ship`, `scion plugin`, `scion gc`). |
| `examples/hello-lippie` | Reference counter, two-way `TextInput`, and responsive `AutoGrid` app (100% Safe Rust). |

## Quick Verification

```bash
# Run core, layout, iOS helper, Android wire-protocol, and reference app tests
RUSTFLAGS="-D warnings" cargo test -p scion-core -p scion-layout -p scion-ios -p scion-android -p hello-lippie

# Cross-compile hello-lippie for iOS Simulator (macOS + Xcode CLI tools)
RUSTFLAGS="-D warnings" cargo build --target aarch64-apple-ios-sim -p hello-lippie

# Cross-compile and assemble a signed Android APK without Gradle
RUSTFLAGS="-D warnings" bash scripts/package-android-apk.sh hello-lippie hello_lippie target/android/hello-lippie.apk
```

## Migration Skills

Project Scion ships two official AI-agent migration skills (the open `SKILL.md`
standard) inside the `scion` binary, with full inventory → mapping-table →
phased-porting workflows gated on `scion verify` + `scion mcp` parity:

| Skill | Migrates |
| --- | --- |
| `migrate-from-react-native` | React Native / Expo apps (`View`/`Text`/`FlatList` → Scion nodes, `useState` → `Signal<T>`, Zustand/Redux → `Store<B>`, Expo Router → `Router<R>`, Expo modules → `scion-platform`, EAS Update → `scion-ota`). |
| `migrate-from-flutter` | Flutter apps (`Column`/`Row`/`Stack` → `VStack`/`HStack`/`ZStack`, Bloc/Cubit → `Store<B>`, `ThemeData` → `ThemeStyle::Unified`, GoRouter → `Router<R>`, Shorebird → `scion-ota`). |

```bash
# Install both skills into the current project (.claude/, .codex/, .agents/)
scion skills install

# Or target one toolchain, or a specific project directory
scion skills install ./my-app --target claude

# Scaffold a new app with the skills pre-installed under .claude/skills/
scion new my-app --with-skills
```

## Development & AI-Assisted Workflow

This project is built using an **AI-assisted development workflow**. We leverage AI tooling to accelerate implementation speed, boilerplate reduction, and test coverage, while **every architectural decision, code change, runtime verification, and commit undergoes manual human review before it is approved**.

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option. See [TRADEMARKS.md](TRADEMARKS.md) regarding the "Scion" and "Lippie" brand marks.
