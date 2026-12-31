//! What one update of each workload asks for, in units that no machine changes: texts the platform has to measure, and bytes
//! for Android's wire. The thread's CPU time stands beside them and belongs to the machine it ran on. Point the crate's `path`
//! dependencies at another checkout to count there. What comes from the heap is counted in
//! `crates/scion-android/tests/work_budgets.rs`, because a counting allocator needs `unsafe` (SCION006).
//!
//!     cargo run --release --example work [workload...]
//!
//! Texts are measured by the mock behind the cache that both hosts keep, so `measured` is how often Android would cross JNI and
//! iOS would lay out text.

#[cfg(any(target_os = "ios", target_os = "android"))]
fn main() {}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
fn main() {
    let named: Vec<String> = std::env::args().skip(1).collect();
    let wanted = |name: &str| named.is_empty() || named.iter().any(|n| n == name);
    println!("{:<22} {:>9} {:>9} {:>9} {:>9}", "per step (mean)", "measured", "wire", "cpu p50", "cpu p95");
    for name in ["idle", "list_scroll", "image_grid", "navigation", "scroll_motion_state", "state_fanout", "charts"] {
        if wanted(name) {
            on_host::workload(name);
        }
    }
    if wanted("layout_transitions") {
        for views in [48, 192, 768] {
            on_host::layout_transitions(views, 0);
        }
        // With something in them, whose shape is kept.
        for views in [48, 192, 768] {
            on_host::layout_transitions(views, 2);
        }
    }
    if wanted("rows") {
        for deep in [1, 3] {
            for never in [true, false] {
                on_host::rows(100, deep, never);
            }
        }
    }
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
mod on_host {
    use scion_android::pack::flush_frame_batch_with_motion;
    use scion_android::{AndroidFramePacker, StringInterner};
    use scion_core::{
        Dimension, EventKind, EventPayload, Insets, MotionClock, MotionEngine, MotionHost, MotionRequest, MutationOp, Runtime,
        SpringConfig, UiContext, Viewport, WidgetKind, node_id_from_i32_pair,
    };
    use scion_layout::motion::MotionKind;
    use scion_layout::{GlyphRunCache, LayoutEngine, MockTextMeasurer, TextMeasurer, TextTraits};
    use scion_perf::record::thread_cpu_ns;
    use scion_perf::workloads::Workload;

    /// The mock, counting what gets past the cache.
    #[derive(Default)]
    struct Platform(u64);

    impl TextMeasurer for Platform {
        fn measure(&mut self, text: &str, size: f32, weight: u16, max: Option<f32>) -> (f32, f32) {
            self.0 += 1;
            MockTextMeasurer::new().measure(text, size, weight, max)
        }
        fn measure_with_traits(&mut self, text: &str, size: f32, weight: u16, traits: TextTraits, max: Option<f32>) -> (f32, f32) {
            self.0 += 1;
            MockTextMeasurer::new().measure_with_traits(text, size, weight, traits, max)
        }
    }

    const STEPS: usize = 600;

    #[derive(Default)]
    struct Totals {
        measured: u64,
        wire: u64,
        cpu_ns: Vec<u64>,
    }

    impl Totals {
        fn print(mut self, name: &str) {
            self.cpu_ns.sort_unstable();
            let steps = self.cpu_ns.len();
            let mean = |total: u64| total as f64 / steps as f64;
            let us = |q: f64| self.cpu_ns[((steps - 1) as f64 * q) as usize] as f64 / 1e3;
            println!(
                "{name:<22} {:>9.2} {:>9.0} {:>9.1} {:>9.1}",
                mean(self.measured), mean(self.wire), us(0.5), us(0.95)
            );
        }
    }

    /// The Rust half of [`STEPS`] frames of a workload on Android, after its mount.
    pub fn workload(name: &str) {
        scion_core::native::declare(&scion_android::native::declared());
        scion_layout::motion::set_played(true);
        let workload = Workload::parse(name).expect("a workload of this crate");
        let fresh = || {
            let mut rt = Runtime::with_viewport(Viewport { width: 402.0, height: 874.0, scale_factor: 3.0, ..Viewport::default() });
            workload.mount(&mut rt, scion_perf::spec::Arm::Custom);
            rt
        };
        let (mut layout, mut platform, mut glyphs) = (LayoutEngine::new(), Platform::default(), GlyphRunCache::default());
        let (mut packer, mut strings, mut wire) = (AndroidFramePacker::new(), StringInterner::new(), Vec::new());
        let (mut engine, mut clock) = (MotionEngine::new(), MotionClock::new());
        let mut time = scion_core::display::FrameClock::new();
        let _ = time.advance(0);
        let _ = scion_perf::workloads::photos();
        let mut rt = fresh();
        let mut totals = Totals::default();
        for step in 0..=STEPS {
            let (measured, start) = (platform.0, thread_cpu_ns());
            if scion_layout::lifecycle::take_rebuild_request() {
                let mut next = fresh();
                if next.adopt_mounted_from(&rt) {
                    scion_layout::motion::retain_restyles();
                } else {
                    layout = LayoutEngine::new();
                }
                rt = next;
            }
            rt.advance_clock(time.advance((step as f64 / 60.0 * 1e9) as u64));
            for command in scion_layout::motion::drain() {
                let MotionKind::ScrollTo { y, .. } = command.kind else {
                    scion_layout::motion::enqueue(command);
                    continue;
                };
                if let Some(&handler) = rt.get_node(command.node).and_then(|n| n.event_handlers.get(&EventKind::Scroll)) {
                    rt.dispatch_event(handler, EventPayload::Scroll { x: 0.0, y });
                }
            }
            wire.clear();
            let batch = flush_frame_batch_with_motion(
                &mut rt, &mut layout, &mut glyphs.wrap(&mut platform), &mut scion_android::EventQueue::default(), &mut packer, Some(&mut engine),
            );
            for id in packer.take_destroyed() {
                engine.stop_node(id);
            }
            if !batch.is_empty() {
                let ids = strings.encode_batch(&batch);
                scion_android::wire::encode_frame(&batch, &ids, &mut wire);
            }
            for request in scion_core::drain_requests() {
                match request {
                    MotionRequest::Play(play) => engine.play(play),
                    MotionRequest::Cancel(id) => engine.cancel(id),
                    MotionRequest::Finish(id) => engine.finish(id),
                    _ => {}
                }
            }
            if engine.is_idle() {
                clock.reset();
            } else {
                let dt = clock.tick(step as f64 / 60.0);
                let _ = engine.step(dt);
            }
            let _ = rt.end_plays(engine.take_ended());
            // The first one mounts the screen.
            if step > 0 {
                totals.cpu_ns.push(thread_cpu_ns() - start);
                totals.measured += platform.0 - measured;
                totals.wire += wire.len() as u64;
            }
            let _ = scion_core::devtools::commit_vsync(0, 0, 0, 0);
        }
        totals.print(name);
    }

    /// A grid of `views` that is sorted again while the last sorting still plays, with so many `texts` in each view. First the
    /// frames that start it, then those in between, then the one in which all of it goes away on its way.
    pub fn layout_transitions(views: i32, texts: i32) {
        let nodes = || (1..=views).map(|n| node_id_from_i32_pair(0, n));
        let text = move |view: i32, text: i32| node_id_from_i32_pair(0, views + (view - 1) * texts + text + 1);
        let mut host = MotionHost::new();
        for node in nodes() {
            scion_core::request_motion(MotionRequest::LayoutTransition { node, spring: SpringConfig::snappy() });
        }
        let mut mounted: Vec<MutationOp> = nodes().map(|id| MutationOp::CreateView { id, kind: WidgetKind::View }).collect();
        for (view, parent) in (1..=views).zip(nodes()) {
            for index in 0..texts {
                let child = text(view, index);
                mounted.push(MutationOp::CreateView { id: child, kind: WidgetKind::Text });
                mounted.push(MutationOp::AttachChild { parent, child, index: index as usize });
                mounted.push(MutationOp::SetFrame { id: child, x: 4.0, y: view as f32 * 20.0, width: 40.0, height: 9.0, transition: None });
            }
        }
        let _ = host.observe(&mut mounted);
        let place = |shift: f32| -> Vec<MutationOp> {
            let frame = |(i, id)| MutationOp::SetFrame { id, x: shift, y: i as f32 * 20.0 + shift, width: 100.0 + shift, height: 18.0, transition: None };
            nodes().enumerate().map(frame).collect()
        };
        host.drain_requests();
        let _ = host.observe(&mut place(0.0));
        let (mut totals, mut between, mut wire) = (Totals::default(), Totals::default(), Vec::new());
        for step in 1..=200 {
            if step % 5 == 0 {
                let mut ops = place((step / 5 % 2) as f32 * 60.0);
                let start = thread_cpu_ns();
                let _ = host.observe(&mut ops);
                totals.cpu_ns.push(thread_cpu_ns() - start);
            }
            let start = thread_cpu_ns();
            let _ = host.step(f64::from(step) / 60.0, &mut wire);
            between.cpu_ns.push(thread_cpu_ns() - start);
        }
        let mut gone: Vec<MutationOp> = nodes().map(|id| MutationOp::DestroyView { id }).collect();
        gone.extend((1..=views).flat_map(|view| (0..texts).map(move |index| MutationOp::DestroyView { id: text(view, index) })));
        let start = thread_cpu_ns();
        let _ = host.observe(&mut gone);
        let gone = Totals { cpu_ns: vec![thread_cpu_ns() - start], ..Totals::default() };
        let of = if texts > 0 { format!("{views}, {texts} texts") } else { views.to_string() };
        totals.print(&format!("grow {of}"));
        between.print("  a frame of it");
        gone.print("  all of it goes");
    }

    /// `count` rows of a text and a button whose words do not fit beside each other, each in `deep` rows in all: laid out for the
    /// first time, with another label above them, and with the keyboard up. `never`: they may not give way.
    pub fn rows(count: usize, deep: usize, never: bool) {
        fn nest(cx: &mut UiContext<'_>, deep: usize, never: bool) {
            let row = cx
                .hstack(|cx| {
                    if deep > 1 {
                        cx.vstack(|cx| nest(cx, deep - 1, never)).flex_grow(1.0).min_width(Dimension::Px(0.0));
                    } else {
                        cx.text("Tomatoes Cucumbers").font_size(20.0).flex_grow(1.0).min_width(Dimension::Px(0.0));
                    }
                    cx.button("Remove").font_size(20.0).padding(Insets::symmetric(5.0, 10.0));
                })
                .width(Dimension::Percent(100.0));
            if never {
                let _ = row.flex_wrap(false);
            }
        }
        let mut totals = [Totals::default(), Totals::default(), Totals::default()];
        for _ in 0..20 {
            let mut rt = Runtime::with_viewport(Viewport { width: 200.0, height: 800.0, ..Viewport::default() });
            let tick = rt.create_signal(0);
            rt.build(|cx| {
                cx.vstack(|cx| {
                    cx.reactive_text(move || format!("tick {}", tick.get()));
                    (0..count).for_each(|_| nest(cx, deep, never));
                })
                .width(Dimension::Percent(100.0));
            });
            let (mut layout, mut platform) = (LayoutEngine::new(), Platform::default());
            for (step, totals) in totals.iter_mut().enumerate() {
                match step {
                    0 => {}
                    1 => tick.set(1),
                    _ => rt.set_viewport(Viewport { keyboard_height: 300.0, ..rt.viewport() }),
                }
                let _ = rt.flush_mutations();
                let (measured, start) = (platform.0, thread_cpu_ns());
                let _ = layout.compute(&mut rt, &mut platform);
                totals.cpu_ns.push(thread_cpu_ns() - start);
                totals.measured += platform.0 - measured;
            }
        }
        let [first, label, keyboard] = totals;
        first.print(&format!("{count} rows, {deep} deep{}", if never { ", fixed" } else { "" }));
        label.print("  a label changes");
        keyboard.print("  the keyboard comes");
    }
}
