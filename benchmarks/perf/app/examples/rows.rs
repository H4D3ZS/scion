//! What a screen with many rows costs when it is built, when the app leaves the screen, and when the phone goes dark: the three
//! moments at which every row is looked at. The time is the CPU time of the thread, and belongs to the machine it ran on.
//!
//!     cargo run --release --example rows [keyed|typed|plain|shared|words|virtual] [rows...]
//!
//! `keyed` is one child of `cx.keyed` for each row, with a text field and its signal. `typed` is
//! the same with something typed into every row and not into the first 1,000, so that from about 2,000 rows there is more to save than
//! the 200 KiB that are kept. `plain` has the same rows in a plain column,
//! so what only `keyed` costs is the difference. `shared` is `plain` with one signal for all the fields, so what a signal for each
//! row costs is the difference. `words` has no field and no signal, only a text for each row: what fields cost is the difference to
//! `shared`. `virtual` is the list the guide asks for when there are many rows.
//!
//! | column | what runs |
//! |---|---|
//! | build | the builder |
//! | mount | the first frame: layout with the mock measurer, and Android's packing |
//! | leave | `Runtime::snapshot_state`, which a host calls when the app leaves the screen |
//! | dark | the new appearance, `Runtime::successor` and the builder again |
//! | show | `adopt_mounted_from` and the frame that sends the difference |
//!
//! No native view is made here, so a phone pays more than this.

#[cfg(any(target_os = "ios", target_os = "android"))]
fn main() {}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
fn main() {
    let named: Vec<String> = std::env::args().skip(1).collect();
    let mut sizes: Vec<u32> = named.iter().filter_map(|word| word.parse().ok()).collect();
    if sizes.is_empty() {
        sizes = vec![500, 1_000, 2_000, 4_000, 8_000];
    }
    let shapes = ["keyed", "typed", "plain", "shared", "words", "virtual"];
    let is_any = !named.iter().any(|word| shapes.contains(&word.as_str()));
    let kind = if cfg!(debug_assertions) { "debug" } else { "release" };
    println!("{:<8} {:<8} {:>6} {:>10} {:>10} {:>10} {:>10} {:>10}  ms, median of {}", kind, "shape", "rows", "build", "mount", "leave", "dark", "show", host::TIMES);
    for shape in shapes.into_iter().filter(|shape| is_any || named.iter().any(|word| word == shape)) {
        for rows in &sizes {
            host::measure(kind, shape, *rows);
        }
    }
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
mod host {
    use std::cell::RefCell;
    use std::rc::Rc;

    use scion_android::AndroidFramePacker;
    use scion_android::pack::flush_frame_batch_with_motion;
    use scion_core::{ContainerKind, MotionEngine, Runtime, ScrollAxis, Signal, Viewport};
    use scion_layout::{GlyphRunCache, LayoutEngine, MockTextMeasurer};
    use scion_perf::record::thread_cpu_ns;
    use scion_ui::prelude::VirtualList;

    pub const TIMES: usize = 5;
    const HEIGHT: f32 = 874.0;

    struct Host {
        layout: LayoutEngine,
        glyphs: GlyphRunCache,
        packer: AndroidFramePacker,
        engine: MotionEngine,
    }

    impl Host {
        fn frame(&mut self, rt: &mut Runtime) {
            let mut mock = MockTextMeasurer::new();
            let events = &mut scion_android::EventQueue::default();
            let _ = flush_frame_batch_with_motion(rt, &mut self.layout, &mut self.glyphs.wrap(&mut mock), events, &mut self.packer, Some(&mut self.engine));
        }
    }

    /// Builds the screen, and answers with the signals of its fields in order.
    fn build(rt: &mut Runtime, shape: &str, rows: u32) -> Vec<Signal<String>> {
        let made = Rc::new(RefCell::new(Vec::new()));
        let out = Rc::clone(&made);
        rt.build(|cx| match shape {
            "keyed" | "typed" => {
                cx.scroll_view(ScrollAxis::Vertical, |cx| {
                    cx.keyed(ContainerKind::VStack, move || (0..rows).collect(), move |cx, _: &u32| {
                        let note = cx.use_state(String::new());
                        out.borrow_mut().push(note);
                        cx.text_input(note)
                    });
                });
            }
            "plain" => {
                cx.scroll_view(ScrollAxis::Vertical, |cx| {
                    cx.vstack(|cx| {
                        for _ in 0..rows {
                            let note = cx.use_state(String::new());
                            out.borrow_mut().push(note);
                            cx.text_input(note);
                        }
                    });
                });
            }
            "shared" => {
                cx.scroll_view(ScrollAxis::Vertical, |cx| {
                    let note = cx.use_state(String::new());
                    out.borrow_mut().push(note);
                    cx.vstack(|cx| {
                        for _ in 0..rows {
                            cx.text_input(note);
                        }
                    });
                });
            }
            "words" => {
                cx.scroll_view(ScrollAxis::Vertical, |cx| {
                    cx.vstack(|cx| {
                        for row in 0..rows {
                            cx.text(format!("Row {row}"));
                        }
                    });
                });
            }
            _ => {
                VirtualList::builder(move || rows as usize, 64.0).viewport_height(HEIGHT).build(cx, move |cx, _| {
                    let note = cx.use_state(String::new());
                    out.borrow_mut().push(note);
                    cx.text_input(note);
                });
            }
        });
        made.take()
    }

    /// The CPU time of `run` in milliseconds, and what it returned.
    fn timed<R>(into: &mut Vec<f64>, run: impl FnOnce() -> R) -> R {
        let start = thread_cpu_ns();
        let result = run();
        into.push((thread_cpu_ns() - start) as f64 / 1e6);
        result
    }

    fn median(mut of: Vec<f64>) -> f64 {
        of.sort_by(f64::total_cmp);
        of[of.len() / 2]
    }

    pub fn measure(kind: &str, shape: &str, rows: u32) {
        let (mut built, mut mounted, mut left, mut dark, mut shown) = (vec![], vec![], vec![], vec![], vec![]);
        let (mut bytes, mut typed, mut kept) = (0, 0, 0);
        let most = if shape == "typed" { usize::MAX } else { 1_000 };
        for _ in 0..TIMES {
            let light = Viewport { width: 402.0, height: HEIGHT, scale_factor: 3.0, ..Viewport::default() };
            let mut rt = Runtime::with_viewport(light);
            let mut host = Host {
                layout: LayoutEngine::new(),
                glyphs: GlyphRunCache::default(),
                packer: AndroidFramePacker::new(),
                engine: MotionEngine::new(),
            };
            let notes = timed(&mut built, || build(&mut rt, shape, rows));
            timed(&mut mounted, || host.frame(&mut rt));
            for (row, note) in notes.iter().enumerate().take(most) {
                note.set(format!("typed {row}"));
            }
            host.frame(&mut rt);
            bytes = timed(&mut left, || rt.snapshot_state(|_| None)).to_bytes().len();
            let (mut next, notes_after) = timed(&mut dark, || {
                rt.set_viewport(Viewport { dark_mode: true, ..light });
                let mut next = rt.successor();
                let notes = build(&mut next, shape, rows);
                (next, notes)
            });
            timed(&mut shown, || {
                assert!(next.adopt_mounted_from(&rt), "the same tree, so a host keeps its views");
                host.frame(&mut next);
            });
            // A switch that lost what was typed would be quick for the wrong reason.
            typed = notes.len().min(most);
            kept = notes_after.iter().enumerate().filter(|(row, note)| note.get_untracked() == format!("typed {row}")).count();
        }
        println!(
            "{kind:<8} {shape:<8} {rows:>6} {:>10.2} {:>10.2} {:>10.2} {:>10.2} {:>10.2}  {kept} of {typed} typed values kept, {bytes} bytes",
            median(built), median(mounted), median(left), median(dark), median(shown)
        );
    }
}
