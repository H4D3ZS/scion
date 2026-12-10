//! Debug / `devtools` builds only: vsync frame telemetry, the `ScionPerfOverlay` HUD and
//! tap-to-inspect for iOS.
//!
//! - **Telemetry:** every `CADisplayLink` tick closes one frame: the hardware budget is
//!   `targetTimestamp - timestamp` (8.33ms at 120Hz, 16.67ms at 60Hz), the actual interval is the
//!   time since the previous tick, and a frame whose interval exceeds the budget by 15% counts as
//!   dropped. Memory is the task's `phys_footprint` from `task_info(TASK_VM_INFO)`.
//! - **HUD:** a draggable pill added to the window above the root view controller, so `taffy`
//!   never sees it. It shows live FPS, a 60-frame sparkline (green / amber / red), dropped
//!   frames, `Rust + Taffy` microseconds, native mount milliseconds and RAM. Toggle it with a
//!   shake, a three-finger tap, the `DevTools` dashboard, or `SCION_PERF_OVERLAY=1`
//!   (`scion.toml` `[dev] perf_overlay = true`).
//! - **Inspect:** with inspect mode on, a tap is hit-tested against the real `UIView`
//!   hierarchy, mapped back to its `NodeId`, highlighted (border box, padding box, margin box)
//!   and sent to `DevTools` with its layout, safe area, native class and bound signals.

use std::cell::Cell;

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_core_foundation::{CGFloat, CGPoint, CGRect, CGSize};
use objc2_foundation::{NSObject, NSObjectProtocol, NSString};
use objc2_quartz_core::{CALayer, kCACornerCurveContinuous};
use objc2_ui_kit::{
    NSObjectUIAccessibility, UIColor, UIFont, UIGestureRecognizerState, UILabel, UIPanGestureRecognizer,
    UITapGestureRecognizer, UIView, UIWindow,
};
use scion_core::devtools::{self, FRAMES, FrameHealth, FrameStats};
use scion_core::{NodeId, Runtime};

use crate::mounter::{IosMounter, uicolor_from_rgba};

const HUD_SIZE: CGSize = CGSize { width: 232.0, height: 84.0 };
const BARS: usize = 60;
const SPARK_W: CGFloat = 212.0;
const SPARK_H: CGFloat = 22.0;
/// HUD text refresh interval: fast enough to read, slow enough not to perturb what it measures.
const HUD_REFRESH_S: f64 = 0.25;

/// Physical memory footprint of this process (`task_vm_info.phys_footprint`), `0` if unavailable.
#[must_use]
pub fn phys_footprint_bytes() -> u64 {
    const TASK_VM_INFO: i32 = 22;
    // Large enough for every revision of `task_vm_info`; the kernel fills what it knows.
    let mut info = [0u64; 64];
    let mut count: u32 = (std::mem::size_of_val(&info) / 4) as u32;
    unsafe extern "C" {
        static mach_task_self_: u32;
        fn task_info(task: u32, flavor: i32, info: *mut i32, count: *mut u32) -> i32;
    }
    // SAFETY: `info` is a writable buffer of `count` natural_t words; `mach_task_self_` is the
    // process's task port, initialized by libSystem before `main`.
    let kr = unsafe { task_info(mach_task_self_, TASK_VM_INFO, info.as_mut_ptr().cast(), &mut count) };
    // `phys_footprint` sits at byte offset 144 (word 18) in every revision that has it.
    if kr == 0 && count as usize * 4 >= 152 { info[18] } else { 0 }
}

pub(crate) struct GestureIvars {
    /// Set by the actions, consumed by [`IosDevtools::after_vsync`] (the actions cannot borrow
    /// the app state they run inside of).
    toggle: Cell<bool>,
    inspect_at: Cell<Option<CGPoint>>,
}

define_class!(
    /// Target for the HUD drag, the three-finger toggle and inspect taps.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionDevtoolsTarget"]
    #[ivars = GestureIvars]
    pub(crate) struct ScionDevtoolsTarget;

    unsafe impl NSObjectProtocol for ScionDevtoolsTarget {}

    impl ScionDevtoolsTarget {
        #[unsafe(method(toggleHud:))]
        fn toggle_hud(&self, _tap: &UITapGestureRecognizer) {
            self.ivars().toggle.set(true);
        }

        #[unsafe(method(dragHud:))]
        fn drag_hud(&self, pan: &UIPanGestureRecognizer) {
            let Some(view) = pan.view() else { return };
            if matches!(pan.state(), UIGestureRecognizerState::Began | UIGestureRecognizerState::Changed) {
                let t = pan.translationInView(view.superview().as_deref());
                let c = view.center();
                view.setCenter(CGPoint { x: c.x + t.x, y: c.y + t.y });
                pan.setTranslation_inView(CGPoint { x: 0.0, y: 0.0 }, view.superview().as_deref());
            }
        }

        /// Tap on the `scion dev` error banner: dismiss it.
        #[unsafe(method(dismissHotError:))]
        fn dismiss_hot_error(&self, tap: &UITapGestureRecognizer) {
            if let Some(view) = tap.view() {
                view.removeFromSuperview();
            }
        }

        #[unsafe(method(inspectTap:))]
        fn inspect_tap(&self, tap: &UITapGestureRecognizer) {
            let point = tap.locationInView(tap.view().as_deref());
            self.ivars().inspect_at.set(Some(point));
        }
    }
);

impl ScionDevtoolsTarget {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(GestureIvars { toggle: Cell::new(false), inspect_at: Cell::new(None) });
        // SAFETY: `NSObject`'s `init` is valid after `set_ivars`.
        unsafe { msg_send![super(this), init] }
    }
}

struct Hud {
    view: Retained<UIView>,
    headline: Retained<UILabel>,
    budget: Retained<UILabel>,
    detail: Retained<UILabel>,
    bars: Vec<Retained<CALayer>>,
}

struct Highlight {
    margin: Retained<UIView>,
    border: Retained<UIView>,
    padding: Retained<UIView>,
    node: NodeId,
}

/// Per-app devtools state, owned by the iOS app state.
pub(crate) struct IosDevtools {
    mtm: MainThreadMarker,
    window: Retained<UIWindow>,
    target: Retained<ScionDevtoolsTarget>,
    hud: Option<Hud>,
    catcher: Option<Retained<UIView>>,
    highlight: Option<Highlight>,
    last_tick_s: f64,
    last_hud_s: f64,
    rss: u64,
    ticks: u32,
    /// `scion dev` build / trap banner.
    #[cfg(scion_hot)]
    banner: Option<Retained<UIView>>,
}

fn label(mtm: MainThreadMarker, size: CGFloat, frame: CGRect) -> Retained<UILabel> {
    let label = UILabel::initWithFrame(mtm.alloc(), frame);
    // SAFETY: plain UILabel property setters on the main thread.
    unsafe {
        label.setFont(Some(&UIFont::monospacedSystemFontOfSize_weight(size, 0.23)));
        label.setTextColor(Some(&UIColor::whiteColor()));
    }
    label
}

fn bordered(mtm: MainThreadMarker, rgba: u32, fill_alpha: u32) -> Retained<UIView> {
    let view = UIView::initWithFrame(mtm.alloc(), CGRect::ZERO);
    view.setUserInteractionEnabled(false);
    view.setBackgroundColor(Some(&uicolor_from_rgba((rgba & !0xFF) | fill_alpha)));
    let layer = view.layer();
    layer.setBorderWidth(1.5);
    // SAFETY: the color outlives the `CGColor` borrow.
    layer.setBorderColor(Some(&*unsafe { uicolor_from_rgba(rgba).CGColor() }));
    view
}

impl IosDevtools {
    /// Installs the three-finger toggle on `window` and starts the `DevTools` server.
    pub(crate) fn install(window: Retained<UIWindow>, mtm: MainThreadMarker) -> Self {
        devtools::launch();
        let target = ScionDevtoolsTarget::new(mtm);
        // SAFETY: `target` implements `toggleHud:` and lives as long as this struct.
        let three = unsafe {
            UITapGestureRecognizer::initWithTarget_action(mtm.alloc(), Some(target.as_ref()), Some(sel!(toggleHud:)))
        };
        three.setNumberOfTouchesRequired(3);
        three.setCancelsTouchesInView(false);
        window.addGestureRecognizer(&three);
        Self {
            mtm,
            window,
            target,
            hud: None,
            catcher: None,
            highlight: None,
            last_tick_s: 0.0,
            last_hud_s: 0.0,
            rss: 0,
            ticks: 0,
            #[cfg(scion_hot)]
            banner: None,
        }
    }

    /// Shows `diag` in a dismissible banner at the top of the window (replacing any previous one).
    /// The app underneath keeps running; tap the banner to dismiss it, and the next clean reload
    /// removes it.
    #[cfg(scion_hot)]
    pub(crate) fn show_hot_error(&mut self, diag: &scion_core::hot::protocol::HotDiagnostic) {
        self.hide_hot_error();
        let mtm = self.mtm;
        let bounds = self.window.bounds();
        let top = self.window.safeAreaInsets().top + 6.0;
        let width = (bounds.size.width - 24.0).max(120.0);
        let mut text = format!("\u{26A0}\u{FE0E} {}", diag.kind.label());
        if !diag.location().is_empty() {
            text.push_str(&format!("  {}", diag.location()));
        }
        let message: String = diag.message.chars().take(600).collect();
        text.push('\n');
        text.push_str(&message);
        text.push_str("\n(tap to dismiss)");
        let label = label(mtm, 12.0, CGRect::new(CGPoint::new(12.0, 10.0), CGSize::new(width - 24.0, 0.0)));
        label.setNumberOfLines(0);
        label.setText(Some(&NSString::from_str(&text)));
        let fitted = label.sizeThatFits(CGSize::new(width - 24.0, 400.0));
        label.setFrame(CGRect::new(CGPoint::new(12.0, 10.0), CGSize::new(width - 24.0, fitted.height.min(400.0))));
        let banner = UIView::initWithFrame(mtm.alloc(), CGRect::new(CGPoint::new(12.0, top), CGSize::new(width, fitted.height.min(400.0) + 20.0)));
        banner.setBackgroundColor(Some(&uicolor_from_rgba(0xB3_26_1E_F2)));
        let layer = banner.layer();
        layer.setCornerRadius(14.0);
        // SAFETY: a static CoreAnimation string constant.
        layer.setCornerCurve(unsafe { kCACornerCurveContinuous });
        banner.addSubview(&label);
        // SAFETY: `self.target` implements `dismissHotError:` and outlives the banner.
        let tap = unsafe {
            UITapGestureRecognizer::initWithTarget_action(mtm.alloc(), Some(self.target.as_ref()), Some(sel!(dismissHotError:)))
        };
        banner.addGestureRecognizer(&tap);
        banner.setAccessibilityLabel(Some(&NSString::from_str(&text)), mtm);
        self.window.addSubview(&banner);
        self.banner = Some(banner);
    }

    /// Removes the `scion dev` error banner, if shown.
    #[cfg(scion_hot)]
    pub(crate) fn hide_hot_error(&mut self) {
        if let Some(banner) = self.banner.take() {
            banner.removeFromSuperview();
        }
    }

    /// Shake gesture from the root view controller.
    pub(crate) fn shake(&self) {
        devtools::toggle_overlay();
    }

    /// Closes the frame for this vsync (`timestamp` / `target` from `CADisplayLink`).
    pub(crate) fn on_vsync(&mut self, timestamp_s: f64, target_s: f64) {
        let budget_us = ((target_s - timestamp_s).max(0.0) * 1e6).round() as u32;
        let dt_us = if self.last_tick_s > 0.0 { ((timestamp_s - self.last_tick_s).max(0.0) * 1e6).round() as u32 } else { 0 };
        self.last_tick_s = timestamp_s;
        // `task_info` is cheap, but twice a second is plenty for a RAM readout.
        if self.ticks.is_multiple_of(30) {
            self.rss = phys_footprint_bytes();
        }
        self.ticks = self.ticks.wrapping_add(1);
        devtools::commit_vsync((timestamp_s * 1e6) as u64, budget_us, dt_us, self.rss);
    }

    /// After the frame: answers `DevTools` commands, handles gestures, refreshes the HUD,
    /// inspect catcher and highlight.
    pub(crate) fn after_vsync(&mut self, runtime: &Runtime, mounter: &IosMounter, now_s: f64) {
        devtools::pump(runtime, &|id| mounter.native_class(id));
        let ivars = self.target.ivars();
        if ivars.toggle.replace(false) {
            devtools::toggle_overlay();
        }
        if let Some(point) = ivars.inspect_at.take() {
            self.inspect_at(runtime, mounter, point);
        }
        self.sync_hud(now_s);
        self.sync_inspect(runtime, mounter);
    }

    fn sync_hud(&mut self, now_s: f64) {
        if !devtools::overlay_visible() {
            if let Some(hud) = self.hud.take() {
                hud.view.removeFromSuperview();
            }
            return;
        }
        if self.hud.is_none() {
            self.hud = Some(self.build_hud());
            self.last_hud_s = 0.0;
        }
        if now_s - self.last_hud_s < HUD_REFRESH_S {
            return;
        }
        self.last_hud_s = now_s;
        let Some(hud) = &self.hud else { return };
        let recent = FRAMES.recent(BARS);
        let stats = FrameStats::from_samples(&FRAMES.recent(120));
        // Live FPS against the panel's ceiling ("120 / 120 Hz", "60 / 120 Hz" when the system
        // throttles), and the budget of the rate the frames actually ran at.
        let caps = scion_core::display::caps();
        hud.headline.setText(Some(&NSString::from_str(&format!(
            "{:.0} / {:.0} Hz  {} drop  {:.0}MB",
            stats.fps,
            caps.max_hz,
            stats.dropped,
            stats.rss_bytes as f64 / 1_048_576.0
        ))));
        let active = if stats.active_hz > 0 { f32::from(stats.active_hz) } else { caps.max_hz };
        hud.budget.setText(Some(&NSString::from_str(&format!(
            "budget {:.2}ms  jank >{:.2}ms{}",
            f64::from(scion_core::display::budget_us(active)) / 1000.0,
            f64::from(scion_core::display::jank_threshold_us(active)) / 1000.0,
            if caps.low_power { "  LPM" } else { "" }
        ))));
        let detail = if stats.busy_frames == 0 {
            "Rust+Taffy idle  Mount idle".to_string()
        } else {
            format!("Rust+Taffy {:.0}µs  Mount {:.2}ms", stats.rust_taffy_us, stats.native_mount_ms)
        };
        hud.detail.setText(Some(&NSString::from_str(&detail)));
        let slot = SPARK_W / BARS as CGFloat;
        let offset = BARS.saturating_sub(recent.len());
        for (i, bar) in hud.bars.iter().enumerate() {
            let Some(sample) = i.checked_sub(offset).and_then(|j| recent.get(j)) else {
                bar.setHidden(true);
                continue;
            };
            let budget = f64::from(sample.budget_us.max(1));
            // Full height at twice the budget.
            let h = ((sample.frame_ms() * 1000.0 / (budget * 2.0)).clamp(0.08, 1.0) * SPARK_H) as CGFloat;
            bar.setHidden(false);
            bar.setFrame(CGRect::new(CGPoint::new(i as CGFloat * slot, SPARK_H - h), CGSize::new((slot - 1.0).max(1.0), h)));
            // SAFETY: the color outlives the `CGColor` borrow.
            bar.setBackgroundColor(Some(&*unsafe { uicolor_from_rgba(FrameHealth::of(sample).rgba()).CGColor() }));
        }
        self.window.bringSubviewToFront(&hud.view);
    }

    fn build_hud(&self) -> Hud {
        let mtm = self.mtm;
        let top = self.window.safeAreaInsets().top;
        let view = UIView::initWithFrame(mtm.alloc(), CGRect::new(CGPoint::new(12.0, top + 6.0), HUD_SIZE));
        view.setBackgroundColor(Some(&uicolor_from_rgba(0x0B0B_0FD0)));
        let layer = view.layer();
        layer.setCornerRadius(16.0);
        // SAFETY: reading a static CoreAnimation constant.
        layer.setCornerCurve(unsafe { kCACornerCurveContinuous });
        view.setAccessibilityLabel(Some(&NSString::from_str("Scion performance overlay")), mtm);
        let headline = label(mtm, 12.0, CGRect::new(CGPoint::new(10.0, 6.0), CGSize::new(212.0, 15.0)));
        let budget = label(mtm, 10.0, CGRect::new(CGPoint::new(10.0, 51.0), CGSize::new(212.0, 13.0)));
        let detail = label(mtm, 10.0, CGRect::new(CGPoint::new(10.0, 66.0), CGSize::new(212.0, 13.0)));
        let spark = UIView::initWithFrame(mtm.alloc(), CGRect::new(CGPoint::new(10.0, 25.0), CGSize::new(SPARK_W, SPARK_H)));
        spark.setUserInteractionEnabled(false);
        let bars: Vec<Retained<CALayer>> = (0..BARS)
            .map(|_| {
                let bar = CALayer::new();
                bar.setHidden(true);
                spark.layer().addSublayer(&bar);
                bar
            })
            .collect();
        view.addSubview(&headline);
        view.addSubview(&spark);
        view.addSubview(&budget);
        view.addSubview(&detail);
        // SAFETY: `self.target` implements `dragHud:` and outlives the HUD.
        let pan = unsafe {
            UIPanGestureRecognizer::initWithTarget_action(mtm.alloc(), Some(self.target.as_ref()), Some(sel!(dragHud:)))
        };
        view.addGestureRecognizer(&pan);
        self.window.addSubview(&view);
        Hud { view, headline, budget, detail, bars }
    }

    fn sync_inspect(&mut self, runtime: &Runtime, mounter: &IosMounter) {
        let on = devtools::inspect_mode();
        match (on, &self.catcher) {
            (true, None) => {
                let catcher = UIView::initWithFrame(self.mtm.alloc(), self.window.bounds());
                catcher.setBackgroundColor(Some(&uicolor_from_rgba(0x0A84_FF14)));
                // SAFETY: `self.target` implements `inspectTap:` and outlives the catcher.
                let tap = unsafe {
                    UITapGestureRecognizer::initWithTarget_action(self.mtm.alloc(), Some(self.target.as_ref()), Some(sel!(inspectTap:)))
                };
                catcher.addGestureRecognizer(&tap);
                self.window.addSubview(&catcher);
                self.catcher = Some(catcher);
            }
            (false, Some(_)) => {
                if let Some(c) = self.catcher.take() {
                    c.removeFromSuperview();
                }
            }
            _ => {}
        }
        let selected = devtools::selected_node().filter(|_| on || self.highlight.is_some());
        match selected {
            Some(node) if on => self.highlight(runtime, mounter, node),
            _ => {
                if let Some(h) = self.highlight.take() {
                    h.margin.removeFromSuperview();
                    h.border.removeFromSuperview();
                    h.padding.removeFromSuperview();
                }
            }
        }
        if let Some(hud) = &self.hud {
            self.window.bringSubviewToFront(&hud.view);
        }
    }

    fn inspect_at(&mut self, runtime: &Runtime, mounter: &IosMounter, point: CGPoint) {
        let catcher = self.catcher.clone();
        if let Some(c) = &catcher {
            c.setHidden(true);
        }
        let hit = self.window.hitTest_withEvent(point, None);
        if let Some(c) = &catcher {
            c.setHidden(false);
        }
        if let Some(node) = hit.as_deref().and_then(|v| mounter.node_for_view(v)) {
            devtools::select_node(runtime, node, &mounter.native_class(node));
        }
    }

    fn highlight(&mut self, runtime: &Runtime, mounter: &IosMounter, node: NodeId) {
        let Some(view) = mounter.view_for(node) else { return };
        let rect = view.convertRect_toView(view.bounds(), Some(&self.window));
        let (pad, margin) = runtime
            .get_node(node)
            .map(|n| (n.layout.padding, n.layout.margin))
            .unwrap_or_default();
        if self.highlight.as_ref().is_none_or(|h| h.node != node) {
            if let Some(h) = self.highlight.take() {
                h.margin.removeFromSuperview();
                h.border.removeFromSuperview();
                h.padding.removeFromSuperview();
            }
            let h = Highlight {
                margin: bordered(self.mtm, 0xFF9F_0AFF, 0x18),
                border: bordered(self.mtm, 0x0A84_FFFF, 0x20),
                padding: bordered(self.mtm, 0x34C7_59FF, 0x22),
                node,
            };
            self.window.addSubview(&h.margin);
            self.window.addSubview(&h.border);
            self.window.addSubview(&h.padding);
            self.highlight = Some(h);
        }
        let Some(h) = &self.highlight else { return };
        let inset = |r: CGRect, top: f32, right: f32, bottom: f32, left: f32| {
            CGRect::new(
                CGPoint::new(r.origin.x + CGFloat::from(left), r.origin.y + CGFloat::from(top)),
                CGSize::new(
                    (r.size.width - CGFloat::from(left + right)).max(0.0),
                    (r.size.height - CGFloat::from(top + bottom)).max(0.0),
                ),
            )
        };
        h.border.setFrame(rect);
        h.padding.setFrame(inset(rect, pad.top, pad.right, pad.bottom, pad.left));
        h.margin.setFrame(inset(rect, -margin.top, -margin.right, -margin.bottom, -margin.left));
    }
}
