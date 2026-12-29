//! Semantic tags end to end, as far as a desktop goes: real components build a tree, their tags are
//! read back off the packed frame, and the runner's own `ScionChrome` decides what they mean on a
//! JVM. That the mounter then does it to a view is wired in `runner_contract_tests.rs` and seen on a
//! device.

use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;

use scion_android::pack::StringInterner;
use scion_android::wire::{decode_frame, encode_frame};
use scion_android::{
    AndroidFramePacker, EventQueue, HOST_TAGS, OP_CREATE_VIEW, OP_SET_TAG, PackError, PackedBatch, flush_frame_batch,
    unpack_batch, unpack_tags,
};
use scion_core::{MutationOp, NodeId, Runtime, UiContext, Viewport, node_id_to_i32_pair};
use scion_layout::{LayoutEngine, MockTextMeasurer};
use scion_ui::kit::accordion::accordion;
use scion_ui::prelude::*;
use scion_ui::theme::contrast_ratio;

struct App {
    rt: Runtime,
    layout: LayoutEngine,
    events: EventQueue,
    packer: AndroidFramePacker,
}

impl App {
    fn new(ui: impl FnOnce(&mut UiContext<'_>)) -> Self {
        let mut rt = Runtime::with_viewport(Viewport { width: 375.0, height: 812.0, ..Viewport::default() });
        rt.build(|cx| {
            cx.screen(ui);
        });
        Self { rt, layout: LayoutEngine::new(), events: EventQueue::new(), packer: AndroidFramePacker::new() }
    }

    fn flush(&mut self) -> PackedBatch {
        let mut measurer = MockTextMeasurer::default();
        flush_frame_batch(&mut self.rt, &mut self.layout, &mut measurer, &mut self.events, &mut self.packer)
    }
}

fn tags_of(ui: impl FnOnce(&mut UiContext<'_>)) -> Vec<String> {
    unpack_tags(&App::new(ui).flush()).expect("decodes").into_iter().map(|(_, tag)| tag).collect()
}

fn repo(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").join(path)
}

/// The three components the missing tags broke, through the same flush the device runs.
#[test]
fn the_tags_components_set_reach_the_mounter() {
    let theme = Theme::light();
    assert_eq!(
        tags_of(move |cx| {
            tab_dock(cx, &[("house", "Home"), ("person", "You")], theme, |i| i == 0, |_| {});
        }),
        ["scion:glass"]
    );
    assert_eq!(
        tags_of(move |cx| {
            let active = cx.create_signal(0);
            Carousel::new(2, 200.0, theme).mount(cx, active, |cx| {
                cx.view(|_| {});
                cx.view(|_| {});
            });
        }),
        ["scion:paged"]
    );
    assert_eq!(
        tags_of(move |cx| {
            let open = cx.create_signal(0u64);
            accordion(cx, &["One", "Two"], open, true, theme, |cx, _| {
                cx.text("Body");
            });
        }),
        ["scion:clip", "scion:clip"]
    );
    for material in [GlassBlur::Regular, GlassBlur::Clear, GlassBlur::Thin, GlassBlur::Thick] {
        let sent = tags_of(move |cx| {
            cx.view(|_| {}).glass_blur(material);
        });
        assert_eq!(sent, [material.tag()]);
    }
}

/// `reset_scroll_on` has no op of its own: it re-sends visibility, and only the tag says why.
#[test]
fn a_scroll_reset_sends_visibility_for_a_tagged_scroller() {
    let key = Rc::new(Cell::new(None));
    let out = Rc::clone(&key);
    let mut app = App::new(move |cx| {
        let tab = cx.create_signal(0u64);
        out.set(Some(tab));
        let scroll = cx.scroll_view(scion_core::ScrollAxis::Vertical, |cx| {
            cx.text("Row");
        });
        reset_scroll_on(scroll, move || tab.get());
    });
    let tags = unpack_tags(&app.flush()).expect("decodes");
    let [(scroller, tag)] = &tags[..] else { panic!("{tags:?}") };
    assert_eq!(tag, "scion:scroll-reset");
    key.get().expect("built").set(1);
    let ops = unpack_batch(&app.flush()).expect("decodes");
    assert!(
        ops.iter().any(|op| matches!(op, MutationOp::SetVisibility { id, hidden: false, .. } if id == scroller)),
        "{ops:?}"
    );
}

/// A tag decides what the view is, so it has to be there before anything is done to the view.
#[test]
fn a_tag_directly_follows_its_view() {
    let built = Rc::new(Cell::new(None));
    let out = Rc::clone(&built);
    let mut app = App::new(move |cx| {
        let fill = cx.create_signal(0xFFFF_FFFFu32);
        let dock = cx.view(|_| {}).glass().reactive(move |patch| patch.set_background_color(fill.get())).id();
        out.set(Some((dock, fill)));
    });
    let batch = app.flush();
    let (dock, fill) = built.get().expect("built");
    let (hi, lo) = node_id_to_i32_pair(dock);
    let at = batch.opcodes.windows(3).position(|w| w == [OP_CREATE_VIEW, hi, lo]).expect("created");
    assert_eq!(batch.opcodes[at + 4..at + 7], [OP_SET_TAG, hi, lo]);
    assert_eq!(batch.strings[batch.opcodes[at + 7] as usize], "scion:glass");
    // Once: a frame that restyles the view does not say it again.
    fill.set(0x1122_33FF);
    let restyled = app.flush();
    assert!(!restyled.is_empty());
    assert_eq!(unpack_tags(&restyled), Ok(vec![]));
}

/// Tags are ordinary strings of the frame: no fourth buffer, and text crosses once per process.
#[test]
fn a_repeated_tag_crosses_the_boundary_once() {
    let batch = App::new(|cx| {
        for _ in 0..3 {
            cx.view(|_| {}).glass();
        }
    })
    .flush();
    assert_eq!(batch.strings.iter().filter(|s| *s == "scion:glass").count(), 1);
    let mut interner = StringInterner::new();
    let mut carried = || {
        let ids = interner.encode_table(&batch.strings);
        let mut bytes = Vec::new();
        encode_frame(&batch, &ids, &mut bytes);
        let frame = decode_frame(&bytes).expect("decodes");
        frame.strings.iter().filter(|s| s.text.as_deref() == Some("scion:glass")).count()
    };
    assert_eq!((carried(), carried()), (1, 0));
}

#[test]
fn a_malformed_tag_record_is_refused() {
    let batch = |opcodes| PackedBatch { opcodes, ..PackedBatch::default() };
    assert_eq!(unpack_batch(&batch(vec![OP_SET_TAG, 1, 0])), Err(PackError::UnexpectedEndOfOpcodes));
    assert_eq!(unpack_batch(&batch(vec![OP_SET_TAG, 1, 0, 0])), Err(PackError::InvalidStringIndex(0)));
    assert_eq!(unpack_batch(&batch(vec![OP_SET_TAG, 1, 0, -1])), Err(PackError::InvalidStringIndex(-1)));
}

/// Names for inspection and tags that layout or the core reads do not cost the wire anything.
#[test]
fn only_tags_the_mounter_acts_on_are_sent() {
    let sent = tags_of(|cx| {
        for tag in ["search-bar", "scion:safe-bottom", "scion:grid-cols=2/3/4", "scion:route:home", "scion:glass:tinted"] {
            cx.view(|_| {}).tag(tag);
        }
    });
    assert!(sent.is_empty(), "{sent:?}");
}

/// What made glass, paging and clipping go missing: a tag taught to one mounter and not the other.
#[test]
fn every_tag_ios_honours_is_sent_or_has_a_reason_not_to_be() {
    let ios = fs::read_to_string(repo("crates/scion-ios/src/mounter.rs")).expect("the iOS mounter");
    let honoured: Vec<&str> = ios
        .lines()
        .filter_map(|line| line.strip_prefix("pub const TAG_")?.split('"').nth(1))
        .collect();
    assert!(honoured.len() >= 6, "{honoured:?}");
    // Android reports every scroll tick anyway; and it has no native sheet to host content in.
    let needless = ["scion:live-scroll", "scion:sheet"];
    for tag in honoured {
        assert!(HOST_TAGS.contains(&tag) != needless.contains(&tag), "{tag}");
    }
    let java = fs::read_to_string(repo("templates/android-runner/src/dev/scion/runner/ScionChrome.java")).unwrap();
    for tag in HOST_TAGS {
        let (base, material) = match tag.strip_prefix("scion:glass") {
            Some(material) => ("scion:glass", material),
            None => (tag, ""),
        };
        assert!(java.contains(&format!("= \"{base}\";")), "ScionChrome has no {base}");
        assert!(base == tag || java.contains(&format!("case \"{material}\":")), "ScionChrome has no {tag}");
    }
}

#[test]
fn native_view_hooks_wait_for_the_frame_that_mounts_their_view() {
    let node = Rc::new(Cell::new(NodeId::default()));
    let out = Rc::clone(&node);
    let mut app = App::new(move |cx| {
        cx.text("plain");
        out.set(cx.view(|_| {}).with_native_view(|_| {}).id());
    });
    assert_eq!(app.packer.take_hooked(), []);
    app.flush();
    assert_eq!(app.packer.take_hooked(), [node.get()]);
    app.flush();
    assert_eq!(app.packer.take_hooked(), [], "a hook runs once for each mounted view");
}

/// A JDK's tool: from `JAVA_HOME`, else one installed for this user, else whatever is on the path. The
/// same order as `wire_jvm_tests.rs`, because the system's own JDK may be the one that does not run.
fn jdk(tool: &str) -> PathBuf {
    let installed = std::env::var("HOME").ok().and_then(|home| {
        let homes = fs::read_dir(Path::new(&home).join("Library/Java/JavaVirtualMachines")).ok()?;
        homes.flatten().map(|entry| entry.path().join("Contents/Home")).max()
    });
    [std::env::var("JAVA_HOME").ok().map(PathBuf::from), installed]
        .into_iter()
        .flatten()
        .map(|home| home.join("bin").join(tool))
        .find(|path| path.is_file())
        .unwrap_or_else(|| tool.into())
}

/// Answers each question with the runner's own `ScionChrome` or `ScionDates`; `None` without a JDK.
fn ask(name: &str, questions: &[String]) -> Option<Vec<i64>> {
    // Only a missing JDK skips. One that is there and fails is a failure.
    if Command::new(jdk("javac")).arg("-version").current_dir(std::env::temp_dir()).output().is_err() {
        // A skip here makes the caller `return`, and a test that returns reports `ok`. That is a
        // check which cannot fail, so a gate must never be allowed to see it as a pass: anything
        // claiming to be a gate sets SCION_REQUIRE_JVM and gets a failure instead of a quiet skip.
        assert!(
            std::env::var_os("SCION_REQUIRE_JVM").is_none(),
            "SCION_REQUIRE_JVM is set and no JDK was found, so the runner's own Java was never run. \
             These answers come from templates/android-runner, not from Rust, and cannot be checked \
             without it. Point JAVA_HOME at a working JDK -- note that the system JDK on some \
             machines crashes with SIGBUS and a crashing JDK is a failure, not a skip."
        );
        eprintln!("skipping: no JDK (set JAVA_HOME, or SCION_REQUIRE_JVM=1 to make this a failure)");
        return None;
    }
    let work = std::env::temp_dir().join(format!("scion-chrome-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(work.join("dev/scion/runner")).unwrap();
    let harness = work.join("dev/scion/runner/Ask.java");
    fs::write(
        &harness,
        r#"package dev.scion.runner;
public final class Ask {
    public static void main(String[] lines) {
        for (String line : lines) {
            String[] q = line.split(" ");
            if (q[0].equals("fill")) {
                System.out.println(ScionChrome.glassFill(q[1], (int) Long.parseLong(q[2], 16),
                        (int) Long.parseLong(q[3], 16), q[4].equals("solid")) & 0xFFFFFFFFL);
            } else if (q[0].equals("days")) {
                System.out.println(ScionDates.days(Integer.parseInt(q[1]), Integer.parseInt(q[2]), Integer.parseInt(q[3])));
            } else if (q[0].equals("civil")) {
                int[] date = ScionDates.civil(Long.parseLong(q[1]));
                System.out.println(date[0] * 10000L + date[1] * 100 + date[2]);
            } else if (q[0].equals("noon")) {
                java.util.TimeZone.setDefault(java.util.TimeZone.getTimeZone(q[2]));
                java.util.Calendar at = java.util.Calendar.getInstance();
                at.setTimeInMillis(ScionDates.localNoon(Long.parseLong(q[1])));
                System.out.println(ScionDates.days(at.get(java.util.Calendar.YEAR),
                        at.get(java.util.Calendar.MONTH) + 1, at.get(java.util.Calendar.DAY_OF_MONTH)));
            } else {
                int[] n = new int[q.length - 1];
                for (int i = 0; i < n.length; i++) n[i] = Integer.parseInt(q[i + 1]);
                System.out.println(ScionChrome.restingOffset(n[0], n[1], n[2], n[3],
                        java.util.Arrays.copyOfRange(n, 4, n.length)));
            }
        }
    }
}
"#,
    )
    .unwrap();
    let run = |command: &mut Command| {
        // A JVM that crashes writes its log where it stands.
        let out = command.current_dir(&work).output().expect("runs");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).expect("text")
    };
    let sources = ["ScionChrome", "ScionDates"]
        .map(|class| repo(&format!("templates/android-runner/src/dev/scion/runner/{class}.java")));
    run(Command::new(jdk("javac")).args(["--release", "11", "-d"]).arg(&work).args(sources).arg(&harness));
    let answers = run(Command::new(jdk("java")).arg("-cp").arg(&work).arg("dev.scion.runner.Ask").args(questions));
    let _ = fs::remove_dir_all(&work);
    Some(answers.lines().map(|line| line.parse().expect("a number")).collect())
}

fn argb(rgba: u32) -> u32 {
    rgba.rotate_right(8)
}

/// `argb` painted over an opaque `below`, as RGBA.
fn over(argb: u32, below: u32) -> u32 {
    let alpha = (argb >> 24) as f32 / 255.0;
    let part = |shift: u32| {
        let (top, under) = ((argb >> shift & 0xFF) as f32, (below >> (shift + 8) & 0xFF) as f32);
        ((top * alpha + under * (1.0 - alpha)).round() as u32) << (shift + 8)
    };
    part(16) | part(8) | part(0) | 0xFF
}

/// The dock lets the page show through, and its quietest label can still be read: at text contrast
/// over the theme's own page, and at no less than 3:1 over the worst thing that can scroll under it.
#[test]
fn glass_is_translucent_and_readable_in_every_theme() {
    let themes: Vec<Theme> = [false, true]
        .into_iter()
        .flat_map(|dark| [Theme::for_mode(dark)].into_iter().chain(Preset::ALL.map(|preset| preset.theme(dark))))
        .collect();
    let questions: Vec<String> = themes
        .iter()
        .map(|theme| format!("fill scion:glass {:x} ff000000 clear", argb(theme.surface_elevated)))
        .collect();
    let Some(fills) = ask("themes", &questions) else { return };
    for (theme, fill) in themes.iter().zip(fills) {
        let fill = fill as u32;
        assert!((0xC0..0xFF).contains(&(fill >> 24)), "{fill:08x} is not translucent");
        for label in [theme.ink_secondary, theme.ink] {
            let at_home = contrast_ratio(label, over(fill, theme.surface));
            assert!(at_home >= 4.5, "{label:08x} on {fill:08x}: {at_home:.2}");
            for worst in [0x0000_00FF, 0xFFFF_FFFF] {
                let ratio = contrast_ratio(label, over(fill, worst));
                assert!(ratio >= 3.0, "{label:08x} on {fill:08x} over {worst:08x}: {ratio:.2}");
            }
        }
    }
}

#[test]
fn a_glass_fill_follows_its_material_its_author_and_the_users_contrast() {
    let q = |tag: &str, authored: &str, contrast: &str| format!("fill {tag} {authored} fff3edf7 {contrast}");
    let Some(fills) = ask(
        "fills",
        &[
            q("scion:glass:clear", "ffffffff", "normal"),
            q("scion:glass:thin", "ffffffff", "normal"),
            q("scion:glass", "ffffffff", "normal"),
            q("scion:glass:thick", "ffffffff", "normal"),
            q("scion:glass", "80ffffff", "normal"),
            q("scion:glass", "0", "normal"),
            q("scion:glass", "80ffffff", "solid"),
            q("scion:glass", "ff101010", "normal"),
        ],
    ) else {
        return;
    };
    let alpha: Vec<i64> = fills.iter().map(|fill| fill >> 24).collect();
    assert!(alpha[..4].is_sorted() && alpha[0] < alpha[1] && alpha[2] < alpha[3] && alpha[3] < 255, "{alpha:?}");
    assert_eq!(alpha[4], 0x80, "more transparent by its author's choice");
    assert_eq!(fills[5] & 0xFF_FFFF, 0xF3_EDF7, "no colour of its own: the platform's");
    assert_eq!(alpha[6], 0xFF, "raised contrast shows nothing through");
    assert!(fills[7] & 0xFF > 0x10, "a dark surface is lifted, since its shadow does not show");
    assert_eq!(fills[2] & 0xFF_FFFF, 0xFF_FFFF, "a light one keeps its colour");
}

/// Slides as the layout really places them, a gap apart, and paged by the runner's own arithmetic.
#[test]
fn a_carousel_rests_on_its_slides_and_not_a_gap_short_of_them() {
    let theme = Theme::light();
    let slides = Rc::new(std::cell::RefCell::new(Vec::new()));
    let out = Rc::clone(&slides);
    let batch = App::new(move |cx| {
        let active = cx.create_signal(0);
        Carousel::new(4, 200.0, theme).mount(cx, active, move |cx| {
            for _ in 0..4 {
                let slide = cx.view(|_| {}).width(scion_core::Dimension::Percent(100.0)).flex_shrink(0.0);
                out.borrow_mut().push(slide.id());
            }
        });
    })
    .flush();
    let ops = unpack_batch(&batch).expect("decodes");
    let (mut starts, mut slide) = (Vec::new(), 0.0);
    for id in slides.borrow().iter() {
        let (x, width) = ops
            .iter()
            .find_map(|op| match op {
                MutationOp::SetFrame { id: at, x, width, .. } if at == id => Some((*x, *width)),
                _ => None,
            })
            .expect("framed");
        starts.push(x as i32);
        slide = width;
    }
    let width = slide as i32;
    assert_eq!(width, 375, "a slide fills the carousel");
    assert!(starts[1] > width, "slides stand apart: {starts:?}");
    let end = starts[3];
    let list: Vec<String> = starts.iter().map(ToString::to_string).collect();
    let page = |from: i32, direction: i32| format!("page {from} {direction} {width} {end} {}", list.join(" "));
    let Some(rests) = ask(
        "pages",
        &[
            page(40, 1),
            page(starts[1] + 40, 1),
            page(starts[2] + 40, 1),
            page(end, 1),
            // Back again by a flick shorter than the gaps passed so far.
            page(end - 10, -1),
            page(starts[1] - 10, -1),
            page(0, -1),
            // Let go without a flick: the nearer slide.
            page(starts[1] - 100, 0),
            page(starts[1] + 250, 0),
        ],
    ) else {
        return;
    };
    let rests: Vec<i32> = rests.into_iter().map(|rest| rest as i32).collect();
    assert_eq!(rests, [starts[1], starts[2], end, end, starts[2], 0, 0, starts[1], starts[2]]);
}

#[test]
fn paging_without_slides_to_align_to_moves_by_whole_widths() {
    let Some(rests) = ask(
        "plain",
        &[
            // One child holding everything.
            "page 30 1 300 700 0".into(),
            "page 320 1 300 700 0".into(),
            // Two slides to a page, with a margin before the first that every page keeps.
            "page 5 1 300 640 20 176 332 488 644 800".into(),
            // Nothing to scroll, or not laid out yet.
            "page 0 1 300 0 0".into(),
            "page 0 1 0 0".into(),
        ],
    ) else {
        return;
    };
    assert_eq!(rests, [300, 600, 312, 0, 0]);
}

/// Rust sends a day as a number and the platform's pickers want an instant: they agree on the day in
/// every time zone, also where midnight is skipped or a whole date never happened.
#[test]
fn a_day_is_the_same_day_in_the_pickers_wherever_the_phone_is() {
    let zones = ["UTC", "Pacific/Apia", "America/Sao_Paulo", "Asia/Kolkata", "Pacific/Kiritimati", "America/Los_Angeles"];
    let samples = [-25_567, -1, 0, 59, 11_016, 17_839, 20_089, 47_540];
    let mut questions = vec![
        "days 1970 1 1".to_string(),
        "days 2000 2 29".into(),
        "days 1900 3 1".into(),
        "civil 0".into(),
        "civil 11016".into(),
        "civil -1".into(),
    ];
    questions.extend(zones.iter().flat_map(|zone| samples.map(|day| format!("noon {day} {zone}"))));
    let Some(answers) = ask("dates", &questions) else { return };
    assert_eq!(answers[..6], [0, 11_016, -25_508, 19_700_101, 20_000_229, 19_691_231]);
    for (i, day) in answers[6..].iter().enumerate() {
        assert_eq!(*day, samples[i % samples.len()], "{}", questions[6 + i]);
    }
}
