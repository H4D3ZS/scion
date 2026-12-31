//! What a frame may ask for, in units that are the same on every machine: texts the platform has to measure, bytes for the
//! wire, bytes from the heap and how often it is asked. Each budget keeps something that was once many times as much
//! (docs/evidence/framework-10/motion-performance.md).
//!
//! Here because a counting allocator needs `unsafe`, which only the platform crates may use (SCION006).

// For Android targets clippy reports this on initializers that already are `const`.
#![allow(clippy::missing_const_for_thread_local)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use scion_android::pack::flush_frame_batch_with_motion;
use scion_android::{AndroidFramePacker, EventQueue, StringInterner};
use scion_core::{
    ContainerKind, ContentMode, Dimension, EventKind, EventPayload, ImageSource, MotionEngine, NodeId, Runtime, UiContext, Viewport,
};
use scion_layout::{GlyphRunCache, LayoutEngine, MockTextMeasurer, TextMeasurer, TextTraits};
use scion_ui::virtualize::virtual_list;

/// The system allocator, counting the bytes each thread asks for.
struct Counting;

thread_local! {
    static BYTES: Cell<usize> = const { Cell::new(0) };
    static TIMES: Cell<usize> = const { Cell::new(0) };
    /// What this thread has and has not given back.
    static HELD: Cell<isize> = const { Cell::new(0) };
}

fn count(bytes: usize) {
    let _ = BYTES.try_with(|total| total.set(total.get() + bytes));
    let _ = TIMES.try_with(|total| total.set(total.get() + 1));
}

fn hold(bytes: isize) {
    let _ = HELD.try_with(|held| held.set(held.get() + bytes));
}

// SAFETY: every call is forwarded unchanged to `System`; the counter itself never allocates.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        hold(layout.size() as isize);
        // SAFETY: the caller upholds `alloc`'s contract.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        hold(-(layout.size() as isize));
        // SAFETY: `ptr` came from `System` through this allocator with the same layout.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count(new_size);
        hold(new_size as isize - layout.size() as isize);
        // SAFETY: `ptr` came from `System` through this allocator with the same layout.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// What gets past the cache of the host: on a phone each is a call into Java.
#[derive(Default)]
struct Platform(usize);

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

/// The Rust half of the Android host.
struct Host {
    rt: Runtime,
    list: NodeId,
    layout: LayoutEngine,
    glyphs: GlyphRunCache,
    platform: Platform,
    packer: AndroidFramePacker,
    strings: StringInterner,
    engine: MotionEngine,
}

/// What a frame asked for.
#[derive(Debug)]
struct Asked {
    measured: usize,
    wire: usize,
    heap: usize,
    allocations: usize,
}

const ROW: f32 = 60.0;

impl Host {
    /// A list that is recycled, with `cell` in every row.
    fn new(cell: impl Fn(&mut UiContext<'_>, scion_core::Signal<usize>) + 'static) -> Self {
        let mut rt = Runtime::with_viewport(Viewport { width: 390.0, height: 600.0, scale_factor: 3.0, ..Viewport::default() });
        let mut list = NodeId::default();
        rt.build(|cx| {
            cx.screen(|cx| list = virtual_list(cx, || 10_000, ROW, 0.0, 600.0, cell).id());
        });
        let mut host = Self {
            rt,
            list,
            layout: LayoutEngine::new(),
            glyphs: GlyphRunCache::default(),
            platform: Platform::default(),
            packer: AndroidFramePacker::new(),
            strings: StringInterner::new(),
            engine: MotionEngine::new(),
        };
        host.frame();
        host
    }

    fn frame(&mut self) -> Asked {
        let (measured, heap, allocations) = (self.platform.0, BYTES.get(), TIMES.get());
        let batch = flush_frame_batch_with_motion(
            &mut self.rt,
            &mut self.layout,
            &mut self.glyphs.wrap(&mut self.platform),
            &mut EventQueue::default(),
            &mut self.packer,
            Some(&mut self.engine),
        );
        let mut wire = Vec::new();
        if !batch.is_empty() {
            let ids = self.strings.encode_batch(&batch);
            scion_android::wire::encode_frame(&batch, &ids, &mut wire);
        }
        Asked {
            measured: self.platform.0 - measured,
            wire: wire.len(),
            heap: BYTES.get() - heap,
            allocations: TIMES.get() - allocations,
        }
    }

    /// Scrolls to `row`, so that rows beyond it are bound to cells that left.
    fn scroll_to(&mut self, row: usize) -> Asked {
        let handler = self.rt.get_node(self.list).expect("the list").event_handlers[&EventKind::Scroll];
        self.rt.dispatch_event(handler, EventPayload::Scroll { x: 0.0, y: row as f32 * ROW });
        self.frame()
    }
}

#[test]
fn a_row_that_comes_into_a_list_has_its_text_measured_once() {
    let mut host = Host::new(|cx, row| {
        cx.hstack(|cx| {
            cx.reactive_text(move || format!("Passenger {}", row.get())).flex_grow(1.0);
            cx.button("Call");
        })
        .width(Dimension::Percent(100.0));
    });
    host.scroll_to(9);
    for row in 10..40 {
        let asked = host.scroll_to(row);
        assert_eq!(asked.measured, 1, "one row came in, and its button is known: {asked:?}");
        // It was 201, of which three for each of the 37 views, whose children were copied to be compared.
        assert!(asked.allocations < 110, "{asked:?}");
    }
}

#[test]
fn a_picture_that_was_sent_is_neither_written_nor_sent_again() {
    const PICTURE: usize = 90_000;
    let pictures: Vec<Vec<u8>> = (0..4u8).map(|seed| (0..PICTURE).map(|i| (i % 251) as u8 ^ seed).collect()).collect();
    let mut host = Host::new(move |cx, row| {
        let pictures = pictures.clone();
        cx.image(ImageSource::Bytes(pictures[0].clone())).reactive(move |patch| {
            patch.set_image(ImageSource::Bytes(pictures[row.get() % pictures.len()].clone()), ContentMode::Cover);
        });
    });
    for row in 10..20 {
        host.scroll_to(row);
    }
    for row in 20..40 {
        let asked = host.scroll_to(row);
        assert!(asked.wire < 400, "its number is enough: {asked:?}");
        // The app's copy, the node's, the op's and the one that is compared. As text it was another eight.
        assert!(asked.heap < 6 * PICTURE, "{asked:?}, and a picture is {PICTURE}");
    }
}

/// The tables of the views kept the size of the largest screen there ever was, with over three kilobytes a view: Finance held 6.6 MB
/// for it after a look at everything, and 1.8 MB as it started.
#[test]
fn a_large_screen_that_was_left_is_given_back() {
    let mut host = Host::new(|_, _| {});
    let mut rt = Runtime::with_viewport(host.rt.viewport());
    let shown = rt.create_signal(false);
    rt.build(|cx| {
        cx.screen(|cx| {
            cx.keyed(
                ContainerKind::VStack,
                move || (0..if shown.get() { 2_000 } else { 5 }).collect::<Vec<u32>>(),
                |cx, _| cx.view(|_| {}).height(Dimension::Px(1.0)),
            );
        });
    });
    host.rt = rt;
    (host.layout, host.packer, host.engine) = (LayoutEngine::new(), AndroidFramePacker::new(), MotionEngine::new());
    host.frame();
    let small = HELD.get();
    shown.set(true);
    host.frame();
    let most = HELD.get() - small;
    shown.set(false);
    host.frame();
    let left = HELD.get() - small;
    host.layout.give_back();
    let after = HELD.get() - small;
    println!("2,000 views: {most} bytes, {left} once they are gone, {after} in the background");
    // The table of the layout library and the smaller ones keep their places, and the layout gives its own back when it is told.
    assert!(left * 10 < most * 7, "{most} and then {left}");
    assert!(after * 10 < most * 3, "{most} and then {after}");
    assert!(host.frame().wire == 0, "it is laid out once more, and nothing is anywhere else");
}
