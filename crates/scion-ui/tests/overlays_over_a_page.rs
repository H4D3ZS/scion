//! What opens over a page lies over it, called as `docs/MIGRATION.md` shows it: beside the screen of the page or in the middle of its
//! column, and with no stack around it.
//!
//! On an emulator the sheet, the dialog and the photo had only the strip that was left below the page, with their last button under
//! the bar of the system, and the menu pushed down what came after it.

use std::cell::RefCell;
use std::rc::Rc;

use scion_core::{Frame, Insets, NodeId, Runtime, Viewport, native};
use scion_layout::{LayoutEngine, MockTextMeasurer};
use scion_router::{Route, Router};
use scion_ui::prelude::*;
use scion_ui::router_host::RouterHost;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Page;

impl Route for Page {
    fn route_id(&self) -> String {
        "page".into()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Opens {
    Sheet,
    Dialog,
    Photo,
    Modal,
    Menu,
}

const WINDOW: Frame = Frame { x: 0.0, y: 0.0, width: 392.0, height: 850.0 };
const BARS: Insets = Insets { top: 49.0, bottom: 48.0, left: 0.0, right: 0.0 };

struct Seen {
    /// What lies over the page. Closed it has no place.
    over: Option<Frame>,
    /// The rows of the page, those before the call and those after it.
    rows: Vec<Frame>,
    /// The button that answers, where there is one.
    answer: Option<Frame>,
}

fn seen(what: Opens, is_open: bool) -> Seen {
    native::declare(&[]);
    let mut rt = Runtime::with_viewport(Viewport { width: WINDOW.width, height: WINDOW.height, safe_insets: BARS, ..Viewport::default() });
    let rows = Rc::new(RefCell::new(Vec::<NodeId>::new()));
    let of_rows = Rc::clone(&rows);
    rt.build(|cx| {
        let theme = Theme::light();
        let (open, index) = (cx.create_signal(is_open), cx.create_signal(0_usize));
        let router = Router::create(cx, Page);
        cx.zstack(|cx| {
            RouterHost::new(router).mount(cx, move |cx, _| {
                let rows = Rc::clone(&of_rows);
                cx.screen(move |cx| {
                    cx.vstack(move |cx| {
                        let row = |cx: &mut UiContext<'_>, name: &str| {
                            let id = cx.text(name).height(Dimension::Px(48.0)).flex_shrink(0.0).id();
                            rows.borrow_mut().push(id);
                            id
                        };
                        let anchor = row(cx, "before");
                        if what == Opens::Menu {
                            dropdown_menu(cx, open, anchor, &[MenuItem::new("Edit"), MenuItem::new("Share")], theme, |_| {});
                        }
                        row(cx, "after");
                    })
                    .gap(12.0);
                });
                match what {
                    Opens::Menu => {}
                    Opens::Sheet => {
                        BottomSheet::new(theme).title("Filters").mount(cx, open, move |cx| {
                            cx.text("Price, size, color").text_style(TextStyle::body(theme));
                            cx.button("Answer").min_height(48.0);
                        });
                    }
                    Opens::Dialog => {
                        AlertDialog::new("Leave?", "What you wrote is lost.", theme).confirm_label("Answer").mount(cx, open, || {});
                    }
                    Opens::Photo => {
                        let photo = MediaTile::new(0x2D86_ABFF, "photo", "A lake");
                        media_lightbox(cx, Lightbox::from_signals(open, index, 1), &[photo], theme);
                    }
                    Opens::Modal => {
                        Modal::new(theme).mount(cx, open, |cx| {
                            cx.text("Discard changes?");
                            cx.button("Answer").min_height(48.0);
                        });
                    }
                }
            });
        })
        .width(Dimension::Percent(100.0))
        .height(Dimension::Percent(100.0));
    });
    rt.flush_mutations();
    let mut layout = LayoutEngine::new();
    layout.compute(&mut rt, &mut MockTextMeasurer::new());
    let over = rt.nodes().find(|(_, node)| node.is_overlay).expect("what opens").0;
    let says = |node: &scion_core::UiNode| [&node.text, &node.a11y_label].into_iter().flatten().any(|text| text == "Answer");
    let answer = rt.nodes().find(|(_, node)| says(node)).and_then(|(id, _)| layout.frame(id));
    let rows = rows.borrow().iter().map(|id| layout.frame(*id).expect("a row of the page")).collect();
    Seen { over: layout.frame(over), rows, answer }
}

fn lies_over_its_page(what: Opens) {
    let (closed, open) = (seen(what, false), seen(what, true));
    assert_eq!(open.over, Some(WINDOW), "{what:?} has the whole window");
    assert_eq!((open.rows.len(), &open.rows), (2, &closed.rows), "{what:?} moves nothing of the page");
    if !matches!(what, Opens::Photo | Opens::Menu) {
        let answer = open.answer.expect("a button that answers");
        assert!(answer.y + answer.height <= WINDOW.height - BARS.bottom, "{what:?}: its button is under the bar of the system, {answer:?}");
    }
}

#[test]
fn a_sheet_lies_over_its_page() {
    lies_over_its_page(Opens::Sheet);
}

#[test]
fn a_dialog_lies_over_its_page() {
    lies_over_its_page(Opens::Dialog);
}

#[test]
fn a_photo_lies_over_its_page() {
    lies_over_its_page(Opens::Photo);
}

#[test]
fn a_modal_lies_over_its_page() {
    lies_over_its_page(Opens::Modal);
}

#[test]
fn a_menu_moves_nothing_of_its_page() {
    lies_over_its_page(Opens::Menu);
}
