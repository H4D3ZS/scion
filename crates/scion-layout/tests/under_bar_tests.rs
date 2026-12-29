//! `scion:under-bar`: screens that run behind a bar, and leave its height free exactly once.
//!
//! The tag is written out here, as the contract spells it: a renamed constant must fail.

use scion_core::{
    Dimension, Insets, KeyboardBehavior, MutationOp, NodeBuilder, NodeId, Runtime, ScrollAxis, Signal, UiContext,
    Viewport,
};
use scion_layout::{LayoutEngine, MockTextMeasurer, SAFE_BOTTOM_TAG, SAFE_SIDES_TAG};

const HEIGHT: f32 = 800.0;
const INSET: f32 = 34.0;
/// 52 points of bar and the inset under it.
const BAR: f32 = 52.0 + INSET;

struct App {
    rt: Runtime,
    engine: LayoutEngine,
    bar_hidden: Signal<bool>,
}

impl App {
    /// A stage tagged `tag` with `screens` in it, and a bar over its end, as the tab shell builds it.
    fn new(tag: &str, screens: impl FnOnce(&mut UiContext<'_>)) -> Self {
        let mut rt = Runtime::with_viewport(Viewport {
            width: 400.0,
            height: HEIGHT,
            scale_factor: 2.0,
            safe_insets: Insets { top: 50.0, bottom: INSET, left: 0.0, right: 0.0 },
            ..Viewport::default()
        });
        let bar_hidden = rt.create_signal(false);
        rt.build(|cx| {
            fill(cx.zstack(|cx| {
                fill(cx.view(screens)).tag(tag);
                cx.view(|_| {}).height(BAR).reactive(move |patch| patch.set_hidden(bar_hidden.get()));
            }));
        });
        let mut app = Self { rt, engine: LayoutEngine::new(), bar_hidden };
        app.lay_out();
        app
    }

    fn lay_out(&mut self) -> Vec<MutationOp> {
        self.rt.flush_mutations();
        self.engine.compute(&mut self.rt, &mut MockTextMeasurer::new())
    }

    fn keyboard(&mut self, height: f32) {
        self.rt.set_viewport(Viewport { keyboard_height: height, ..self.rt.viewport() });
        self.lay_out();
    }

    fn bottom(&self, id: NodeId) -> f32 {
        let frame = self.engine.frame(id).unwrap();
        frame.y + frame.height
    }

    fn height(&self, id: NodeId) -> f32 {
        self.engine.frame(id).unwrap().height
    }

    fn scrolled(&self, id: NodeId) -> f32 {
        self.engine.content_size(id).unwrap().height
    }
}

fn fill(node: NodeBuilder<'_>) -> NodeBuilder<'_> {
    node.width(Dimension::Percent(100.0)).height(Dimension::Percent(100.0))
}

/// A list of 1000 points that takes the room it is given.
fn list(cx: &mut UiContext<'_>) -> NodeId {
    cx.scroll_view(ScrollAxis::Vertical, |cx| {
        cx.view(|_| {}).height(1000.0);
    })
    .flex_grow(1.0)
    .flex_shrink(1.0)
    .min_height(0.0)
    .id()
}

fn body(cx: &mut UiContext<'_>) -> NodeId {
    cx.view(|_| {}).flex_grow(1.0).id()
}

/// Builds one screen and hands out the node its closure returns.
fn with_screen(tag: &str, avoid: KeyboardBehavior, inside: impl FnOnce(&mut UiContext<'_>) -> NodeId) -> (App, NodeId) {
    let mut id = NodeId::default();
    let app = App::new(tag, |cx| {
        cx.screen(|cx| id = inside(cx)).avoid_keyboard(avoid);
    });
    (app, id)
}

#[test]
fn a_list_runs_behind_the_bar_and_its_last_row_scrolls_clear_of_it() {
    let (app, id) = with_screen("scion:under-bar=52", KeyboardBehavior::None, list);
    assert_eq!(app.bottom(id), HEIGHT, "down to the edge of the screen");
    assert_eq!(app.scrolled(id), 1000.0 + BAR, "the inset is in the bar, not added to it");
}

#[test]
fn the_host_is_told_through_the_ops_it_already_applies() {
    let mut id = NodeId::default();
    let mut app = App::new("scion:under-bar=52", |cx| {
        cx.screen(|cx| id = list(cx));
    });
    app.rt.enter(|| app.bar_hidden.set(true));
    let content = |ops: Vec<MutationOp>| {
        ops.into_iter().find_map(|op| match op {
            MutationOp::SetContentSize { id: scroller, height, .. } if scroller == id => Some(height),
            _ => None,
        })
    };
    assert_eq!(content(app.lay_out()), Some(1000.0));
    app.rt.enter(|| app.bar_hidden.set(false));
    assert_eq!(content(app.lay_out()), Some(1000.0 + BAR));
}

#[test]
fn a_screen_without_a_list_ends_above_the_bar() {
    let (app, id) = with_screen("scion:under-bar=52", KeyboardBehavior::None, body);
    assert_eq!(app.bottom(id), HEIGHT - BAR);
}

#[test]
fn with_the_bar_hidden_the_tag_does_nothing() {
    for inside in [list, body] {
        let (mut app, id) = with_screen("scion:under-bar=52", KeyboardBehavior::None, inside);
        app.rt.enter(|| app.bar_hidden.set(true));
        app.lay_out();
        let (plain, same) = with_screen("plain", KeyboardBehavior::None, inside);
        assert_eq!(app.bottom(id), HEIGHT - INSET);
        assert_eq!(app.engine.frame(id), plain.engine.frame(same));
        assert_eq!(app.engine.content_size(id), plain.engine.content_size(same));
    }
}

#[test]
fn a_tag_that_names_no_height_does_nothing() {
    for tag in ["scion:under-bar", "scion:under-bar=", "scion:under-bar=tall", "scion:under-bar=-5", "scion:under-bar=NaN"] {
        let (app, id) = with_screen(tag, KeyboardBehavior::None, body);
        assert_eq!(app.bottom(id), HEIGHT - INSET, "{tag}");
    }
}

#[test]
fn the_room_is_the_bar_or_the_keyboard_and_never_both() {
    let (mut app, id) = with_screen("scion:under-bar=52", KeyboardBehavior::PadBottom, list);
    assert_eq!(app.scrolled(id), 1000.0 + BAR);
    app.keyboard(300.0);
    assert_eq!(app.scrolled(id), 1300.0);
    app.keyboard(60.0);
    assert_eq!(app.scrolled(id), 1000.0 + BAR, "a keyboard lower than the bar");

    let (mut app, id) = with_screen("scion:under-bar=52", KeyboardBehavior::PadBottom, body);
    app.keyboard(300.0);
    assert_eq!(app.bottom(id), HEIGHT - 300.0);

    let (mut app, id) = with_screen("scion:under-bar=52", KeyboardBehavior::None, body);
    app.keyboard(300.0);
    assert_eq!(app.bottom(id), HEIGHT - BAR, "a screen that does not avoid the keyboard");
}

/// The shape `PageScaffold` builds: an immersive screen that spends the inset on a spacer.
#[test]
fn a_page_with_a_spacer_of_its_own_leaves_the_room_once() {
    let mut ids = [NodeId::default(); 2];
    let app = App::new("scion:under-bar=52", |cx| {
        cx.screen(|cx| {
            fill(cx.vstack(|cx| {
                ids[0] = list(cx);
                ids[1] = cx.view(|_| {}).tag(SAFE_BOTTOM_TAG).id();
            }));
        })
        .tag(SAFE_SIDES_TAG);
    });
    let [scroller, spacer] = ids;
    assert_eq!(app.height(spacer), 0.0);
    assert_eq!(app.bottom(scroller), HEIGHT);
    assert_eq!(app.scrolled(scroller), 1000.0 + BAR);
}

/// The bar covers the page whoever owns the edge.
#[test]
fn an_immersive_screen_is_kept_clear_of_the_bar_too() {
    let mut ids = [NodeId::default(); 2];
    let app = App::new("scion:under-bar=52", |cx| {
        cx.screen(|cx| ids[0] = body(cx)).tag(SAFE_SIDES_TAG).height(Dimension::Percent(50.0));
        cx.screen(|cx| ids[1] = body(cx)).ignore_safe_area().height(Dimension::Percent(50.0));
    });
    assert_eq!(app.bottom(ids[0]), HEIGHT / 2.0 - BAR);
    assert_eq!(app.bottom(ids[1]), HEIGHT - BAR);
}

#[test]
fn a_screen_in_a_screen_does_not_leave_the_room_again() {
    for inside in [list, body] {
        let mut id = NodeId::default();
        let mut app = App::new("scion:under-bar=52", |cx| {
            cx.screen(|cx| {
                cx.screen(|cx| id = inside(cx)).avoid_keyboard(KeyboardBehavior::PadBottom);
            });
        });
        let free = |app: &App| match app.engine.content_size(id) {
            Some(content) => HEIGHT - app.bottom(id) + content.height - 1000.0,
            None => HEIGHT - app.bottom(id),
        };
        assert_eq!(free(&app), BAR);
        app.keyboard(300.0);
        assert_eq!(free(&app), 300.0, "the inner screen adds what the keyboard is above the bar");
    }
}

#[test]
fn only_a_list_the_screen_ends_in_runs_behind_the_bar() {
    // A strip of cards at the end does not scroll clear of anything.
    let (app, id) = with_screen("scion:under-bar=52", KeyboardBehavior::None, |cx| {
        body(cx);
        cx.scroll_view(ScrollAxis::Horizontal, |_| {}).height(80.0).id()
    });
    assert_eq!(app.bottom(id), HEIGHT - BAR);

    // Of two panes side by side each reaches the bottom: room in one would leave the other covered.
    let mut panes = [NodeId::default(); 2];
    let app = App::new("scion:under-bar=52", |cx| {
        cx.screen(|cx| {
            cx.hstack(|cx| panes = [list(cx), list(cx)]).flex_grow(1.0).min_height(0.0);
        });
    });
    for pane in panes {
        assert_eq!((app.bottom(pane), app.scrolled(pane)), (HEIGHT - BAR, 1000.0));
    }

    // What is hidden is not the end of the page.
    let (app, id) = with_screen("scion:under-bar=52", KeyboardBehavior::None, |cx| {
        let id = list(cx);
        cx.view(|_| {}).height(80.0).hidden(true);
        id
    });
    assert_eq!((app.bottom(id), app.scrolled(id)), (HEIGHT, 1000.0 + BAR));
}
