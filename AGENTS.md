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
                  │  UIButton / UIScrollView  │  Button / RecyclerView    │
                  └───────────────────────────┴───────────────────────────┘

Non-Negotiable Agent Guardrails
No Custom Pixel Canvas for Standard Widgets: Never rasterize buttons, text, inputs, or scroll containers with wgpu or CPU buffers. Every standard primitive mounts an authentic OS view (wgpu is strictly isolated to an explicit MetalSurface / VulkanSurface leaf node).

Zero Nested Generic Widget Types: Never build nested generic structs (VStack<HStack<Text>>). All nodes live in a flat SlotMap<NodeId, UiNode> arena, and all builder methods accept and return a concrete NodeBuilder<'_>.

Zero Heavy Proc-Macros in User Code: Do not introduce syn/quote procedural macros into scion-core or app templates; rely strictly on concrete structs, Copy handles, and plain functions so incremental builds stay sub-second.

No Custom DSLs or Source Transpilers: Do not invent a custom UI language (like Contract) or transpile Rust to SwiftUI/Jetpack Compose source files. User code is 100% standard Rust driving native views directly at runtime.

Single Geometry Authority (taffy): Disable Apple Auto Layout (translatesAutoresizingMaskIntoConstraints = true) and avoid Android ConstraintLayout. taffy computes exact (x, y, width, height) rectangles in Rust and sets native frames directly.

Quarantined unsafe & Debug Surfaces: User application code must be 100% Safe Rust. All unsafe FFI calls (objc2, JNIEnv, hot-reload jump tables) are strictly isolated inside scion-ios, scion-android, and scion-cli behind generational SlotMap NodeId handles. All scion mcp and hot-reload sockets must be gated behind #[cfg(debug_assertions)] so they are stripped from scion ship release binaries.


scion/
├── Cargo.toml                     # Workspace root & low-disk dev profile
├── AGENTS.md                      # Master agent invariants (symlink CLAUDE.md -> AGENTS.md)
├── LICENSE-MIT
├── LICENSE-APACHE
├── TRADEMARKS.md                  # Protects "Scion" & "Lippie" brand marks
├── crates/
│   ├── scion-core/                # SlotMap arena, Copy signals, Viewport, VirtualClock, MutationOp
│   ├── scion-layout/              # taffy 0.16.1 wrapper, text measurement, DPI snapping
│   ├── scion-ios/                 # objc2 / objc2-ui-kit mounter & UIControl trampolines
│   ├── scion-android/             # Packed-array JNI bridge & Android view mounter
│   ├── scion-platform/            # Unified cross-platform entry, secure storage & lifecycle traits
│   ├── scion-ui/                  # Public user-facing facade crate (`use scion_ui::prelude::*;`)
│   └── scion-cli/                 # `scion new`, `scion dev`, `scion mcp`, `scion verify`, `scion ship`, `scion gc`
├── templates/
│   ├── ios-shell.app/             # Pre-built static iOS app bundle shell (bypasses Xcode DerivedData)
│   └── android-runner/            # Precompiled ScionActivity.aar (zero user Gradle)
└── examples/
    └── hello-lippie/              # Reference counter + responsive auto-grid demo app

Cargo.toml:
[workspace]
resolver = "2"
members = [
    "crates/scion-core",
    "crates/scion-layout",
    "crates/scion-ios",
    "crates/scion-android",
    "crates/scion-platform",
    "crates/scion-ui",
    "crates/scion-cli",
    "examples/hello-lippie",
]

[workspace.dependencies]
slotmap = "1.0"
taffy = "0.16.1"
objc2 = "0.6"
objc2-foundation = "0.3"
objc2-ui-kit = "0.3.2"
jni = "0.22.4"
apple-codesign = "0.29.0"
serde = { version = "1.0", features = ["derive"] }
serde_json = "1.0"

[profile.dev]
opt-level = 0
debug = "line-tables-only"
split-debuginfo = "unpacked"

[profile.dev.package."*"]
opt-level = 1
debug = false
incremental = false

[profile.release]
opt-level = "z"
lto = "thin"
codegen-units = 1
strip = "symbols"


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

LazyList (virtualized UICollectionView / RecyclerView backed by item count + builder callback)

MetalSurface (raw CAMetalLayer / SurfaceView pointer for wgpu)

Raw OS View Escape Hatch (.with_native_view(|view| ...)): Allows builders to register a post-mount callback receiving the underlying platform view handle (&UIView on iOS, &JObject on Android) so developers can embed MapKit, camera previews, or custom SDKs without waiting for wrapper crates.

Seekable Virtual Clock (VirtualClock): All framework timers, debouncers, and transition clocks read from VirtualClock (now_ms: u64). In production, it advances via monotonic system ticks; under scion mcp / scion verify, advance_clock(ms: u64) fast-forwards deterministic time in 0ms so AI agents never rely on flaky sleep() calls.

Platform Diff Queue (MutationOp)
Every frame pass produces a flat Vec<MutationOp> representing the minimal delta required to synchronize native OS views with Rust state:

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
}
4. scion-layout — Responsive taffy 0.16.1 Engine
scion-layout owns a TaffyTree<NodeId> synchronized 1:1 with scion-core's SlotMap:

Automatic Safe-Area & Keyboard Avoidance: On WidgetKind::Screen, unless .ignore_safe_area() is set, scion-layout injects viewport.safe_insets into Style.padding, and when .avoid_keyboard(KeyboardBehavior::PadBottom) is active, sets padding.bottom = viewport.safe_insets.bottom.max(viewport.keyboard_height).

Native Text Leaf Measurement: When TaffyTree::compute_layout_with_measure visits a Text or Button node, it invokes TextMeasurer::measure(text, font_size * viewport.font_scale, weight, max_width) backed by UILabel::sizeThatFits on iOS and android.text.StaticLayout on Android—eliminating clipped text when users enable OS Dynamic Type.

Auto-Fit Responsive Grids (cx.auto_grid(min_item_width)): Compiles directly to taffy CSS Grid grid_template_columns: vec![repeat(GridTrackRepetition::AutoFit, vec![minmax(length(min_item_width), fr(1.0))])] so cards reflow automatically from 1 column on iPhone (375pt) to 2–4 columns on iPad (834pt+) without manual breakpoint listeners.

Physical DPI Pixel Snapping: Immediately before emitting MutationOp::SetFrame, every coordinate is snapped to physical pixels:

Rust
let snap = |v: f32| (v * viewport.scale_factor).round() / viewport.scale_factor;
5. scion-ios, scion-android & scion-platform
iOS (crates/scion-ios)
Zero Swift/Objective-C Files: Calls UIApplicationMain and objc2-ui-kit directly on the main thread (MainThreadMarker).

View Registry: Maintains FxHashMap<NodeId, Retained<UIView>>.

Widget Mapping: Screen/View → UIView; Text → UILabel (numberOfLines = 0); Button → UIButton wired via a define_class! Objective-C target-action trampoline (ScionActionTarget) pushing (handler_id, EventPayload) into Rust's event queue on TouchUpInside; TextInput → UITextField (EditingChanged); ScrollView → UIScrollView; LazyList → UICollectionView.

Live OS Observers: Listens to UIKeyboardWillChangeFrameNotification, UIContentSizeCategoryDidChangeNotification, and UITraitCollection dark-mode changes to update Viewport and trigger an immediate layout flush.

Android (crates/scion-android)
Zero User Gradle/Kotlin: Ships a pre-compiled ScionActivity.aar containing a single root FrameLayout (ScionRootView) and WindowInsetsCompat.setOnApplyWindowInsetsListener feeding live status bar, navigation bar, and WindowInsetsCompat.Type.ime() heights into Rust via JNI.

Single-Call Batched Packed-Array JNI Flush: Packs the entire frame's Vec<MutationOp> into three flat primitive buffers flushed in one single JNI boundary crossing per frame:

opcodes: &[i32] (opcode + NodeId high/low bits + parent/child IDs + RGBA colors)

floats: &[f32] (x, y, width, height, font_size, corner_radius, opacity)

strings: Vec<String> (text payloads referenced by index in opcodes)

Widget Mapping: FrameLayout (containers), TextView (Text), Button (Button), EditText (TextInput), ScrollView (ScrollView), and RecyclerView (LazyList).

scion-platform
Provides unified cross-platform SecureStorage (backed by iOS Security.framework Keychain and Android KeyStore / EncryptedSharedPreferences), clipboard, haptics, and app lifecycle hooks so apps never store tokens in plain JSON files.

6. Disk Bloat Prevention & scion-cli Toolchain
To eliminate the 60–100 GB combined footprint of Rust target/, Xcode DerivedData, Windows .pdb symbols, and Gradle caches:

Pre-Built Engine SDK Cache (~/.scion/sdk/<version>/): scion-core, scion-layout, scion-ios, and scion-android are distributed as pre-compiled static/dynamic libraries cached once per machine. User projects link against that single cached artifact and compile only their own screen code (~80–150 MB per project).

Centralized Artifact Directory: scion-cli sets CARGO_TARGET_DIR=~/.scion/cache/target on every Cargo invocation, deduplicating dependency builds across all projects.

Zero xcodebuild / DerivedData in scion dev: On macOS, scion dev compiles the Rust app crate for the single active simulator target, copies the binary into ~/.scion/cache/ios-shell.app, ad-hoc signs it, and runs xcrun simctl install booted—creating zero files inside ~/Library/Developer/Xcode/DerivedData.

Zero Gradle in scion dev: On Windows/Linux/macOS, Android APKs are assembled directly via aapt2 + zipalign + apksigner around the precompiled ScionActivity.aar without starting a Gradle daemon.

scion-cli Subcommands
Subcommand	Execution Mechanism	Purpose
scion new <name>	Scaffolds minimal Cargo.toml + src/main.rs + .mcp.json	Zero Xcode/Android folders in user repo; ready for Codex/Claude immediately.
scion doctor	Checks rustup targets, Xcode CLI tools, Android SDK/NDK, tart	Diagnoses missing toolchains and prints exact fix commands.
scion dev	Compiles user app with Cranelift (-Zcodegen-backend=cranelift) into a cdylib and hot-patches function pointers via jump-table swap	Preserves live SlotMap signal state across edits with <300ms native UI reload.
scion mcp	Runs an embedded stdio/SSE MCP Server (#[cfg(debug_assertions)]) exposing inspect_tree, get_viewport, advance_clock(ms), tap_node(id), type_text(id, str), and trigger_hot_reload	Lets AI agents inspect snapped native (x, y, w, h) bounds and drive UI flows deterministically.
scion verify	Boots the app headlessly/in simulator, toggles dark_mode, resizes Viewport (375x812 phone vs 834x1194 tablet), tests font_scale = 1.5 for text truncation/overlap, and emits a structured JSON pass/fail report	One-command autonomous visual & layout regression audit for agents.
scion ship	Runs cargo audit + cargo deny; signs dev .ipa in pure Rust via apple-codesign (0.29.0); generates ephemeral .xcodeproj in /tmp for xcodebuild -exportArchive + xcrun altool (or dispatches to an ephemeral Tart macOS VM via --cloud); signs Android .aab/.apk with Play/Developer Verification keys	One-command TestFlight, App Store, and verified Android delivery without touching Xcode or Android Studio.
scion gc	Purges ~/.scion/cache/target fingerprints older than 7 days and runs xcrun simctl delete unavailable	Keeps total machine disk usage under ~1 GB.
7. Six-Milestone Execution Plan
Execute these milestones strictly in order, verifying green builds and tests at each gate before advancing:

Milestone 1 — scion-core Arena, Signals & Virtual Clock: Implement SlotMap<NodeId, UiNode>, Copy Signal<T> with automatic dependency tracking, Viewport, VirtualClock (advance_clock(ms)), and MutationOp emission. Gate: cargo test -p scion-core passes unit tests proving mutating Signal<i32> marks only subscribed NodeIds dirty.

Milestone 2 — scion-layout + taffy 0.16.1 Engine: Mirror SlotMap into TaffyTree, implement Viewport safe-area/IME padding, auto_grid(), DPI pixel-snapping, and a mock TextMeasurer. Gate: cargo test -p scion-layout verifies responsive column reflow at 375pt vs 834pt and exact pixel snapping at 2.0x and 3.0x scale factors.

Milestone 3 — scion-ios Live UIKit Boot: Implement objc2-ui-kit window creation (UIWindow + UIViewController), MutationOp execution (UIView, UILabel, UIButton, UITextField, UIScrollView), UILabel::sizeThatFits text measurement, .with_native_view, and ScionActionTarget tap callbacks. Gate: examples/hello-lippie boots and responds to taps in the iOS Simulator via xcrun simctl.

Milestone 4 — scion-android Batched JNI Mounter: Build the precompiled ScionActivity.aar shim + crates/scion-android 3-buffer packed-array JNI flusher and direct aapt2/apksigner packager. Gate: examples/hello-lippie boots and responds to taps in the Android Emulator with zero Gradle files in the app repo.

Milestone 5 — scion-cli Dev Loop, scion mcp & scion verify: Implement scion new, scion dev (cdylib state-preserving hot-reload), scion mcp, scion verify, and scion gc. Gate: scion verify outputs a valid JSON audit report with zero clipped nodes across 375pt and 834pt viewports.

Milestone 6 — scion ship Release & Cloud Pipeline: Implement cargo audit pre-flight checks, apple-codesign pure-Rust .ipa signing, ephemeral /tmp .xcodeproj + App Store Connect .p8 JWT upload, Tart VM --cloud worker, and Android .aab/.apk release signing. Gate: End-to-end signed .ipa and .aab artifacts generated cleanly from examples/hello-lippie.