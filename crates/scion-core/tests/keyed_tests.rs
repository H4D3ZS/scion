//! `cx.keyed`: children that come and go while the app runs, and what they own.

use std::cell::Cell;
use std::rc::Rc;

use scion_core::{
    Bloc, ContainerKind, Effect, EventKind, EventPayload, LifecycleEvent, MutationOp, NodeBuilder, NodeId, Runtime, ScrollAxis,
    Signal, Store, UiContext, WidgetKind, dismiss_keyboard, frame_loop,
};

fn created(ops: &[MutationOp]) -> Vec<NodeId> {
    ops.iter().filter_map(|op| if let MutationOp::CreateView { id, .. } = op { Some(*id) } else { None }).collect()
}

fn destroyed(ops: &[MutationOp]) -> Vec<NodeId> {
    ops.iter().filter_map(|op| if let MutationOp::DestroyView { id } = op { Some(*id) } else { None }).collect()
}

fn texts(rt: &Runtime, parent: NodeId) -> Vec<String> {
    rt.get_node(parent).unwrap().children.iter().map(|id| rt.get_node(*id).unwrap().text.clone().unwrap_or_default()).collect()
}

/// What the native side ends up with: the ops applied to a plain list of children.
fn native_children(parent: NodeId, before: &[NodeId], ops: &[MutationOp]) -> Vec<NodeId> {
    let mut children = before.to_vec();
    for op in ops {
        match op {
            MutationOp::AttachChild { parent: to, child, index } if *to == parent => {
                assert!(!children.contains(child), "Android throws when a view that has a parent is added");
                children.insert((*index).min(children.len()), *child);
            }
            MutationOp::DetachChild { parent: from, child } if *from == parent => children.retain(|id| id != child),
            _ => {}
        }
    }
    children
}

/// A list of labels shown one per child.
fn labels(rt: &mut Runtime, first: &[&'static str]) -> (Signal<Vec<&'static str>>, NodeId) {
    let first = first.to_vec();
    rt.build(|cx| {
        let open = cx.use_state(first);
        let list = cx.keyed(ContainerKind::VStack, move || open.get(), |cx, label: &&str| cx.text(*label)).id();
        (open, list)
    })
}

#[test]
fn children_follow_the_keys_and_mount_in_the_flush_that_added_them() {
    let mut rt = Runtime::new();
    let (open, list) = labels(&mut rt, &["a", "c"]);
    assert_eq!(texts(&rt, list), ["a", "c"], "the first children are there before any flush");
    let ops = rt.flush_mutations();
    let mut native = native_children(list, &[], &ops);
    assert_eq!(native, rt.get_node(list).unwrap().children);
    rt.clear_layout_dirty();

    open.set(vec!["a", "b", "c", "d"]);
    let ops = rt.flush_mutations();
    assert_eq!(texts(&rt, list), ["a", "b", "c", "d"]);
    assert_eq!(created(&ops).len(), 2, "only what is new is built");
    native = native_children(list, &native, &ops);
    assert_eq!(native, rt.get_node(list).unwrap().children);
    assert!(rt.is_layout_dirty());

    let gone = rt.get_node(list).unwrap().children[0];
    open.set(vec!["b", "c", "d"]);
    let ops = rt.flush_mutations();
    assert_eq!(destroyed(&ops), [gone]);
    assert_eq!(created(&ops), []);
    assert_eq!(native_children(list, &native, &ops), rt.get_node(list).unwrap().children);
    assert_eq!(rt.flush_mutations(), [], "nothing is left over");
}

#[test]
fn a_moved_key_keeps_its_view() {
    let mut rt = Runtime::new();
    let (open, list) = labels(&mut rt, &["a", "b", "c", "d"]);
    let mut native = native_children(list, &[], &rt.flush_mutations());
    let b = native[1];
    for order in [vec!["d", "a", "b", "c"], vec!["c", "b", "x", "d"], vec!["x", "d", "c", "b", "y"]] {
        open.set(order.clone());
        let ops = rt.flush_mutations();
        assert_eq!(texts(&rt, list), order);
        native = native_children(list, &native, &ops);
        assert_eq!(native, rt.get_node(list).unwrap().children);
        assert!(!destroyed(&ops).contains(&b) && !created(&ops).contains(&b));
        assert_eq!(rt.get_node(b).unwrap().text.as_deref(), Some("b"));
    }
}

#[test]
fn a_repeated_key_counts_once() {
    let mut rt = Runtime::new();
    let (open, list) = labels(&mut rt, &["a", "a", "b"]);
    assert_eq!(texts(&rt, list), ["a", "b"]);
    open.set(vec!["b", "b"]);
    rt.flush_mutations();
    assert_eq!(texts(&rt, list), ["b"]);
}

#[test]
fn the_container_takes_its_own_reactive_closure_beside_the_keys() {
    let mut rt = Runtime::new();
    let (open, dim, list) = rt.build(|cx| {
        let open = cx.use_state(vec!["a"]);
        let dim = cx.use_state(false);
        let list = cx
            .keyed(ContainerKind::HStack, move || open.get(), |cx, label: &&str| cx.text(*label))
            .reactive(move |patch| {
                patch.set_opacity(if dim.get() { 0.5 } else { 1.0 });
            })
            .id();
        (open, dim, list)
    });
    rt.flush_mutations();
    dim.set(true);
    assert!(rt.flush_mutations().iter().any(|op| matches!(op, MutationOp::SetVisibility { id, opacity, .. } if *id == list && *opacity == 0.5)));
    open.set(vec!["a", "b"]);
    rt.flush_mutations();
    assert_eq!(texts(&rt, list), ["a", "b"], "the keys are still read after the closure ran");
    dim.set(false);
    assert!(!rt.flush_mutations().is_empty(), "and the closure after the keys ran");
}

struct Cart;
impl Bloc for Cart {
    type State = u32;
    type Event = u32;
    fn reduce(state: &mut u32, event: u32) -> Effect<u32> {
        *state += event;
        if event == 100 { Effect::delay(50, 1) } else { Effect::none() }
    }
}

struct Shared;
impl Bloc for Shared {
    type State = u32;
    type Event = u32;
    fn reduce(state: &mut u32, event: u32) -> Effect<u32> {
        *state = event;
        Effect::none()
    }
}

/// Sets its flag when it is dropped.
struct Dropped(Rc<Cell<bool>>);
impl Drop for Dropped {
    fn drop(&mut self) {
        self.0.set(true);
    }
}

#[test]
fn a_child_that_goes_takes_everything_it_created() {
    let mut rt = Runtime::new();
    let shared = rt.create_store::<Shared>(0);
    let dropped = Rc::new(Cell::new(false));
    let lifecycle = Rc::new(Cell::new(0));
    let (flag, seen) = (Rc::clone(&dropped), Rc::clone(&lifecycle));
    let open = rt.build(|cx| {
        let open = cx.use_state(vec![1]);
        cx.keyed(ContainerKind::VStack, move || open.get(), move |cx, _: &i32| {
            // Everything here is created before the node the builder returns exists.
            let count = cx.use_state(1);
            let double = cx.use_derived(move || count.get() * 2);
            let query = cx.use_query::<String>();
            let cart = cx.create_store::<Cart>(0);
            let total = cart.select(|total| *total);
            let slice = shared.select(|value| *value);
            let seen = Rc::clone(&seen);
            cx.on_lifecycle(cart, move |_| {
                seen.set(seen.get() + 1);
                None
            });
            let held = Dropped(Rc::clone(&flag));
            cx.spawn(async move {
                let _held = held;
                std::future::pending::<()>().await;
            });
            cx.use_effect(move || {
                let _ = (count.get(), slice.get());
            });
            cx.vstack(move |cx| {
                cx.reactive_text(move || format!("{} {} {:?}", double.get(), total.get(), query.state()));
                cx.button("Add").on_tap(move || {
                    // A slice selected while the screen is used belongs to it too.
                    let _ = shared.select(|value| *value + 1);
                });
            })
        });
        open
    });
    rt.flush_mutations();
    let tap = rt.nodes().find_map(|(_, n)| n.event_handlers.get(&EventKind::Tap).copied()).unwrap();
    assert!(rt.dispatch_event(tap, EventPayload::Empty));
    assert_eq!((rt.store_count(), rt.live_tasks()), (2, 1));
    assert!(rt.signal_count() > 5);
    #[cfg(debug_assertions)]
    assert_eq!(rt.store_snapshots().iter().map(|s| s.selector_count).sum::<usize>(), 3);

    open.set(Vec::new());
    rt.flush_mutations();
    assert_eq!(rt.node_count(), 1, "only the container is left");
    assert_eq!(rt.signal_count(), 1, "only `open` is left");
    assert_eq!(rt.store_count(), 1, "only the shared store is left");
    assert_eq!(rt.live_tasks(), 0);
    assert!(dropped.get(), "the task was dropped, not left waiting");
    #[cfg(debug_assertions)]
    assert_eq!(rt.store_snapshots()[0].selector_count, 0);
    rt.dispatch_lifecycle(LifecycleEvent::Background);
    assert_eq!(lifecycle.get(), 0);
    assert!(!rt.dispatch_event(tap, EventPayload::Empty), "a tap on the way in finds nothing");
    #[cfg(debug_assertions)]
    assert_eq!(rt.hot_signal_count(), 1);
}

#[test]
fn what_arrives_after_the_child_went_is_ignored() {
    let mut rt = Runtime::new();
    type Kept = (Signal<i32>, Store<Cart>);
    let kept: Rc<Cell<Option<Kept>>> = Rc::default();
    let out = Rc::clone(&kept);
    let open = rt.build(|cx| {
        let open = cx.use_state(vec![1]);
        cx.keyed(ContainerKind::VStack, move || open.get(), move |cx, _: &i32| {
            let count = cx.use_state(1);
            let cart = cx.create_store::<Cart>(0);
            out.set(Some((count, cart)));
            cx.text("screen").on_appear(move || cart.dispatch(100))
        });
        open
    });
    rt.flush_mutations();
    let (count, cart) = kept.take().unwrap();
    assert_eq!(cart.with_state(|total| *total), 100);
    open.set(Vec::new());
    rt.flush_mutations();

    count.set(2);
    count.update(|n| *n += 1);
    assert!(!count.set_if_changed(9));
    cart.dispatch(5);
    assert_eq!(rt.advance_clock(100).len(), 1, "the delay was still scheduled");
    assert_eq!(rt.flush_mutations(), []);
}

#[test]
fn a_frame_loop_ends_with_the_child_that_started_it() {
    let mut rt = Runtime::new();
    let frames = Rc::new(Cell::new(0));
    let counted = Rc::clone(&frames);
    let open = rt.build(|cx| {
        let open = cx.use_state(vec![1]);
        cx.keyed(ContainerKind::VStack, move || open.get(), move |cx, _: &i32| {
            let progress = cx.use_state(0);
            let counted = Rc::clone(&counted);
            cx.button("Play").on_tap(move || {
                let counted = Rc::clone(&counted);
                frame_loop(move |_| {
                    progress.set(progress.get_untracked() + 1);
                    counted.set(counted.get() + 1);
                    true
                });
            })
        });
        open
    });
    rt.flush_mutations();
    let tap = rt.nodes().find_map(|(_, n)| n.event_handlers.get(&EventKind::Tap).copied()).unwrap();
    rt.dispatch_event(tap, EventPayload::Empty);
    rt.flush_mutations();
    rt.advance_clock(16);
    assert_eq!(frames.get(), 1);
    open.set(Vec::new());
    rt.flush_mutations();
    rt.advance_clock(16);
    rt.advance_clock(16);
    assert_eq!(frames.get(), 1);
    assert_eq!(rt.clock().pending_count(), 0, "the display can idle again");
}

#[test]
fn the_store_of_an_earlier_child_is_found_again() {
    let mut rt = Runtime::new();
    let open = rt.build(|cx| {
        let open = cx.use_state(vec![7]);
        cx.keyed(ContainerKind::VStack, move || open.get(), |cx, start: &u32| {
            cx.create_store::<Cart>(*start);
            cx.text("screen")
        });
        open
    });
    assert_eq!(rt.use_store::<Cart>().with_state(|n| *n), 7);
    open.set(vec![7, 8]);
    rt.flush_mutations();
    assert_eq!(rt.use_store::<Cart>().with_state(|n| *n), 8);
    open.set(vec![7]);
    rt.flush_mutations();
    assert_eq!(rt.use_store::<Cart>().with_state(|n| *n), 7);
    open.set(Vec::new());
    rt.flush_mutations();
    assert!(rt.try_use_store::<Cart>().is_none());
}

#[test]
fn a_container_inside_a_child_goes_with_it() {
    fn section<'a>(cx: &'a mut UiContext<'_>, rows: Signal<Vec<i32>>) -> NodeBuilder<'a> {
        cx.keyed(ContainerKind::VStack, move || rows.get(), |cx, _: &i32| {
            let _ = cx.use_state(0);
            cx.text("row")
        })
    }
    let mut rt = Runtime::new();
    let (open, rows, host) = rt.build(|cx| {
        let open = cx.use_state(vec![1]);
        let rows = cx.use_state(vec![1, 2]);
        let host = cx.keyed(ContainerKind::VStack, move || open.get(), move |cx, _: &i32| section(cx, rows)).id();
        (open, rows, host)
    });
    rt.flush_mutations();
    assert_eq!(rt.signal_count(), 4);
    rows.update(|rows| rows.push(3));
    rt.flush_mutations();
    assert_eq!(rt.signal_count(), 5);

    // Both change in one flush: the inner container is gone before its keys are read again.
    rows.update(|rows| rows.push(4));
    open.set(Vec::new());
    rt.flush_mutations();
    assert_eq!((rt.signal_count(), rt.node_count()), (2, 1));

    open.set(vec![1]);
    rt.flush_mutations();
    assert_eq!(rt.signal_count(), 6);
    rt.remove_node(host);
    rt.flush_mutations();
    assert_eq!((rt.signal_count(), rt.node_count()), (2, 0), "removing the outer container ends them all");
}

#[allow(deprecated)]
#[test]
fn a_lazy_row_belongs_to_the_screen_its_list_is_on() {
    let mut rt = Runtime::new();
    let open = rt.build(|cx| {
        let open = cx.use_state(vec![1]);
        cx.keyed(ContainerKind::VStack, move || open.get(), |cx, _: &i32| {
            cx.lazy_list(10, |cx, index| {
                let _ = cx.use_state(index);
                cx.text("row").id()
            })
        });
        open
    });
    rt.flush_mutations();
    let list = rt.nodes().find(|(_, n)| n.lazy_item_count.is_some()).map(|(id, _)| id).unwrap();
    rt.build_lazy_item(list, 3).unwrap();
    assert_eq!(rt.signal_count(), 2);
    open.set(Vec::new());
    rt.flush_mutations();
    assert_eq!(rt.signal_count(), 1);
}

#[test]
fn the_keyboard_goes_away_unless_something_else_asks_for_the_focus() {
    let mut rt = Runtime::new();
    let open = rt.build(|cx| {
        let text = cx.use_state(String::new());
        let open = cx.use_state(false);
        cx.vstack(move |cx| {
            // From a closure that runs inside the flush.
            cx.use_effect(move || {
                if open.get() {
                    dismiss_keyboard();
                }
            });
            cx.text_input(text);
        });
        open
    });
    let input = rt.nodes().find(|(_, n)| n.kind == WidgetKind::TextInput).map(|(id, _)| id).unwrap();
    rt.focus(input);
    rt.flush_mutations();
    assert_eq!(rt.focused_node(), Some(input));
    open.set(true);
    assert_eq!(rt.flush_mutations(), [MutationOp::SetFocus { id: None }]);
    assert_eq!(rt.focused_node(), None);
    assert_eq!(rt.flush_mutations(), []);

    dismiss_keyboard();
    rt.focus(input);
    assert_eq!(rt.flush_mutations(), [MutationOp::SetFocus { id: Some(input) }]);
}

#[test]
fn an_inert_subtree_still_hears_what_nobody_did() {
    let mut rt = Runtime::new();
    let heard = Rc::new(Cell::new(0));
    let (covered, handlers) = rt.build(|cx| {
        let covered = cx.use_state(true);
        let mut handlers = Vec::new();
        cx.vstack(|cx| {
            cx.vstack(|cx| {
                let hear = |mut node: NodeBuilder<'_>, events: &[EventKind]| {
                    for &event in events {
                        let heard = Rc::clone(&heard);
                        node = node.on_event(event, move |_| heard.set(heard.get() + 1));
                    }
                    node.id()
                };
                let typed = cx.create_signal(String::new());
                handlers.push(hear(cx.view(|_| {}), &[EventKind::Tap, EventKind::LongPress, EventKind::Swipe]));
                let field = [EventKind::Submit, EventKind::FocusChanged, EventKind::TextChanged];
                handlers.push(hear(cx.text_input(typed), &field));
                handlers.push(hear(cx.scroll_view(ScrollAxis::Vertical, |_| {}), &[EventKind::Scroll]));
            });
        })
        .reactive(move |patch| patch.set_inert(covered.get()));
        (covered, handlers)
    });
    let ids: Vec<_> = handlers.iter().flat_map(|id| rt.get_node(*id).unwrap().event_handlers.values().copied()).collect();
    let delivered = |rt: &mut Runtime| ids.iter().filter(|id| rt.dispatch_event(**id, EventPayload::Empty)).count();
    assert_eq!((delivered(&mut rt), heard.get()), (3, 3), "focus, scroll and text");
    covered.set(false);
    rt.flush_mutations();
    assert_eq!((delivered(&mut rt), heard.get()), (7, 10));
}

#[test]
fn query_load_with_retry_retries_on_virtual_clock_and_cancels_when_screen_leaves() {
    use scion_core::{Query, QueryState};

    let mut rt = Runtime::new();
    let attempts = Rc::new(Cell::new(0u32));
    let attempts_cb = Rc::clone(&attempts);
    let (screens, query) = rt.build(|cx| {
        let screens = cx.use_state(vec![1u32]);
        let holder: Rc<std::cell::RefCell<Option<Query<u32>>>> = Rc::new(std::cell::RefCell::new(None));
        let h = Rc::clone(&holder);
        cx.keyed(ContainerKind::VStack, move || screens.get(), move |cx, _| {
            let q = Query::<u32>::create(cx);
            *h.borrow_mut() = Some(q);
            let count = Rc::clone(&attempts_cb);
            q.load_with_retry(cx, 2, 100, move || {
                let n = count.get() + 1;
                count.set(n);
                async move {
                    if n < 3 {
                        Err("transient")
                    } else {
                        Ok(42u32)
                    }
                }
            });
            cx.view(|_| {})
        });
        let q = holder.borrow().unwrap();
        (screens, q)
    });

    rt.flush_mutations();
    assert_eq!(attempts.get(), 1);
    assert_eq!(rt.enter(|| query.state_untracked()), QueryState::Loading);

    // Retry 1 after 100ms.
    rt.advance_clock(100);
    rt.flush_mutations();
    assert_eq!(attempts.get(), 2);

    // Retry 2 after 200ms -> succeeds.
    rt.advance_clock(200);
    rt.flush_mutations();
    assert_eq!(attempts.get(), 3);
    assert_eq!(rt.enter(|| query.state_untracked()), QueryState::Ready(42));

    // Popping a screen cancels an in-flight retry before its timer fires.
    let cancel_attempts = Rc::new(Cell::new(0u32));
    let mut rt2 = Runtime::new();
    let c_cb = Rc::clone(&cancel_attempts);
    let screens2 = rt2.build(|cx| {
        let screens = cx.use_state(vec![1u32]);
        cx.keyed(ContainerKind::VStack, move || screens.get(), move |cx, _| {
            let q = Query::<u32>::create(cx);
            let count = Rc::clone(&c_cb);
            q.load_with_retry(cx, 3, 100, move || {
                count.set(count.get() + 1);
                async { Err::<u32, _>("offline") }
            });
            cx.view(|_| {})
        });
        screens
    });
    rt2.flush_mutations();
    assert_eq!(cancel_attempts.get(), 1);
    assert_eq!(rt2.live_tasks(), 1);
    screens2.set(vec![]);
    rt2.flush_mutations();
    assert_eq!(rt2.live_tasks(), 0, "popped screen cancelled its in-flight retry");
    rt2.advance_clock(1000);
    rt2.flush_mutations();
    assert_eq!(cancel_attempts.get(), 1, "cancelled retry never ran again");
    let _ = screens;
}
