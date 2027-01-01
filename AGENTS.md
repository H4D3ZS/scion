┌─────────────────────────────────────────────────────────────────────────┐
│                        USER APPLICATION (100% Rust)                     │
│   Flat NodeId Arena • Copy Signals • Fluent Builders • Zero Generics    │
└───────────────────────────────────┬─────────────────────────────────────┘
                                    │
┌───────────────────────────────────▼─────────────────────────────────────┐
│                        scion-core & scion-layout                        │
│  ┌─────────────────────┐  ┌───────────────────┐  ┌───────────────────┐  │
│  │ SlotMap<NodeId,Node>│─▶│ taffy 0.16.1      │─▶│ MutationOp Queue  │  │
│  │ + Viewport + Clock  │  │ + DPI Pixel Snap  │  │ (Flat Frame Diff) │  │
│  └─────────────────────┘  └─────────▲─────────┘  └─────────┬─────────┘  │
└─────────────────────────────────────┼──────────────────────┼────────────┘
                                      │ Text Measure         │ Flush
                  ┌───────────────────┴──────────────────────▼────────────┐
                  │               PLATFORM VIEW MOUNTERS                  │
                  ├───────────────────────────┬───────────────────────────┤
                  │        scion-ios          │       scion-android       │
                  │  objc2 + objc2-ui-kit     │  Batched Packed-Array JNI │
                  │  Direct Main-Thread FFI   │  Prebuilt ScionActivity   │
                  │  UIView / UILabel /       │  FrameLayout / TextView / │
                  │  UIButton / UIScrollView  │  Button / ScrollView      │
                  └───────────────────────────┴───────────────────────────┘

Statements about the code below were checked against commit fe66e23, a commit of the development line that was published as one commit on 2026-12-30; file:line references are to it and have moved since. "Planned" marks what is not built, and "Status" says where the code differs from a rule; the rule still stands. The claim-by-claim record is docs/evidence/framework-08/audit/doc-claims.md.

Non-Negotiable Agent Guardrails
No Custom Pixel Canvas for Standard Widgets: Never rasterize buttons, text, inputs, or scroll containers with wgpu or CPU buffers. Every standard primitive mounts an authentic OS view (wgpu is strictly isolated to an explicit MetalSurface / VulkanSurface leaf node). Status: no crate depends on wgpu, and there is no VulkanSurface type; MetalSurface is the one GPU leaf on both platforms (crates/scion-core/src/mutation.rs:31-32). On iOS a plain Text node is drawn by UIKit's text stack into an image that becomes its layer's contents (crates/scion-ios/src/mounter/async_text.rs:1-24).

Zero Nested Generic Widget Types: Never build nested generic structs (VStack<HStack<Text>>). All nodes live in a flat SlotMap<NodeId, UiNode> arena, and all builder methods accept and return a concrete NodeBuilder<'_>.

Zero Heavy Proc-Macros in User Code: Do not introduce syn/quote procedural macros into scion-core or app templates; rely strictly on concrete structs, Copy handles, and plain functions so incremental builds stay sub-second.

No Custom DSLs or Source Transpilers: Do not invent a custom UI language (like Contract) or transpile Rust to SwiftUI/Jetpack Compose source files. User code is 100% standard Rust driving native views directly at runtime.

Single Geometry Authority (taffy): Disable Apple Auto Layout (translatesAutoresizingMaskIntoConstraints = true) and avoid Android ConstraintLayout. taffy computes exact (x, y, width, height) rectangles in Rust and sets native frames directly.

Quarantined unsafe & Debug Surfaces: User application code must be 100% Safe Rust. All unsafe FFI calls (objc2, JNIEnv, hot-reload jump tables) are strictly isolated inside scion-ios, scion-android, and scion-cli behind generational SlotMap NodeId handles. All scion mcp and hot-reload sockets must be gated behind #[cfg(debug_assertions)] so they are stripped from scion ship release binaries. Status: scion-cli has no unsafe code (#![forbid(unsafe_code)], crates/scion-cli/src/lib.rs:6), and there is no hot-reload jump table. One other crate holds FFI: the wasm guest exports of scion-wasm-abi (src/guest.rs:302-390). At fe66e23 scion-ai held bindings to llama.cpp and to an Apple Foundation Models shim under src/ffi/; they were deleted on 2026-12-29, because the llama.cpp declarations did not match llama.h (two functions that take a parameter struct by value were declared with scalar arguments) and no archive of the Apple shim has a digest on record (scion ai init wrote a placeholder for it; since cd87101 it refuses and writes nothing), and scion-ai now forbids unsafe code (crates/scion-ai/src/lib.rs:15). Its on-device engines report themselves unsupported; the engine that answers is the remote one. The DevTools and hot-reload sockets are compiled under any(debug_assertions, feature = "devtools") (crates/scion-core/src/devtools/mod.rs:21-57), wider than this rule, so a shipping build must not enable devtools. scion mcp is part of the CLI and is never linked into an app.


scion/
├── Cargo.toml                     # Workspace root & low-disk dev profile
├── AGENTS.md                      # Master agent invariants (symlink CLAUDE.md -> AGENTS.md)
├── LICENSE-MIT
├── LICENSE-APACHE
├── TRADEMARKS.md                  # Protects "Scion" & "Lippie" brand marks
├── crates/                        # 19 crates; ARCHITECTURE.md (generated) lists them with their dependencies
│   ├── scion/                     # Umbrella crate apps depend on (`use scion::prelude::*;`)
│   ├── scion-core/                # SlotMap arena, Copy signals, Viewport, VirtualClock, MutationOp, motion engine
│   ├── scion-layout/              # taffy 0.16.1 wrapper, text measurement, DPI snapping
│   ├── scion-ios/                 # objc2 / objc2-ui-kit mounter & UIControl trampolines
│   ├── scion-android/             # Packed ByteBuffer JNI bridge; the Java mounter is in templates/android-runner
│   ├── scion-web/                 # Browser host
│   ├── scion-platform/            # Secure storage, key-value storage, `sdk::*` device modules
│   ├── scion-router/              # Typed routes, tabs, sheets, deep links
│   ├── scion-ui/                  # Components, themes, virtual lists, motion builders
│   ├── scion-net/                 # HTTP, SSE and WebSocket
│   ├── scion-ai/                  # LLM engines
│   ├── scion-ota/, scion-wasm-abi/  # wasmi guest (debug builds and dev hosts only) and its wire format
│   ├── scion-plugin/              # Plugin catalog and generator
│   ├── scion-codesign/, scion-ios-deploy/  # In-tree apple-codesign fork; device install
│   ├── scion-agent-protocol/, scion-agent-cockpit/  # Remote agent apps
│   └── scion-cli/                 # `scion new`, `dev`, `mcp`, `verify`, `ship`, `gc`, ...
├── templates/
│   ├── ios-shell.app/             # Info.plist template only; the bundle is assembled in ~/.scion/cache
│   └── android-runner/            # Java sources, precompiled ScionActivity.aar and classes.dex (zero user Gradle)
├── plugins/                       # Purchases: store, its contract and server half, StoreKit 2, Play Billing, RevenueCat, Stripe. Push: Firebase, and the half on an app's server
├── apps/                          # scion-go, scion-remote
└── examples/                      # hello-lippie, scion-gallery, scion-finance, scion-travel, motion-acceptance, ...

Cargo.toml (abridged; the file itself is authoritative): 47 listed workspace members (on 2026-12-30 `plugin-probe`, `plugin-tour`, `store-paywall` and the first seven crates in `plugins/` joined, on 2026-12-31 `notifications`, `plugins/fcm` and `plugins/push-server`, on 2027-01-01 `plugins/material-expressive`), plus the two lab domain crates (`finance-domain`, `travel-domain`) and the fifteen plugin crates of the examples (`secure-storage` since 2027-01-01), which join as path dependencies — `cargo metadata` and the layer rules see 64. apple-codesign is the in-tree fork crates/scion-codesign (package = "scion-codesign"), not the crates.io release.
[workspace.dependencies]
slotmap = "1.0"
taffy = "0.16.1"
objc2 = "0.6"
objc2-foundation = "0.3"
objc2-ui-kit = "0.3.2"
jni = "0.22.4"
apple-codesign = { package = "scion-codesign", path = "crates/scion-codesign", version = "0.1.0" }

[profile.dev]
opt-level = 0
debug = "line-tables-only"
incremental = true
split-debuginfo = "unpacked"

[profile.dev.package."*"]
opt-level = 1
debug = 0
incremental = false

[profile.release]
opt-level = "z"
lto = "fat"
codegen-units = 1
strip = "symbols"
panic = "abort"


3. scion-core — Flat Arena, Copy Signals, Virtual Clock & MutationOp
Core Data Types (crates/scion-core/src/lib.rs)
NodeId & SignalId: slotmap::new_key_type! { pub struct NodeId; pub struct SignalId; } — 64-bit generational indices (Copy, Eq, Hash) preventing use-after-free across FFI boundaries.

Signal<T>: Stores (SignalId, PhantomData<T>) as a Copy handle. Reading (sig.get()) registers the currently evaluating reactive closure as a subscriber; writing (sig.set(val) / sig.update(f)) marks only dependent NodeIds dirty.

WidgetKind:

Screen (root container with automatic safe-area & IME keyboard inset injection)

View (VStack, HStack, ZStack, AutoGrid, Box)

Text (leaf node with native OS font measurement)

Button (native tappable control with event ID callback)

TextInput (native single/multiline field with two-way Signal<String> binding)

ScrollView (vertical or horizontal native scroll container)

LazyList (a plain scroll container: UIScrollView at crates/scion-ios/src/mounter.rs:1375, ScrollView at ScionViewMounter.java:1273; UICollectionView and RecyclerView are not used). Do not build lists with cx.lazy_list: it stores the row builder, but only Runtime::build_lazy_item runs it (crates/scion-core/src/runtime.rs:1153) and no host calls that, so no rows appear. Use virtual_list or VirtualList::builder: virtualization is a Rust ring buffer of reused cells (crates/scion-ui/src/virtualize.rs:139)

MetalSurface (CAMetalLayer-backed view on iOS, SurfaceView on Android, for wgpu)

Nine more: Image, ProgressBar, Shimmer, WebView, RichTextInput, PlatformView, Slider, Switch, Spinner (crates/scion-core/src/mutation.rs:14-54).

Raw OS View Escape Hatch (.with_native_view(|view| ...)): Allows builders to register a post-mount callback receiving the underlying platform view as &mut dyn Any, so developers can embed MapKit, camera previews, or custom SDKs without waiting for wrapper crates. On iOS it gets a Retained<UIView> (crates/scion-ios/src/mounter.rs:1458-1460). At fe66e23 scion-android never called the hooks; since f2fc48e it does (crates/scion-android/src/jni_bridge.rs:911, with host tests), so the hook works on both platforms. To embed a native view on both platforms use cx.platform_view with register_platform_view (crates/scion-ios/src/embed.rs:60, crates/scion-android/src/lib.rs).

Seekable Virtual Clock (VirtualClock): Framework timers, debouncers and delayed effects read from VirtualClock (now_ms: u64). Motion is separate: each host steps the motion engine by the time between display frames (crates/scion-ios/src/app.rs:309-326, crates/scion-android/src/jni_bridge.rs:577-585), and tests step it with MotionHost::advance. In production, it advances via monotonic system ticks; under scion mcp / scion verify, advance_clock(ms: u64) fast-forwards deterministic time in 0ms so AI agents never rely on flaky sleep() calls.

Platform Diff Queue (MutationOp)
Every frame pass produces a flat Vec<MutationOp> representing the minimal delta required to synchronize native OS views with Rust state. There are 41 variants (crates/scion-core/src/mutation.rs:437); these are the 11 basic ones, abridged:

Rust
#[derive(Clone, Debug, PartialEq)]
pub enum MutationOp {
    CreateView { id: NodeId, kind: WidgetKind },
    DestroyView { id: NodeId },
    AttachChild { parent: NodeId, child: NodeId, index: usize },
    DetachChild { parent: NodeId, child: NodeId },
    SetFrame { id: NodeId, x: f32, y: f32, width: f32, height: f32 },
    SetContentSize { id: NodeId, width: f32, height: f32 },
    SetText { id: NodeId, text: String },
    SetTextStyle { id: NodeId, font_size: f32, weight: u16, color_rgba: u32 },
    SetBackground { id: NodeId, color_rgba: u32, corner_radius: f32, border_width: f32, border_rgba: u32 },
    SetVisibility { id: NodeId, hidden: bool, opacity: f32 },
    BindEvent { id: NodeId, event: EventKind, handler_id: u64 },
    // ... 30 more
}
Built-In Responsive Viewport State
Updated automatically by OS inset, theme, and rotation listeners before any layout pass runs:

Rust
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Insets {
    pub top: f32,
    pub bottom: f32,
    pub left: f32,
    pub right: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SizeClass {
    Compact,  // width < 600pt (phones)
    Medium,   // 600pt <= width < 840pt (foldables, iPad Split View)
    Expanded, // width >= 840pt (tablets, desktop Stage Manager)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    pub width: f32,
    pub height: f32,
    pub scale_factor: f32,
    pub font_scale: f32,
    pub dark_mode: bool,
    pub safe_insets: Insets,
    pub keyboard_height: f32,
    pub direction: LayoutDirection, // Ltr or Rtl
}
4. scion-layout — Responsive taffy 0.16.1 Engine
scion-layout owns a TaffyTree<NodeId> synchronized 1:1 with scion-core's SlotMap:

Automatic Safe-Area & Keyboard Avoidance: On WidgetKind::Screen, unless .ignore_safe_area() is set, scion-layout injects viewport.safe_insets into Style.padding, and when .avoid_keyboard(KeyboardBehavior::PadBottom) is active, sets padding.bottom = viewport.safe_insets.bottom.max(viewport.keyboard_height).

Native Text Leaf Measurement: When TaffyTree::compute_layout_with_measure visits a Text or Button node, it invokes TextMeasurer::measure_with_traits (or measure_rich for styled spans; crates/scion-layout/src/engine.rs:290-337) with font_size * viewport.font_scale. On iOS plain and rich text use UILabel::sizeThatFits, and text with its own line height, letter spacing or line limit uses CoreText line layout (crates/scion-ios/src/measure.rs:52-92); Android uses android.text.StaticLayout (ScionText.java:391)—eliminating clipped text when users enable OS Dynamic Type.

Auto-Fit Responsive Grids (cx.auto_grid(min_item_width)): Compiles directly to taffy CSS Grid grid_template_columns: vec![repeat(RepetitionCount::AutoFit, vec![minmax(length(min_item_width), fr(1.0))])] (crates/scion-layout/src/style.rs:111-118) so cards reflow automatically, with as many columns as min_item_width allows at the current width, without manual breakpoint listeners.

Physical DPI Pixel Snapping: Immediately before emitting MutationOp::SetFrame, every coordinate is snapped to physical pixels:

Rust
let snap = |v: f32| (v * viewport.scale_factor).round() / viewport.scale_factor;
5. scion-ios, scion-android & scion-platform
iOS (crates/scion-ios)
Zero Swift/Objective-C Files: Calls UIApplicationMain and objc2-ui-kit directly on the main thread (MainThreadMarker).

View Registry: Maintains HashMap<NodeId, Retained<UIView>> (crates/scion-ios/src/mounter.rs:563); rustc-hash is not a dependency.

Widget Mapping: Screen/View → UIView; Text → ScionTextView, a UIView that lays text out with UIKit's text stack on a background queue and shows it as its layer's contents, with a real UILabel inside it only for rich text (crates/scion-ios/src/mounter/async_text.rs:1-24); Button → ScionButton, a UIButton subclass, wired via a define_class! Objective-C target-action trampoline (ScionActionTarget) pushing (handler_id, EventPayload) into Rust's event queue on TouchUpInside; TextInput → UITextField (EditingChanged), or UITextView when multiline; ScrollView and LazyList → UIScrollView (mounter.rs:1348-1400).

Navigation: iOS does not push a view controller for a route. The app has one UINavigationController with one root and a hidden bar (crates/scion-ios/src/app.rs:1328-1335), used only to present and dismiss sheets (mounter.rs:2214-2285). The mounter ignores PushRoute and PopRoute on purpose (mounter.rs:1242-1247): screens change inside Scion's own view tree, from the router's current route.

Live OS Observers: Listens to UIKeyboardWillChangeFrameNotification, UIContentSizeCategoryDidChangeNotification, and UITraitCollection dark-mode changes to update Viewport and trigger an immediate layout flush.

Android (crates/scion-android)
Zero User Gradle/Kotlin: Ships a pre-compiled ScionActivity.aar whose activity holds one root FrameLayout (ScionActivity.java:67). The platform's own View.setOnApplyWindowInsetsListener (ScionHost.java:186) feeds live status bar, navigation bar and, on Android 11 and later, WindowInsets.Type.ime() heights into Rust via JNI (ScionHost.java:678-695); before Android 11 the keyboard height is reported as 0. The runner does not bundle androidx, so nothing may rely on WindowInsetsCompat or RecyclerView.

Single-Call Batched JNI Flush: Packs the entire frame's Vec<MutationOp> into three tables, encodes them little-endian into one direct ByteBuffer, and applies it in one JNI call per frame, ScionViewMounter.applyFrame(ByteBuffer, int) (crates/scion-android/src/jni_bridge.rs:295-346). Motion frames use a second direct buffer and a separate applyMotion call. The three tables:

opcodes: &[i32] (opcode + NodeId high/low bits + parent/child IDs + RGBA colors)

floats: &[f32] (x, y, width, height, font_size, corner_radius, opacity)

strings: Vec<String> (text payloads referenced by index in opcodes)

Widget Mapping: FrameLayout (containers), TextView (Text), Button (Button), EditText (TextInput), and ScrollView (ScrollView and LazyList; ScionViewMounter.java:1244-1286). PushRoute and PopRoute mount nothing: they play a short slide of the root container and PushRoute sets the activity title (ScionViewMounter.java:4261-4288). PresentSheet is only logged (:954); Rust draws the sheet.

scion-platform
Provides unified cross-platform SecureStorage so apps never store tokens in plain JSON files: the iOS Security.framework Keychain, and on Android AES-256-GCM with a key held in the Android Keystore, over a private SharedPreferences file (ScionSecureStorage.java:16-26); EncryptedSharedPreferences is not used. Clipboard, haptics and the other device features are the sdk::* modules (crates/scion-platform/src/sdk/), which have iOS and Android backends for most of what they offer (read on 2026-12-30: remote push, sharing a file and video capture are iOS only, and voice has a backend on neither); the older Clipboard and Haptics traits in lib.rs have only a debug mock. App lifecycle events are in scion-core (lifecycle.rs).

6. Disk Bloat Prevention & scion-cli Toolchain
To eliminate the 60–100 GB combined footprint of Rust target/, Xcode DerivedData, Windows .pdb symbols, and Gradle caches:

Pre-Built Engine SDK Cache (~/.scion/sdk/<version>/): planned, not built. The goal is that scion-core, scion-layout, scion-ios, and scion-android are distributed as pre-compiled libraries cached once per machine, so user projects compile only their own screen code. Today an app compiles them from a framework checkout. The Android runner is the exception: its classes.dex is inside the scion binary and is written to ~/.scion/cache when needed.

Centralized Artifact Directory: scion-cli builds into ~/.scion/cache/target/v<scion version>, and wasm guests into ~/.scion/cache/wasm-target, deduplicating dependency builds across all projects. An explicit CARGO_TARGET_DIR or SCION_LOCAL_TARGET=1 wins (crates/scion-cli/src/build_cache.rs:45-65).

Zero xcodebuild / DerivedData in scion dev: On macOS, scion dev compiles the Rust app crate for the single active simulator target, copies the binary into ~/.scion/cache/ios-shell.app, ad-hoc signs it, and runs xcrun simctl install booted—creating zero files inside ~/Library/Developer/Xcode/DerivedData.

Zero Gradle in scion dev: On Windows/Linux/macOS, Android APKs are assembled directly via aapt2 + zipalign + apksigner around the precompiled ScionActivity.aar without starting a Gradle daemon. When a plugin of the app has a Java adapter, javac and d8 compile it into a second dex (since 0105c26), still without Gradle. Kotlin and Maven libraries are the exception: Gradle packages them once and is not run again until something native changes (since 2026-12-30, docs/NATIVE_PLUGINS.md). On iOS the selected Xcode's compilers build a plugin's Swift and Objective-C, without a project.

scion-cli Subcommands
Subcommand	Execution Mechanism	Purpose
scion new <name>	Scaffolds a small workspace: a root package (src/lib.rs, src/main.rs, scion.toml, .mcp.json) and app-shell, design-tokens and features/home crates (crates/scion-cli/src/scaffold.rs:85-95)	Zero Xcode/Android folders in user repo; ready for Codex/Claude immediately.
scion doctor	Checks rustup targets, Xcode CLI tools, Android SDK/NDK, tart	Diagnoses missing toolchains and prints exact fix commands.
scion dev	Builds and launches the app once, then on each edit builds a wasm32 guest of it and pushes that over the DevTools socket; the app runs it in the wasmi interpreter (crates/scion-cli/src/hot_dev.rs:1-15). There is no cdylib and no jump table. Cranelift is used only by scion dev --once --platform ios, when the nightly toolchain has it (crates/scion-cli/src/dev.rs:77-91,159). With `--device mac`, and by default when no Simulator is booted and no iPhone attached, an iOS app opens in a window on the Mac: the same UIKit host under Mac Catalyst	Keeps signal values, routes and scroll offsets across edits. Under 300 ms per reload is a target, not a measured result.
scion mcp	Runs an MCP server inside the CLI over stdio, or HTTP with --host (no SSE). Its UI tools (open_app, inspect_tree, tap_node, type_text, advance_clock, set_viewport, audit_screen, ...) drive the app at --root: it is compiled into the program that scion verify generates and runs headless in a process of its own (crates/scion-cli/src/mcp/app.rs). In a checkout of Scion, and without a workspace, they drive the hello-lippie reference app. Its workspace tools (scion_check, scion_verify, search, patch_apply, ...) work on --root. --read-only refuses what writes and what runs the app. On a Mac the app an agent drives reaches this computer and no other, so that a tap on Pay does not pay; --allow-network lets its requests out, and on Linux and Windows nothing holds them (`network` in the first answer says which). There is no trigger_hot_reload tool: open_app builds again after an edit and keeps the screen	Lets AI agents inspect snapped (x, y, w, h) bounds and drive UI flows deterministically, in their own app.
scion verify	Runs the app headlessly with a mock text measurer, never in a simulator, and since 9f2d47f opens every route the app declares (an app that declares none is verified on its launch screen alone, and the report says so), over nine viewport sizes from 320x568 to 1024x1366 in light and dark at font scales 1.0, 1.5 and 2.0, and 3.1 on the iPhone Pro size (crates/scion-cli/src/verify.rs:238), checks truncation, overlap, overflow, labels and touch targets, and emits a structured JSON pass/fail report. `--native` shows each screen in the real UIKit host on a Mac instead, in eleven looks, with a picture and the tree of native views of each (tier "catalyst", not an iPhone; docs/TESTING.md); `--gate` runs the tests of the app, scion check and this, with one short answer	One-command autonomous visual & layout regression audit for agents.
scion ship	Runs scion check, scion doctor, scion verify on the app being shipped (since f97f23a) and, if it is installed, cargo audit. Every store-bound or distribution-signed build (--stage production, --stage post-dev without --ad-hoc, --upload, or any build whose key signs for distribution) fails on a known vulnerability, on an audit that could not run, on a DEGRADED check and on a verify that did not run, from a cached shell as from a new one; where the key cannot be read before the build, the finished package is held to the same checks. A dev build, a dry run and a build signed for development, ad hoc or with a debug key only warn (ship.rs, AuditPolicy; changed on 2026-12-30, when post-dev stopped being advisory). A package for a store may not carry the motion-acceptance probe, --with-local-ai is refused because the on-device engines are gone, and an iOS build of an app whose plugins have Swift or Objective-C needs an Xcode, and is refused by name without one. Xcode may change the Apple developer account during a staged build only with --allow-provisioning-updates. cargo deny is not part of `scion ship`, but it is a step of the acceptance gate (`cargo deny check`, scripts/gate/full-gate.sh) as well as of CI (.github/workflows/dependencies.yml:52), and cargo-deny is installed on this machine — corrected on 2 January 2027, when this line's earlier wording, "runs in CI, not here", was read as meaning no local run exists and a published claim had to be withdrawn. Signs .ipa in pure Rust with the in-tree apple-codesign fork; --stage post-dev or production archives with xcodebuild if [ios] team_id is set and no certificate file is given, or builds with Gradle if a plugin has vendor code (a Maven library, Kotlin, a pinned .aar), inside ~/.scion/cache/ship (crates/scion-cli/src/release.rs:604-615); --upload uses xcrun altool; --cloud dispatches to an ephemeral Tart macOS VM. --export-archive is refused (ship.rs:1653). Signs .apk with apksigner and .aab with jarsigner, using the developer's keystore	One-command TestFlight, App Store, and verified Android delivery without touching Xcode or Android Studio.
scion gc	Purges ~/.scion/cache/target fingerprints older than 7 days and runs xcrun simctl delete unavailable	Limits cache growth. It does not hold it to 1 GB: the default ceiling for ~/.scion/cache is 8 GB (SCION_CACHE_MAX_GB, crates/scion-cli/src/cache.rs:33).
7. Six-Milestone Execution Plan
This is the original plan, kept as written. Where it differs from the sections above (cdylib hot reload, three-buffer flush, UILabel, .xcodeproj in /tmp), the sections above describe the code.
Execute these milestones strictly in order, verifying green builds and tests at each gate before advancing:

Milestone 1 — scion-core Arena, Signals & Virtual Clock: Implement SlotMap<NodeId, UiNode>, Copy Signal<T> with automatic dependency tracking, Viewport, VirtualClock (advance_clock(ms)), and MutationOp emission. Gate: cargo test -p scion-core passes unit tests proving mutating Signal<i32> marks only subscribed NodeIds dirty.

Milestone 2 — scion-layout + taffy 0.16.1 Engine: Mirror SlotMap into TaffyTree, implement Viewport safe-area/IME padding, auto_grid(), DPI pixel-snapping, and a mock TextMeasurer. Gate: cargo test -p scion-layout verifies responsive column reflow at 375pt vs 834pt and exact pixel snapping at 2.0x and 3.0x scale factors.

Milestone 3 — scion-ios Live UIKit Boot: Implement objc2-ui-kit window creation (UIWindow + UIViewController), MutationOp execution (UIView, UILabel, UIButton, UITextField, UIScrollView), UILabel::sizeThatFits text measurement, .with_native_view, and ScionActionTarget tap callbacks. Gate: examples/hello-lippie boots and responds to taps in the iOS Simulator via xcrun simctl.

Milestone 4 — scion-android Batched JNI Mounter: Build the precompiled ScionActivity.aar shim + crates/scion-android 3-buffer packed-array JNI flusher and direct aapt2/apksigner packager. Gate: examples/hello-lippie boots and responds to taps in the Android Emulator with zero Gradle files in the app repo.

Milestone 5 — scion-cli Dev Loop, scion mcp & scion verify: Implement scion new, scion dev (cdylib state-preserving hot-reload), scion mcp, scion verify, and scion gc. Gate: scion verify outputs a valid JSON audit report with zero clipped nodes across 375pt and 834pt viewports.

Milestone 6 — scion ship Release & Cloud Pipeline: Implement cargo audit pre-flight checks, apple-codesign pure-Rust .ipa signing, ephemeral /tmp .xcodeproj + App Store Connect .p8 JWT upload, Tart VM --cloud worker, and Android .aab/.apk release signing. Gate: End-to-end signed .ipa and .aab artifacts generated cleanly from examples/hello-lippie.