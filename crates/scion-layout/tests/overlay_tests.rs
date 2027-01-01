//! An overlay covers the view it is shown in. Where it was called decides nothing about its size, its place, or the room in it.

use scion_core::{Dimension, Frame, Insets, NodeId, Runtime, UiContext, Viewport, native};
use scion_layout::{LayoutEngine, MockTextMeasurer, SAFE_BOTTOM_TAG, SAFE_TOP_IF_IMMERSIVE_TAG};

/// In what the overlay is called.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Called {
    TheRoot,
    /// In a screen that keeps clear of the bars of the system, and runs behind a bar of the app.
    ScreenBehindABar,
    /// In a padded row that wraps, further down on the page.
    RowThatWraps,
}

/// The frames of the overlay and of all that is in it, and the one of the text that stands beside the call.
fn frames(called: Called, is_there: bool) -> (Vec<Frame>, Frame) {
    let mut rt = Runtime::with_viewport(Viewport {
        width: 400.0,
        height: 800.0,
        scale_factor: 2.0,
        safe_insets: Insets { top: 50.0, bottom: 34.0, left: 0.0, right: 0.0 },
        ..Viewport::default()
    });
    let (mut inside, mut beside) = (Vec::new(), NodeId::default());
    rt.build(|cx| {
        let open = cx.use_state(true);
        let inside = &mut inside;
        let mut call = |cx: &mut UiContext<'_>| {
            if is_there {
                let all = &mut *inside;
                let id = cx.overlay(open, true, |cx| {
                    all.push(cx.view(|_| {}).tag(SAFE_TOP_IF_IMMERSIVE_TAG).id());
                    let row = cx.hstack(|cx| {
                        all.push(cx.text("Extraordinarily long words").id());
                        all.push(cx.text("incomprehensibilities beside them, and some more that does not fit").id());
                    });
                    let row = row.width(150.0).id();
                    all.push(row);
                    all.push(cx.view(|_| {}).tag(SAFE_BOTTOM_TAG).id());
                })
                .id();
                inside.push(id);
            }
        };
        let root = cx.zstack(|cx| {
            let page = cx.view(|cx| {
                let screen = cx.screen(|cx| {
                    cx.view(|_| {}).height(120.0);
                    let row = cx.hstack(|cx| {
                        beside = cx.text("beside").id();
                        if called == Called::RowThatWraps {
                            call(cx);
                        }
                    });
                    row.wrap().padding(Insets::symmetric(20.0, 20.0));
                    if called == Called::ScreenBehindABar {
                        call(cx);
                    }
                });
                screen.flex_grow(1.0);
            });
            page.tag("scion:under-bar=52").width(Dimension::Percent(100.0)).height(Dimension::Percent(100.0));
            cx.view(|_| {}).height(86.0);
            if called == Called::TheRoot {
                call(cx);
            }
        });
        root.width(Dimension::Percent(100.0)).height(Dimension::Percent(100.0));
    });
    rt.flush_mutations();
    let mut engine = LayoutEngine::new();
    engine.compute(&mut rt, &mut MockTextMeasurer::new());
    let frame = |id: &NodeId| engine.frame(*id).expect("it was laid out");
    (inside.iter().map(frame).collect(), frame(&beside))
}

#[test]
fn an_overlay_is_laid_out_the_same_wherever_it_is_called() {
    let (in_the_root, _) = frames(Called::TheRoot, true);
    let whole = Frame { x: 0.0, y: 0.0, width: 400.0, height: 800.0 };
    assert_eq!(in_the_root.last(), Some(&whole), "it covers the window");
    assert_eq!((in_the_root[0].height, in_the_root[4].height), (50.0, 34.0), "nothing above it has kept clear of the bars of the system");
    for called in [Called::ScreenBehindABar, Called::RowThatWraps] {
        assert_eq!(frames(called, true).0, in_the_root, "{called:?}");
        assert_eq!(frames(called, true).1, frames(called, false).1, "{called:?}: what is beside the call does not make room for it");
    }
}

/// A sheet of the system lies in front of the root, and is not as large. What opens in it has the room that it has. As large as the
/// window its middle would be at the foot of the sheet, or below it.
#[test]
fn an_overlay_in_a_sheet_of_the_system_has_the_room_of_that_sheet() {
    for has_sheets in [true, false] {
        native::declare(if has_sheets { &[native::SHEET] } else { &[] });
        let mut rt = Runtime::with_viewport(Viewport { width: 400.0, height: 800.0, scale_factor: 2.0, ..Viewport::default() });
        let (mut content, mut overlay) = (NodeId::default(), NodeId::default());
        rt.build(|cx| {
            let root = cx.vstack(|cx| {
                cx.view(|_| {}).height(120.0);
                let sheet = cx.vstack(|cx| {
                    cx.text("Sheet");
                    let open = cx.use_state(true);
                    overlay = cx.overlay(open, true, |cx| _ = cx.text("Sure?")).id();
                });
                content = sheet.tag(native::part::CONTENT).width(360.0).height(300.0).id();
            });
            root.width(Dimension::Percent(100.0)).height(Dimension::Percent(100.0));
        });
        rt.flush_mutations();
        let mut engine = LayoutEngine::new();
        engine.compute(&mut rt, &mut MockTextMeasurer::new());
        native::declare(&[]);
        let window = Frame { x: 0.0, y: 0.0, width: 400.0, height: 800.0 };
        let room = if has_sheets { engine.frame(content) } else { Some(window) };
        assert_eq!(engine.frame(overlay), room, "the system has sheets: {has_sheets}");
    }
}
