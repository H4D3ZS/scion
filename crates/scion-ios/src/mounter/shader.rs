//! Live GPU shader decorations ([`MotionKind::Shader`](scion_layout::motion::MotionKind::Shader)).
//!
//! Each shaded node gets a `CAMetalLayer` inserted behind its content. One shared Metal device,
//! queue and set of pipelines (compiled once from [`MSL`] at first use) render every live layer
//! from a dedicated `CADisplayLink` with no Rust runtime work per frame. Layers whose host view is
//! hidden or off-window are skipped, the link pauses when no shader is mounted, and with Reduce
//! Motion on each layer holds one still frame (redrawn only on resize). `TouchRipple` hosts get a
//! touch observer recognizer that records the finger position and then fails immediately, so it
//! never delays or cancels the view's own taps, scrolls or press animations.

use std::cell::{Cell, RefCell};
use std::ptr::NonNull;

use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_core_foundation::{CGFloat, CGRect, CGSize};
use objc2_foundation::{NSObject, NSObjectProtocol, NSRunLoop, NSRunLoopCommonModes, NSSet, NSString};
use objc2_metal::{
    MTLClearColor, MTLCommandBuffer, MTLCommandEncoder, MTLCommandQueue, MTLCreateSystemDefaultDevice,
    MTLDevice, MTLLibrary, MTLLoadAction, MTLPixelFormat, MTLPrimitiveType, MTLRenderCommandEncoder,
    MTLRenderPassDescriptor, MTLRenderPipelineDescriptor, MTLRenderPipelineState, MTLStoreAction,
};
use objc2_quartz_core::{
    CACurrentMediaTime, CADisplayLink, CALayer, CAMetalDrawable, CAMetalLayer,
    kCACornerCurveContinuous,
};
use objc2_ui_kit::{
    UIAccessibilityIsReduceMotionEnabled, UIEvent, UIGestureRecognizer, UIGestureRecognizerState,
    UITouch, UIView,
};
use scion_core::display::Demand;
use scion_core::NodeId;
use scion_layout::motion::ShaderPreset;

/// Metal Shading Language source for every [`ShaderPreset`]: one full-screen-triangle vertex
/// stage plus a fragment function per preset. Outputs premultiplied alpha.
const MSL: &str = r#"
#include <metal_stdlib>
using namespace metal;

struct U {
    float2 size; float time; float intensity;
    float4 c0; float4 c1; float4 c2;
    float2 touch; float touch_age; float pad;
};

struct VOut { float4 pos [[position]]; float2 uv; };

vertex VOut scion_vs(uint vid [[vertex_id]]) {
    float2 p = float2((vid << 1) & 2, vid & 2);
    VOut o;
    o.pos = float4(p * 2.0 - 1.0, 0.0, 1.0);
    o.uv = float2(p.x, 1.0 - p.y);
    return o;
}

static float hash21(float2 p) {
    p = fract(p * float2(123.34, 456.21));
    p += dot(p, p + 45.32);
    return fract(p.x * p.y);
}

static float vnoise(float2 p) {
    float2 i = floor(p);
    float2 f = fract(p);
    float2 w = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash21(i), hash21(i + float2(1.0, 0.0)), w.x),
               mix(hash21(i + float2(0.0, 1.0)), hash21(i + float2(1.0, 1.0)), w.x), w.y);
}

static float fbm(float2 p) {
    float v = 0.0;
    float a = 0.5;
    for (int i = 0; i < 4; i++) { v += a * vnoise(p); p = p * 2.03 + 17.0; a *= 0.5; }
    return v;
}

static float4 pm(float3 rgb, float a) { return float4(rgb * a, a); }

static float sq(float x) { return x * x; }

fragment float4 scion_aurora(VOut in [[stage_in]], constant U& u [[buffer(0)]]) {
    float aspect = u.size.x / max(u.size.y, 1.0);
    float2 p = in.uv * float2(aspect, 1.0) * 1.6;
    float t = u.time * 0.12;
    float2 q = float2(fbm(p + t), fbm(p + float2(5.2, 1.3) - t));
    float n = fbm(p + 2.5 * q + float2(t * 0.7, -t * 0.4));
    float m = smoothstep(0.25, 0.85, n);
    float3 col = mix(u.c0.rgb, u.c1.rgb, m);
    col = mix(col, u.c2.rgb, smoothstep(0.5, 0.95, q.x) * u.intensity);
    return pm(col, mix(u.c0.a, u.c1.a, m));
}

fragment float4 scion_ripple(VOut in [[stage_in]], constant U& u [[buffer(0)]]) {
    float drift = 0.08 * sin(u.time * 0.6 + in.uv.x * 3.0);
    float3 col = mix(u.c0.rgb, u.c1.rgb, clamp(in.uv.y * 0.85 + drift, 0.0, 1.0));
    float d = distance(in.uv * u.size, u.touch);
    float age = u.touch_age;
    float reach = max(u.size.x, u.size.y);
    float r = age * reach * 1.4;
    float ring = exp(-sq((d - r) / 22.0)) * exp(-age * 2.4);
    float glow = exp(-sq(d / (reach * 0.35))) * exp(-age * 5.0) * 0.5;
    col = mix(col, u.c2.rgb, clamp((ring + glow) * u.intensity, 0.0, 1.0));
    return pm(col, max(u.c0.a, u.c1.a));
}

fragment float4 scion_foil(VOut in [[stage_in]], constant U& u [[buffer(0)]]) {
    float2 uv = in.uv;
    float3 base = mix(u.c0.rgb, u.c1.rgb, uv.y);
    float band = uv.x * 1.3 + uv.y * 0.9 - u.time * 0.25;
    float3 irid = 0.5 + 0.5 * cos(6.28318 * (band + float3(0.0, 0.33, 0.67)));
    irid = mix(irid, u.c2.rgb, 0.35);
    float grain = vnoise(uv * u.size * 0.025) * 0.12;
    float spec = pow(max(0.0, sin(band * 3.14159)), 24.0);
    float3 col = mix(base, irid, (0.35 + grain) * u.intensity) + spec * u.intensity * 0.6;
    return pm(min(col, float3(1.0)), mix(u.c0.a, u.c1.a, uv.y));
}

fragment float4 scion_grain(VOut in [[stage_in]], constant U& u [[buffer(0)]]) {
    float2 cell = floor(in.uv * u.size);
    float n = hash21(cell + floor(u.time * 24.0) * 17.13) * 2.0 - 1.0;
    float a = abs(n) * u.intensity * 0.18 * u.c0.a;
    return pm(n > 0.0 ? float3(1.0) : u.c0.rgb, a);
}
"#;

/// Fragment entry point per [`ShaderPreset::code`].
const FRAGMENTS: [&str; 4] = ["scion_aurora", "scion_ripple", "scion_foil", "scion_grain"];

/// Time the still frame shows under Reduce Motion (a representative, non-degenerate pose).
const STILL_TIME: f32 = 3.0;

/// Mirrors `struct U` in [`MSL`] (80 bytes, `float4` members 16-byte aligned).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct Uniforms {
    size: [f32; 2],
    time: f32,
    intensity: f32,
    c0: [f32; 4],
    c1: [f32; 4],
    c2: [f32; 4],
    touch: [f32; 2],
    touch_age: f32,
    pad: f32,
}

const _: () = assert!(std::mem::size_of::<Uniforms>() == 80);

/// `0xRRGGBBAA` to straight-alpha `[r, g, b, a]`.
fn rgba(c: u32) -> [f32; 4] {
    let [r, g, b, a] = c.to_be_bytes();
    [r, g, b, a].map(|v| f32::from(v) / 255.0)
}

struct Renderer {
    device: Retained<ProtocolObject<dyn MTLDevice>>,
    queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    pipelines: Vec<Retained<ProtocolObject<dyn MTLRenderPipelineState>>>,
}

type Pipelines = Vec<Retained<ProtocolObject<dyn MTLRenderPipelineState>>>;

/// Compiles `source` (the vertex stage plus every [`FRAGMENTS`] entry) into one pipeline per
/// preset; `Err` carries the Metal compiler's message.
fn compile(device: &ProtocolObject<dyn MTLDevice>, source: &str) -> Result<Pipelines, String> {
    let library = device
        .newLibraryWithSource_options_error(&NSString::from_str(source), None)
        .map_err(|e| e.localizedDescription().to_string())?;
    let function = |name: &str| library.newFunctionWithName(&NSString::from_str(name)).ok_or_else(|| format!("missing function `{name}`"));
    let vertex = function("scion_vs")?;
    let mut pipelines = Vec::with_capacity(FRAGMENTS.len());
    for name in FRAGMENTS {
        let fragment = function(name)?;
        let desc = MTLRenderPipelineDescriptor::new();
        desc.setVertexFunction(Some(&vertex));
        desc.setFragmentFunction(Some(&fragment));
        // SAFETY: color attachment 0 always exists on a render pipeline descriptor.
        let attachment = unsafe { desc.colorAttachments().objectAtIndexedSubscript(0) };
        attachment.setPixelFormat(MTLPixelFormat::BGRA8Unorm);
        pipelines.push(device.newRenderPipelineStateWithDescriptor_error(&desc).map_err(|e| e.localizedDescription().to_string())?);
    }
    Ok(pipelines)
}

impl Renderer {
    /// Creates the device, queue and all preset pipelines, or `None` without usable Metal.
    fn new() -> Option<Self> {
        let device = MTLCreateSystemDefaultDevice()?;
        let queue = device.newCommandQueue()?;
        #[cfg(scion_hot)]
        let owned = HOT_SOURCE.with(|s| s.borrow().clone()).unwrap_or_else(|| MSL.to_string());
        #[cfg(scion_hot)]
        let source = owned.as_str();
        #[cfg(not(scion_hot))]
        let source = MSL;
        let pipelines = compile(&device, source).ok()?;
        Some(Self { device, queue, pipelines })
    }

    /// Encodes and presents one frame of `preset` into `layer`.
    fn draw(&self, layer: &CAMetalLayer, preset: ShaderPreset, uniforms: &Uniforms) {
        let Some(drawable) = layer.nextDrawable() else {
            return;
        };
        let pass = MTLRenderPassDescriptor::renderPassDescriptor();
        // SAFETY: color attachment 0 always exists on a render pass descriptor.
        let attachment = unsafe { pass.colorAttachments().objectAtIndexedSubscript(0) };
        attachment.setTexture(Some(&drawable.texture()));
        attachment.setLoadAction(MTLLoadAction::Clear);
        attachment.setStoreAction(MTLStoreAction::Store);
        attachment.setClearColor(MTLClearColor { red: 0.0, green: 0.0, blue: 0.0, alpha: 0.0 });
        let Some(commands) = self.queue.commandBuffer() else {
            return;
        };
        let Some(encoder) = commands.renderCommandEncoderWithDescriptor(&pass) else {
            return;
        };
        encoder.setRenderPipelineState(&self.pipelines[preset.code() as usize]);
        // SAFETY: `uniforms` is a live `#[repr(C)]` value whose layout matches `struct U`; Metal
        // copies the bytes during the call. Three vertices form the full-screen triangle.
        unsafe {
            encoder.setFragmentBytes_length_atIndex(
                NonNull::from(uniforms).cast(),
                std::mem::size_of::<Uniforms>(),
                0,
            );
            encoder.drawPrimitives_vertexStart_vertexCount(MTLPrimitiveType::Triangle, 0, 3);
        }
        encoder.endEncoding();
        // SAFETY: `drawable` is a live `CAMetalDrawable` (an `MTLDrawable`) from this layer.
        let _: () = unsafe { msg_send![&*commands, presentDrawable: &*drawable] };
        commands.commit();
    }
}

/// One mounted shader layer.
struct Instance {
    node: NodeId,
    host: Weak<UIView>,
    layer: Retained<CAMetalLayer>,
    preset: ShaderPreset,
    speed: f32,
    uniforms: Uniforms,
    started_at: f64,
    touch_at: Option<f64>,
    drawn: bool,
}

impl Instance {
    /// Whether the host and every ancestor are visible and on screen.
    fn host_visible(host: &UIView) -> bool {
        if host.window().is_none() {
            return false;
        }
        let mut current = Some(host.retain());
        while let Some(view) = current {
            if view.isHidden() || view.alpha() <= 0.0 {
                return false;
            }
            current = view.superview();
        }
        true
    }

    /// Renders a frame if anything changed (time, touch, size); returns `false` once the host
    /// view has been deallocated so the instance can be dropped.
    fn tick(&mut self, renderer: &Renderer, now: f64, still: bool) -> bool {
        let Some(host) = self.host.load() else {
            return false;
        };
        if !Self::host_visible(&host) {
            return true;
        }
        let bounds = self.layer.bounds().size;
        if bounds.width < 1.0 || bounds.height < 1.0 {
            return true;
        }
        let scale = host.contentScaleFactor();
        let wanted = CGSize::new(bounds.width * scale, bounds.height * scale);
        if self.layer.drawableSize() != wanted {
            self.layer.setContentsScale(scale);
            self.layer.setDrawableSize(wanted);
            self.drawn = false;
        }
        let touch_age = self.touch_at.map(|at| (now - at) as f32);
        let touch_live = !still && touch_age.is_some_and(|age| age < 1.6);
        let animating = !still && self.speed > 0.0;
        if self.drawn && !animating && !touch_live {
            return true;
        }
        self.uniforms.size = [bounds.width as f32, bounds.height as f32];
        self.uniforms.time = if still {
            STILL_TIME
        } else {
            (now - self.started_at) as f32 * self.speed + STILL_TIME
        };
        self.uniforms.touch_age = if touch_live { touch_age.unwrap_or(1e3) } else { 1e3 };
        renderer.draw(&self.layer, self.preset, &self.uniforms);
        self.drawn = true;
        true
    }
}

struct ShaderState {
    renderer: Renderer,
    instances: Vec<Instance>,
    link: Retained<CADisplayLink>,
    _ticker: Retained<ScionShaderTicker>,
}

#[cfg(scion_hot)]
thread_local! {
    /// Shader library source swapped in by `scion dev`, used by renderers created later.
    static HOT_SOURCE: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Swaps in a new Metal library for every shader preset (`scion dev` `HotPatchAssets`): compiles
/// it, replaces the live pipelines and redraws every mounted layer on the next tick. A source
/// that does not compile leaves the running shaders untouched and returns the compiler message.
#[cfg(scion_hot)]
pub(crate) fn hot_swap_library(source: &str) -> Result<(), String> {
    let live = STATE.with(|cell| {
        let mut state = cell.borrow_mut();
        let Some(state) = state.as_mut() else { return Ok(false) };
        let pipelines = compile(&state.renderer.device, source)?;
        state.renderer.pipelines = pipelines;
        for instance in &mut state.instances {
            instance.drawn = false;
        }
        Ok::<bool, String>(true)
    })?;
    if !live {
        // Nothing mounted yet: validate now, use it when the first shader mounts.
        let device = MTLCreateSystemDefaultDevice().ok_or("Metal is unavailable")?;
        compile(&device, source)?;
    }
    HOT_SOURCE.with(|s| *s.borrow_mut() = Some(source.to_string()));
    repace();
    Ok(())
}

thread_local! {
    /// `None` until the first shader mounts; stays `None` if Metal is unavailable.
    static STATE: RefCell<Option<ShaderState>> = const { RefCell::new(None) };
    /// Set once Metal setup has been attempted (so a failure is not retried every frame).
    static TRIED: Cell<bool> = const { Cell::new(false) };
}

fn ensure_state(mtm: MainThreadMarker) -> bool {
    STATE.with(|cell| {
        if cell.borrow().is_some() {
            return true;
        }
        if TRIED.with(|t| t.replace(true)) {
            return false;
        }
        let Some(renderer) = Renderer::new() else {
            return false;
        };
        let ticker = ScionShaderTicker::new(mtm);
        // SAFETY: every Objective-C object is a valid `AnyObject`; `ticker` implements `tick:`
        // and is retained in `STATE` for as long as the link exists.
        let target: &AnyObject = unsafe { &*(Retained::as_ptr(&ticker).cast::<AnyObject>()) };
        // SAFETY: `target` responds to `tick:` on the main thread.
        let link = unsafe { CADisplayLink::displayLinkWithTarget_selector(target, sel!(tick:)) };
        crate::pacing::apply(&link, Demand::Ambient);
        // SAFETY: attaching to the main run loop on the main thread with a static mode constant.
        unsafe { link.addToRunLoop_forMode(&NSRunLoop::mainRunLoop(), NSRunLoopCommonModes) };
        *cell.borrow_mut() = Some(ShaderState { renderer, instances: Vec::new(), link, _ticker: ticker });
        true
    })
}

/// Mounts (or replaces) `node`'s shader layer behind `host`'s content. Returns the layer to keep
/// fitted to the host's bounds, or `None` when Metal is unavailable (callers fall back to a
/// static gradient).
pub(super) fn attach(
    node: NodeId,
    host: &UIView,
    preset: ShaderPreset,
    colors: [u32; 3],
    speed: f32,
    intensity: f32,
    mtm: MainThreadMarker,
) -> Option<Retained<CAMetalLayer>> {
    if !ensure_state(mtm) {
        return None;
    }
    STATE.with(|cell| {
        let mut guard = cell.borrow_mut();
        let state = guard.as_mut()?;
        state.instances.retain(|i| {
            let same = i.node == node;
            if same {
                i.layer.removeFromSuperlayer();
            }
            !same
        });
        let layer = CAMetalLayer::new();
        layer.setDevice(Some(&state.renderer.device));
        layer.setPixelFormat(MTLPixelFormat::BGRA8Unorm);
        layer.setFramebufferOnly(true);
        layer.setOpaque(false);
        layer.setMasksToBounds(true);
        host.layer().insertSublayer_atIndex(&layer, 0);
        if preset == ShaderPreset::TouchRipple && !has_touch_observer(host) {
            host.addGestureRecognizer(&ScionTouchObserver::new(node, mtm));
        }
        state.instances.push(Instance {
            node,
            host: Weak::from(host),
            layer: layer.clone(),
            preset,
            speed: speed.max(0.0),
            uniforms: Uniforms {
                intensity: intensity.clamp(0.0, 1.0),
                c0: rgba(colors[0]),
                c1: rgba(colors[1]),
                c2: rgba(colors[2]),
                touch_age: 1e3,
                ..Uniforms::default()
            },
            started_at: CACurrentMediaTime(),
            touch_at: None,
            drawn: false,
        });
        crate::pacing::apply(&state.link, Demand::Ambient);
        Some(layer)
    })
}

/// Fits a shader layer to its host's bounds and corner shape (no implicit animation; the caller
/// wraps this in a disabled-actions transaction).
pub(super) fn fit(layer: &CAMetalLayer, bounds: CGRect, host_layer: &CALayer) {
    layer.setFrame(bounds);
    layer.setCornerRadius(host_layer.cornerRadius());
    layer.setMaskedCorners(host_layer.maskedCorners());
    // SAFETY: `kCACornerCurveContinuous` is an immutable QuartzCore constant (iOS 13+).
    layer.setCornerCurve(unsafe { kCACornerCurveContinuous });
}

fn has_touch_observer(host: &UIView) -> bool {
    host.gestureRecognizers()
        .is_some_and(|all| all.iter().any(|g| g.downcast_ref::<ScionTouchObserver>().is_some()))
}

fn note_touch(node: NodeId, x: CGFloat, y: CGFloat) {
    STATE.with(|cell| {
        if let Ok(mut guard) = cell.try_borrow_mut()
            && let Some(state) = guard.as_mut()
            && let Some(instance) = state.instances.iter_mut().find(|i| i.node == node)
        {
            instance.uniforms.touch = [x as f32, y as f32];
            instance.touch_at = Some(CACurrentMediaTime());
            // A finger on a touch-reactive shader is interactive: full panel rate, even in
            // Low Power Mode.
            crate::pacing::apply(&state.link, Demand::Interactive);
        }
    });
}

/// Renders every live shader for the frame presented at `target` (the display link's
/// `targetTimestamp`, so `iTime` follows presentation time at any refresh rate), then re-paces
/// the ticker: interactive while a touch ripple is live, ambient while anything animates (30Hz
/// in Low Power Mode), paused when every layer holds a still frame.
fn tick_all(target: f64) {
    STATE.with(|cell| {
        let Ok(mut guard) = cell.try_borrow_mut() else {
            return;
        };
        let Some(state) = guard.as_mut() else {
            return;
        };
        let still = UIAccessibilityIsReduceMotionEnabled();
        let renderer = &state.renderer;
        state.instances.retain_mut(|instance| instance.tick(renderer, target, still));
        crate::pacing::apply(&state.link, demand(&state.instances, target, still));
    });
}

fn demand(instances: &[Instance], now: f64, still: bool) -> Demand {
    if still || instances.is_empty() {
        return if instances.iter().all(|i| i.drawn) { Demand::Idle } else { Demand::Ambient };
    }
    if instances.iter().any(|i| i.touch_at.is_some_and(|at| now - at < 1.6)) {
        Demand::Interactive
    } else if instances.iter().any(|i| i.speed > 0.0 || !i.drawn) {
        Demand::Ambient
    } else {
        Demand::Idle
    }
}

/// Re-applies pacing after a display or Low Power Mode change.
pub(crate) fn repace() {
    STATE.with(|cell| {
        if let Ok(guard) = cell.try_borrow()
            && let Some(state) = guard.as_ref()
        {
            let still = UIAccessibilityIsReduceMotionEnabled();
            crate::pacing::apply(&state.link, demand(&state.instances, CACurrentMediaTime(), still));
        }
    });
}

define_class!(
    /// `CADisplayLink` target that renders every live shader layer once per vsync.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionShaderTicker"]
    struct ScionShaderTicker;

    unsafe impl NSObjectProtocol for ScionShaderTicker {}

    impl ScionShaderTicker {
        #[unsafe(method(tick:))]
        fn tick(&self, link: &CADisplayLink) {
            tick_all(link.targetTimestamp());
        }
    }
);

impl ScionShaderTicker {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(());
        // SAFETY: `NSObject`'s `init` is valid after `set_ivars`.
        unsafe { msg_send![super(this), init] }
    }
}

define_class!(
    /// Observes touch-down positions for a `TouchRipple` shader, then fails immediately so it
    /// never delays, cancels or competes with the host's own controls and gestures.
    #[unsafe(super(UIGestureRecognizer))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionTouchObserver"]
    #[ivars = NodeId]
    struct ScionTouchObserver;

    impl ScionTouchObserver {
        #[unsafe(method(touchesBegan:withEvent:))]
        fn touches_began(&self, touches: &NSSet<UITouch>, event: &UIEvent) {
            // SAFETY: forwarding the override to `UIGestureRecognizer`'s implementation.
            let _: () = unsafe { msg_send![super(self), touchesBegan: touches, withEvent: event] };
            let point = self.locationInView(self.view().as_deref());
            note_touch(*self.ivars(), point.x, point.y);
            self.setState(UIGestureRecognizerState::Failed);
        }
    }
);

impl ScionTouchObserver {
    fn new(node: NodeId, mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(node);
        // SAFETY: `init` is `UIGestureRecognizer`'s plain initializer (no target/action).
        let observer: Retained<Self> = unsafe { msg_send![super(this), init] };
        observer.setCancelsTouchesInView(false);
        observer.setDelaysTouchesEnded(false);
        observer
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgba_unpacks_big_endian_channels() {
        assert_eq!(rgba(0xFF00_80FF), [1.0, 0.0, 128.0 / 255.0, 1.0]);
    }

    #[test]
    fn every_preset_has_a_fragment_in_the_source() {
        for preset in ShaderPreset::ALL {
            let name = FRAGMENTS[preset.code() as usize];
            assert!(MSL.contains(&format!("fragment float4 {name}(")), "{name}");
        }
    }
}
