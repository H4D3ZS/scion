//! The pages, and what the app counts while a driver touches them.

use std::cell::{Cell, RefCell};

use scion_core::{GestureOwnership, NodeId};
use scion_ui::prelude::{
    Dimension, EventKind, Insets, LifecycleEvent, NodeBuilder, Runtime, ScrollAxis, UiContext, request_rebuild,
    scroll_to,
};

use crate::native_view;

/// The pages, in the order of their buttons.
pub const PAGES: [&str; 5] = ["touch", "host", "nested", "text", "layout"];
/// Side of the box on the layout page, in points.
pub const BOX: f32 = 72.0;
/// Narrowest cell of the grid on the layout page.
pub const CELL_MIN: f32 = 150.0;
/// Width from which the layout page puts its two halves next to each other.
pub const SPLIT_AT: f32 = 600.0;
/// Font sizes on the text page.
pub const SIZES: [(&str, f32); 4] = [("size_12", 12.0), ("size_17", 17.0), ("size_28", 28.0), ("size_40", 40.0)];
/// Size of the other texts a driver measures.
pub const PLAIN: f32 = 16.0;
/// How far the Jump button scrolls the page from code, in points.
pub const JUMP: f32 = 400.0;

const INK: u32 = 0x111827FF;
const CARD: u32 = 0xDDE3F0FF;
const LINE: &str = "The quick brown fox jumps over the lazy dog";

/// What happened to the app since it was launched.
#[derive(Clone, Debug, Default)]
pub struct Counts {
    /// Taps on the button.
    pub button: u32,
    /// Taps on the card.
    pub card: u32,
    /// Taps on the card inside the nested scroller.
    pub inner: u32,
    /// Taps on the button that scrolls the page from code.
    pub jump: u32,
    /// Times the page's scroll handler was told.
    pub scrolls: u32,
    /// Lifecycle changes, oldest first.
    pub lifecycle: Vec<LifecycleEvent>,
}

thread_local! {
    // A rebuild makes a fresh runtime, so what must survive one lives here.
    static PAGE: Cell<usize> = const { Cell::new(0) };
    static REVEALED: Cell<bool> = const { Cell::new(false) };
    static COUNTS: RefCell<Counts> = RefCell::new(Counts::default());
    static ROLES: RefCell<Vec<(&'static str, NodeId)>> = const { RefCell::new(Vec::new()) };
    static SCROLLER: Cell<Option<NodeId>> = const { Cell::new(None) };
}

/// The page being shown.
pub fn page() -> &'static str {
    PAGES[PAGE.with(Cell::get)]
}

/// What happened so far.
#[cfg(feature = "acceptance")]
pub fn counts() -> Counts {
    COUNTS.with(|c| c.borrow().clone())
}

/// The nodes a driver looks at, by name.
#[cfg(feature = "acceptance")]
pub fn roles() -> Vec<(&'static str, NodeId)> {
    ROLES.with(|r| r.borrow().clone())
}

fn count(add: impl FnOnce(&mut Counts)) {
    COUNTS.with(|c| add(&mut c.borrow_mut()));
}

struct LifecycleLog;

impl scion_core::Bloc for LifecycleLog {
    type State = ();
    type Event = LifecycleEvent;

    fn reduce(_state: &mut (), event: LifecycleEvent) -> scion_core::Effect<LifecycleEvent> {
        count(|c| c.lifecycle.push(event));
        scion_core::Effect::none()
    }
}

type Roles = Vec<(&'static str, NodeId)>;

/// Builds the page being shown, under a row of buttons that switch pages.
pub fn build(rt: &mut Runtime) {
    let store = rt.create_store::<LifecycleLog>(());
    rt.on_lifecycle(store, Some);
    let typed = rt.create_signal(String::new());
    let mut roles = Roles::new();
    rt.build(|cx| {
        cx.screen(|cx| {
            cx.hstack(|cx| {
                for (i, (name, label)) in [
                    ("nav_touch", "Touch"),
                    ("nav_host", "Host"),
                    ("nav_nested", "Nest"),
                    ("nav_text", "Text"),
                    ("nav_layout", "Grid"),
                ]
                .into_iter()
                .enumerate()
                {
                    let button = cx
                        .button(label)
                        .font_size(13.0)
                        .text_color(INK)
                        .background(0xC7D2FEFF)
                        .flex_grow(1.0)
                        .width(Dimension::Px(0.0))
                        .height(Dimension::Px(44.0))
                        .on_tap(move || {
                            PAGE.with(|p| p.set(i));
                            request_rebuild();
                        });
                    roles.push((name, button.id()));
                }
            })
            .gap(2.0)
            .width(Dimension::Percent(100.0));

            let scroller = cx
                .scroll_view(ScrollAxis::Vertical, |cx| {
                    cx.vstack(|cx| match page() {
                        "touch" => touch(cx, typed, &mut roles),
                        "host" => host(cx, &mut roles),
                        "nested" => nested(cx, &mut roles),
                        "text" => text(cx, &mut roles),
                        _ => layout(cx, &mut roles),
                    })
                    .gap(12.0)
                    .padding(Insets::all(12.0))
                    .width(Dimension::Percent(100.0));
                })
                // A tag is what tells a new page from the one it replaces.
                .tag(page())
                .flex_grow(1.0)
                .width(Dimension::Percent(100.0))
                // A handler on the page's own scroller: a scroll from code reaches it from inside a flush.
                .on_event(EventKind::Scroll, |_| count(|c| c.scrolls += 1))
                .id();
            roles.push(("scroller", scroller));
            SCROLLER.with(|s| s.set(Some(scroller)));
        })
        .background(0xFFFFFFFF);
    });
    #[cfg(feature = "acceptance")]
    scion_core::motion_probe::watch(roles.iter().map(|(_, id)| *id).collect());
    ROLES.with(|r| *r.borrow_mut() = roles);
}

/// A page longer than any screen, with everything a drag can begin on near its top.
fn touch(cx: &mut UiContext<'_>, typed: scion_core::Signal<String>, roles: &mut Roles) {
    filler(cx, 2);
    let button = cx
        .button("Button")
        .font_size(PLAIN)
        .text_color(INK)
        .background(0xBBF7D0FF)
        .width(Dimension::Percent(100.0))
        .height(Dimension::Px(64.0))
        .on_tap(|| count(|c| c.button += 1))
        .id();
    roles.push(("button", button));
    let card = card(cx, "Card", 64.0).on_tap(|| count(|c| c.card += 1)).id();
    roles.push(("card", card));
    let input = cx
        .text_input(typed)
        .font_size(PLAIN)
        .text_color(INK)
        .background(0xFEF3C7FF)
        .width(Dimension::Percent(100.0))
        .height(Dimension::Px(64.0))
        .id();
    roles.push(("input", input));
    let label = cx.text(LINE).font_size(PLAIN).text_color(INK).width(Dimension::Percent(100.0)).id();
    roles.push(("label", label));
    let jump = cx
        .button("Jump")
        .font_size(PLAIN)
        .text_color(INK)
        .background(0xFBCFE8FF)
        .width(Dimension::Percent(100.0))
        .height(Dimension::Px(64.0))
        .on_tap(|| {
            count(|c| c.jump += 1);
            if let Some(scroller) = SCROLLER.with(Cell::get) {
                scroll_to(scroller, JUMP, false);
            }
        })
        .id();
    roles.push(("jump", jump));
    filler(cx, 30);
}

/// A native view that keeps its touches, in a page that still scrolls everywhere else.
fn host(cx: &mut UiContext<'_>, roles: &mut Roles) {
    filler(cx, 2);
    let card = card(cx, "Card", 64.0).on_tap(|| count(|c| c.card += 1)).id();
    roles.push(("card", card));
    let button = cx
        .button("Button")
        .font_size(PLAIN)
        .text_color(INK)
        .background(0xBBF7D0FF)
        .width(Dimension::Percent(100.0))
        .height(Dimension::Px(64.0))
        .on_tap(|| count(|c| c.button += 1))
        .id();
    roles.push(("button", button));
    let native = cx
        .platform_view_with(native_view::SLOT, "")
        .gesture_ownership(GestureOwnership::HostFirst)
        .width(Dimension::Percent(100.0))
        .height(Dimension::Px(200.0))
        .id();
    roles.push(("native", native));
    filler(cx, 30);
}

/// Scrollers inside the page's own scroller, one along it and one across it.
fn nested(cx: &mut UiContext<'_>, roles: &mut Roles) {
    filler(cx, 2);
    let down = cx
        .scroll_view(ScrollAxis::Vertical, |cx| {
            cx.vstack(|cx| {
                let inner = card(cx, "Inner card", 64.0).on_tap(|| count(|c| c.inner += 1)).id();
                roles.push(("inner_card", inner));
                for _ in 0..12 {
                    card(cx, "Down", 48.0);
                }
            })
            .gap(8.0)
            .width(Dimension::Percent(100.0));
        })
        .width(Dimension::Percent(100.0))
        .height(Dimension::Px(200.0))
        .background(0xFDE68AFF)
        .id();
    roles.push(("inner_down", down));
    let across = cx
        .scroll_view(ScrollAxis::Horizontal, |cx| {
            cx.hstack(|cx| {
                // Wider than a tablet, so it always has somewhere to go.
                for _ in 0..16 {
                    card(cx, "Across", 72.0).width(Dimension::Px(120.0));
                }
            })
            .gap(8.0);
        })
        .width(Dimension::Percent(100.0))
        .height(Dimension::Px(96.0))
        .background(0xFBCFE8FF)
        .id();
    roles.push(("inner_across", across));
    filler(cx, 30);
}

/// Text in several sizes, with padding, in a button, and hidden.
fn text(cx: &mut UiContext<'_>, roles: &mut Roles) {
    let toggle = cx
        .button("Toggle")
        .font_size(PLAIN)
        .text_color(INK)
        .background(0xBBF7D0FF)
        .on_tap(|| {
            REVEALED.with(|r| r.set(!r.get()));
            request_rebuild();
        })
        .id();
    roles.push(("toggle", toggle));
    let hidden = cx
        .text("Hidden until asked for")
        .font_size(PLAIN)
        .text_color(INK)
        .hidden(!REVEALED.with(Cell::get))
        .id();
    roles.push(("hidden", hidden));
    for (name, size) in SIZES {
        let id = cx.text(LINE).font_size(size).text_color(INK).width(Dimension::Percent(100.0)).id();
        roles.push((name, id));
    }
    let padded = cx
        .text(LINE)
        .font_size(PLAIN)
        .text_color(INK)
        .background(CARD)
        .padding(Insets::all(16.0))
        .width(Dimension::Percent(100.0))
        .id();
    roles.push(("padded", padded));
}

/// A grid that fits as many columns as it can, two halves that split on a wide screen, and a box
/// whose size never changes.
fn layout(cx: &mut UiContext<'_>, roles: &mut Roles) {
    let fixed = cx
        .view(|_| {})
        .background(0x4F46E5FF)
        .width(Dimension::Px(BOX))
        .height(Dimension::Px(BOX))
        .corner_radius(8.0)
        .id();
    roles.push(("box", fixed));
    let grid = cx
        .auto_grid(CELL_MIN, |cx| {
            for name in ["cell_0", "cell_1", "cell_2", "cell_3", "cell_4", "cell_5"] {
                roles.push((name, card(cx, "Cell", 56.0).id()));
            }
        })
        .gap(8.0)
        .width(Dimension::Percent(100.0))
        .id();
    roles.push(("grid", grid));
    cx.adaptive_stack(SPLIT_AT, |cx| {
        for name in ["half_a", "half_b"] {
            roles.push((name, card(cx, "Half", 56.0).flex_grow(1.0).id()));
        }
    })
    .gap(8.0)
    .width(Dimension::Percent(100.0));
    let label = cx.text(LINE).font_size(PLAIN).text_color(INK).width(Dimension::Percent(100.0)).id();
    roles.push(("label", label));
}

/// Rows around what a page is about: `count` below it give the page far to scroll, and two above it
/// leave a finger that starts there the room to drag upwards.
fn filler(cx: &mut UiContext<'_>, count: usize) {
    for i in 1..=count {
        card(cx, &format!("Row {i}"), 80.0);
    }
}

fn card<'a>(cx: &'a mut UiContext<'_>, label: &str, height: f32) -> NodeBuilder<'a> {
    cx.vstack(|cx| {
        cx.text(label).font_size(12.0).text_color(INK);
    })
    .padding(Insets::all(8.0))
    .background(CARD)
    .corner_radius(8.0)
    .width(Dimension::Percent(100.0))
    .min_height(Dimension::Px(height))
}
