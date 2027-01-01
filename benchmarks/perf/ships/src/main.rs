//! Many rows as an app ships them, step by step, for `../count_rows.py`: it counts the instructions of this process from outside.
//!
//! Before and after each step a line is written and one is waited for. The counter is a call that needs unsafe code, and there is none
//! here. What the waiting costs is some thousand instructions, and the smallest step that is held to a limit has millions.
//!
//!     scion-perf-ships <keyed|plain> <rows>

use std::cell::RefCell;
use std::io::{self, Write};
use std::rc::Rc;

use scion_android::AndroidFramePacker;
use scion_android::pack::flush_frame_batch_with_motion;
use scion_core::{ContainerKind, MotionEngine, Runtime, Signal, Viewport};
use scion_layout::{GlyphRunCache, LayoutEngine, MockTextMeasurer};
use scion_ui::prelude::*;

/// How often each step is done. The script takes the lowest count.
const TIMES: usize = 5;
/// Something is typed into so many rows, whatever their number is.
const TYPED: usize = 1_000;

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
        "keyed" => {
            cx.scroll_view(ScrollAxis::Vertical, |cx| {
                cx.keyed(ContainerKind::VStack, move || (0..rows).collect(), move |cx, _: &u32| {
                    let note = cx.use_state(String::new());
                    out.borrow_mut().push(note);
                    cx.text_input(note)
                });
            });
        }
        _ => {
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
    });
    made.take()
}

/// Tells the script that `name` begins or is over, and waits until it has looked at the counter.
fn wait(name: &str) -> io::Result<()> {
    println!("{name}");
    io::stdout().flush()?;
    match io::stdin().read_line(&mut String::new())? {
        0 => Err(io::Error::other("nobody counts")),
        _ => Ok(()),
    }
}

/// `run`, with the script told of its beginning and its end.
fn step<R>(name: &str, run: impl FnOnce() -> R) -> io::Result<R> {
    wait(name)?;
    let result = run();
    wait(name)?;
    Ok(result)
}

/// Every error ends the program with another code than 0, and the script then has no result.
fn main() -> io::Result<()> {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let (shape, rows) = match words.as_slice() {
        [shape, rows] if matches!(shape.as_str(), "keyed" | "plain") => (shape, rows.parse::<u32>().map_err(io::Error::other)?),
        _ => return Err(io::Error::other("usage: scion-perf-ships <keyed|plain> <rows>")),
    };
    let light = Viewport { width: 402.0, height: 874.0, scale_factor: 3.0, ..Viewport::default() };
    for _ in 0..TIMES {
        let mut rt = Runtime::with_viewport(light);
        let mut host = Host {
            layout: LayoutEngine::new(),
            glyphs: GlyphRunCache::default(),
            packer: AndroidFramePacker::new(),
            engine: MotionEngine::new(),
        };
        let notes = step("building", || build(&mut rt, shape, rows))?;
        step("first frame", || host.frame(&mut rt))?;
        for (row, note) in notes.iter().enumerate().take(TYPED) {
            note.set(format!("typed {row}"));
        }
        host.frame(&mut rt);
        let left = step("leaving", || rt.snapshot_state(|_| None))?;
        if left.to_bytes().is_empty() {
            return Err(io::Error::other("nothing was written down"));
        }
        rt.set_viewport(Viewport { dark_mode: true, ..light });
        let (next, kept) = step("going dark", || {
            let mut next = rt.successor();
            let notes = build(&mut next, shape, rows);
            (next, notes)
        })?;
        // One that lost what was typed would be quick for the wrong reason.
        let lost = kept.iter().enumerate().take(TYPED).find(|(row, note)| note.get_untracked() != format!("typed {row}"));
        if lost.is_some() || kept.len() != notes.len() {
            return Err(io::Error::other("what was typed is not there after it"));
        }
        drop(next);
    }
    Ok(())
}
