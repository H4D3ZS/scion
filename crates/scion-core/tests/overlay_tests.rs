//! An overlay covers the page, and belongs to who opened it. What is private, what goes with a screen and what stands in which
//! order follows from that, and not from what is drawn over what.

use std::cell::Cell;
use std::rc::Rc;

use scion_core::{ContainerKind, EventKind, EventPayload, MutationOp, NodeId, PanEvent, Runtime, Signal, SwipeDirection};

fn written(rt: &Runtime) -> String {
    String::from_utf8_lossy(&rt.snapshot_state(|_| None).to_bytes()).into_owned()
}

/// The ids of every overlay that is there.
fn overlays(rt: &Runtime) -> Vec<NodeId> {
    rt.nodes().filter(|(_, node)| node.is_overlay).map(|(id, _)| id).collect()
}

/// A sheet is opened from inside a box that is marked private. What is typed in it is as private as the box.
#[test]
fn a_field_in_an_overlay_of_a_private_box_is_a_secret() {
    typed_in_a_private_box(false);
}

/// The same with a field that is built when the sheet opens, which learns it in another way.
#[test]
fn a_field_that_is_built_later_in_an_overlay_of_a_private_box_is_a_secret() {
    typed_in_a_private_box(true);
}

fn typed_in_a_private_box(is_built_later: bool) {
    let late = Rc::new(Cell::new(None));
    let out = Rc::clone(&late);
    let mut rt = Runtime::new();
    let (open, number, beside) = rt.build(|cx| {
        let (open, number, beside) = (cx.use_state(false), cx.use_state(String::new()), cx.use_state(String::new()));
        cx.screen(|cx| {
            cx.text_input(beside);
            cx.vstack(|cx| {
                cx.overlay(open, true, move |cx| {
                    if is_built_later {
                        cx.dynamic(ContainerKind::VStack, move || open.get(), move |cx, _| {
                            let typed = cx.use_state(String::new());
                            out.set(Some(typed));
                            cx.text_input(typed)
                        });
                    } else {
                        cx.text_input(number);
                    }
                });
            })
            .private();
        });
        (open, number, beside)
    });
    rt.flush_mutations();
    open.set(true);
    rt.flush_mutations();
    late.get().unwrap_or(number).set("card 4711".into());
    beside.set("for the trip".into());
    rt.flush_mutations();
    let saved = written(&rt);
    assert!(saved.contains("for the trip"), "something is saved at all");
    assert!(!saved.contains("4711"), "what was typed in a private box is on the disk");
}

/// A screen with an open sheet is closed, and another is opened. One that is refused is built a second time.
#[test]
fn an_overlay_goes_with_the_screen_that_opened_it() {
    let app = |rt: &mut Runtime, today: &str| -> Signal<Vec<u32>> {
        let today = today.to_owned();
        let open = rt.build(|cx| {
            let open = cx.use_state(vec![1_u32]);
            // With something above the screens, as a router has it: otherwise their container is the root.
            cx.screen(|cx| {
                cx.keyed(ContainerKind::ZStack, move || open.get(), move |cx, id: &u32| {
                    cx.restore_screen(format!("0.{id}"), || true);
                    let (note, day, is_up) = (cx.use_state(String::new()), cx.use_state(today.clone()), cx.use_state(true));
                    cx.vstack(move |cx| {
                        cx.text_input(note);
                        cx.text_input(day);
                        cx.overlay(is_up, true, |cx| {
                            cx.text("Sheet");
                        });
                    })
                });
            });
            open
        });
        rt.flush_mutations();
        open
    };
    let mut rt = Runtime::new();
    let open = app(&mut rt, "Monday");
    let first = overlays(&rt);
    assert_eq!(first.len(), 1);
    open.set(vec![2]);
    let ops = rt.flush_mutations();
    assert_eq!(overlays(&rt).len(), 1, "the sheet of the closed screen is still there");
    assert!(ops.iter().any(|op| matches!(op, MutationOp::DestroyView { id } if *id == first[0])), "and so is its view");

    // Something was typed, and the day it starts from is another one: the screen is refused, and built once more.
    let mut rt = Runtime::new();
    app(&mut rt, "Monday");
    let note = rt.nodes().find(|(_, node)| node.kind == scion_core::WidgetKind::TextInput).map(|(id, _)| id).unwrap();
    assert!(rt.enter_text(note, "typed"));
    let saved = rt.snapshot_state(|_| None);
    drop(rt);
    let mut rt = Runtime::new();
    rt.restore_state(&saved);
    app(&mut rt, "Tuesday");
    assert_eq!(overlays(&rt).len(), 1, "the sheet of the first try is still there");
}

/// Each child is attached at the place it has among its siblings, also when an overlay comes among them. The view of that one is over
/// everything in the root, which is the list here, and so behind all of the rows.
#[test]
fn an_overlay_that_comes_late_is_attached_at_its_place() {
    let mut rt = Runtime::new();
    let keys = rt.build(|cx| {
        let keys = cx.use_state(vec![0_u32, 2]);
        cx.keyed(ContainerKind::VStack, move || keys.get(), |cx, key: &u32| {
            if *key == 1 {
                let is_up = cx.use_state(true);
                cx.overlay(is_up, true, |cx| {
                    cx.text("Sheet");
                })
            } else {
                cx.text(format!("row {key}"))
            }
        });
        keys
    });
    // What a host holds, by the operations it was given.
    let mut shown: std::collections::HashMap<NodeId, Vec<NodeId>> = std::collections::HashMap::new();
    let mut apply = |ops: Vec<MutationOp>| {
        for op in ops {
            match op {
                MutationOp::AttachChild { parent, child, index } => {
                    let children = shown.entry(parent).or_default();
                    children.retain(|id| *id != child);
                    assert!(index <= children.len(), "attached at {index} of {}", children.len());
                    children.insert(index, child);
                }
                MutationOp::DetachChild { parent, child } => shown.entry(parent).or_default().retain(|id| *id != child),
                MutationOp::DestroyView { id } => shown.values_mut().for_each(|children| children.retain(|child| *child != id)),
                _ => {}
            }
        }
        shown.clone()
    };
    apply(rt.flush_mutations());
    for next in [vec![0, 1, 2], vec![1, 0, 2, 3], vec![3, 2, 1]] {
        keys.set(next.clone());
        let shown = apply(rt.flush_mutations());
        for (id, node) in rt.nodes() {
            if node.children.len() > 1 {
                let (over, rows): (Vec<NodeId>, Vec<NodeId>) = node.children.iter().partition(|child| overlays(&rt).contains(child));
                assert_eq!(shown.get(&id), Some(&[rows, over].concat()), "{next:?}");
            }
        }
    }
}

/// What a host sends for the system's way back closes an overlay, also one that a tap outside leaves open. A gesture that
/// begins, or is given up, arrives at the same handler and closes nothing.
#[test]
fn the_way_back_closes_an_overlay_and_a_gesture_given_up_does_not() {
    for dismiss_on_backdrop in [true, false] {
        let mut rt = Runtime::new();
        let (open, overlay) = rt.build(|cx| {
            let open = cx.use_state(true);
            (open, cx.overlay(open, dismiss_on_backdrop, |_| {}).id())
        });
        rt.flush_mutations();
        let back = rt.get_node(overlay).unwrap().event_handlers[&EventKind::Swipe];
        for given_up in [EventPayload::Pan(PanEvent::Began), EventPayload::Pan(PanEvent::Ended { vx: 0.0, vy: 0.0 })] {
            rt.dispatch_event(back, given_up);
            assert!(rt.enter(|| open.get_untracked()));
        }
        rt.dispatch_event(back, EventPayload::Swipe(SwipeDirection::Right));
        assert!(!rt.enter(|| open.get_untracked()), "dismiss_on_backdrop: {dismiss_on_backdrop}");
    }
}

/// One that requires an answer has nothing for a host to close it with, whatever was asked before. Its button still does,
/// and it goes with the screen that opened it.
#[test]
fn an_overlay_that_requires_an_answer_is_closed_by_the_app_alone() {
    let mut rt = Runtime::new();
    let (there, open, button) = rt.build(|cx| {
        let (there, open) = (cx.use_state(true), cx.use_state(true));
        let button = Rc::new(Cell::new(None));
        let out = Rc::clone(&button);
        cx.dynamic(ContainerKind::VStack, move || there.get(), move |cx, there| {
            let out = Rc::clone(&out);
            cx.view(move |cx| {
                if *there {
                    cx.overlay(open, true, move |cx| {
                        out.set(Some(cx.button("Accept").on_tap(move || open.set(false)).id()));
                    })
                    .requires_answer();
                }
            })
        });
        (there, open, button)
    });
    rt.flush_mutations();
    let overlay = overlays(&rt)[0];
    assert!(rt.get_node(overlay).unwrap().event_handlers.is_empty());
    assert!(!rt.tap(overlay));
    assert!(rt.enter(|| open.get_untracked()));
    assert!(rt.tap(button.get().unwrap()));
    assert!(!rt.enter(|| open.get_untracked()));
    open.set(true);
    there.set(false);
    rt.flush_mutations();
    assert_eq!(overlays(&rt), []);
}

/// What a host holds, by the operations it was given: which views are in which, and which of them are hidden.
#[derive(Default)]
struct Host {
    inside: std::collections::HashMap<NodeId, Vec<NodeId>>,
    hidden: std::collections::HashSet<NodeId>,
    gone: Vec<NodeId>,
}

impl Host {
    fn take(&mut self, rt: &mut Runtime) {
        for op in rt.flush_mutations() {
            match op {
                MutationOp::AttachChild { parent, child, index } => {
                    assert!(!self.inside.values().any(|views| views.contains(&child)), "a view is in one other at most");
                    let views = self.inside.entry(parent).or_default();
                    assert!(index <= views.len(), "Android ends the app at {index} of {}", views.len());
                    views.insert(index, child);
                }
                MutationOp::DetachChild { parent, child } => {
                    let views = self.inside.entry(parent).or_default();
                    assert!(views.contains(&child), "it is taken out of where it is");
                    views.retain(|view| *view != child);
                }
                MutationOp::DestroyView { id } => self.gone.push(id),
                MutationOp::SetVisibility { id, hidden: true, .. } => _ = self.hidden.insert(id),
                MutationOp::SetVisibility { id, hidden: false, .. } => _ = self.hidden.remove(&id),
                _ => {}
            }
        }
    }
}

/// Called deep in a page, its view is in the root and the last there, and its siblings are where they would be without it.
#[test]
fn an_overlay_is_shown_in_the_root_and_its_siblings_keep_their_places() {
    let mut rt = Runtime::new();
    let (mut page, mut after) = (None, None);
    rt.build(|cx| {
        cx.zstack(|cx| {
            page = Some(cx.vstack(|cx| {
                let open = cx.use_state(true);
                cx.text("one");
                cx.overlay(open, true, |cx| _ = cx.text("first"));
                cx.text("two");
                cx.overlay(open, true, |cx| _ = cx.text("second"));
                cx.text("three");
            }).id());
            after = Some(cx.text("the bar of tabs").id());
        });
    });
    let (page, after, root) = (page.unwrap(), after.unwrap(), rt.root().unwrap());
    let mut host = Host::default();
    host.take(&mut rt);
    let over = overlays(&rt);
    assert_eq!(host.inside[&root], [page, after, over[0], over[1]], "over the bar, and the later one in front");
    let texts: Vec<_> = host.inside[&page].iter().map(|id| rt.get_node(*id).unwrap().text.clone().unwrap()).collect();
    assert_eq!(texts, ["one", "two", "three"]);
    assert_eq!(rt.get_node(page).unwrap().children.len(), 5, "in the tree they are where they were called");
}

/// Its view is not in the one of its screen any more, so it does not go with that by itself.
#[test]
fn the_view_of_an_overlay_is_taken_out_of_the_root_when_its_screen_goes() {
    let mut rt = Runtime::new();
    let there = rt.build(|cx| {
        let there = cx.use_state(true);
        cx.zstack(|cx| {
            cx.dynamic(ContainerKind::VStack, move || there.get(), |cx, there| {
                let there = *there;
                cx.vstack(move |cx| {
                    if there {
                        let open = cx.use_state(true);
                        cx.overlay(open, true, |cx| _ = cx.text("Sheet"));
                    }
                })
            });
        });
        there
    });
    let mut host = Host::default();
    host.take(&mut rt);
    let (root, overlay) = (rt.root().unwrap(), overlays(&rt)[0]);
    assert!(host.inside[&root].contains(&overlay));
    there.set(false);
    host.take(&mut rt);
    assert!(!host.inside[&root].contains(&overlay) && host.gone.contains(&overlay));
    assert!(rt.overlays().is_empty());
}

/// A sheet is open, and its tab is not shown any more. The view of the tab hid it, and that is not around it now.
#[test]
fn an_overlay_is_hidden_with_its_screen_and_comes_back_with_it() {
    let mut rt = Runtime::new();
    let (shown, open) = rt.build(|cx| {
        let (shown, open) = (cx.use_state(true), cx.use_state(true));
        cx.zstack(|cx| {
            cx.vstack(|cx| {
                cx.vstack(|cx| _ = cx.overlay(open, true, |cx| _ = cx.text("Sheet")));
            })
            .reactive(move |patch| patch.set_hidden(!shown.get()));
            cx.text("another tab");
        });
        (shown, open)
    });
    let mut host = Host::default();
    host.take(&mut rt);
    let overlay = overlays(&rt)[0];
    for (tab, sheet, is_seen) in [(true, true, true), (false, true, false), (true, true, true), (false, false, false), (true, false, false), (false, true, false), (true, true, true)] {
        // Only what is another one: to set the sheet as well would have it looked at for its own sake, and not for that of its tab.
        shown.set_if_changed(tab);
        open.set_if_changed(sheet);
        host.take(&mut rt);
        assert_eq!(!host.hidden.contains(&overlay), is_seen, "the tab is shown: {tab}, the sheet is open: {sheet}");
    }
}

/// A sheet of the system lies in front of the root. What is opened from in it has to be in front of that sheet.
#[test]
fn an_overlay_of_a_sheet_of_the_system_is_shown_in_that_sheet() {
    use scion_core::native;
    for has_sheets in [true, false] {
        native::declare(if has_sheets { &[native::SHEET] } else { &[] });
        let mut rt = Runtime::new();
        let mut content = None;
        rt.build(|cx| {
            cx.zstack(|cx| {
                let content = &mut content;
                cx.vstack(|cx| {
                    *content = Some(cx.vstack(|cx| {
                        let open = cx.use_state(true);
                        cx.overlay(open, true, |cx| _ = cx.text("Sure?"));
                    }).tag(native::part::CONTENT).id());
                });
            });
        });
        let mut host = Host::default();
        host.take(&mut rt);
        native::declare(&[]);
        let shown_in = if has_sheets { content.unwrap() } else { rt.root().unwrap() };
        assert!(host.inside[&shown_in].contains(&overlays(&rt)[0]), "the system has sheets: {has_sheets}");
    }
}
