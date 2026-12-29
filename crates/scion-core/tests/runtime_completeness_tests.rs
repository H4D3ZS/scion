//! Integration tests for the runtime-completeness primitives: executor-agnostic async tasks +
//! `MainThreadWaker`, the bounded image `ImageCache`/`ImageLoader`, `FocusManager` + keyboard
//! avoidance, and mobile gestures + overlay portals.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use scion_core::{
    ContainerKind,
    Bloc, Effect, EventKind, EventPayload, FocusManager, ImageCache, ImageLoader, MainThreadWaker,
    MockImageFetcher, MutationOp, NodeId, Runtime, ScrollAxis, SwipeDirection, TaskHandle,
    WidgetKind, keyboard_avoidance_offset,
};

// --- Area 1: background Effect::task + MainThreadWaker wakes a Store<B> + Selector<T>. ---

#[derive(Default)]
struct LoaderState {
    value: i32,
    loaded: bool,
}

enum LoaderEvent {
    Load,
    Loaded(i32),
}

struct LoaderBloc;

impl Bloc for LoaderBloc {
    type State = LoaderState;
    type Event = LoaderEvent;

    fn reduce(state: &mut Self::State, event: Self::Event) -> Effect<Self::Event> {
        match event {
            LoaderEvent::Load => Effect::task(|handle: TaskHandle<LoaderEvent>| {
                // Dispatch from a genuinely different OS thread to prove the Send inbox + waker path.
                let worker = std::thread::spawn(move || {
                    handle.dispatch(LoaderEvent::Loaded(42));
                });
                worker.join().expect("worker thread");
            }),
            LoaderEvent::Loaded(v) => {
                state.value = v;
                state.loaded = true;
                Effect::none()
            }
        }
    }
}

struct CountingWaker(Arc<AtomicUsize>);

impl MainThreadWaker for CountingWaker {
    fn wake(&self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn background_task_wakes_main_thread_and_updates_store_and_selector() {
    let mut rt = Runtime::new();
    let wake_count = Arc::new(AtomicUsize::new(0));
    rt.set_waker(Arc::new(CountingWaker(Arc::clone(&wake_count))));

    let store = rt.create_store::<LoaderBloc>(LoaderState::default());
    let selector = store.select(|s| s.value);

    // Dispatching Load spawns the background task (inline executor), which dispatches Loaded back
    // from a worker thread onto the thread-safe inbox and wakes the main thread.
    store.dispatch(LoaderEvent::Load);

    assert!(
        wake_count.load(Ordering::SeqCst) >= 1,
        "background dispatch must wake the main thread"
    );
    assert_eq!(rt.pending_tasks(), 1, "one event should be queued in the inbox");
    assert_eq!(selector.get_untracked(), 0, "selector unchanged before drain");
    store.with_state(|s| assert!(!s.loaded));

    // Draining the inbox on the UI thread reduces the queued event into the store.
    let processed = rt.drain_inbox();
    assert_eq!(processed, 1);
    assert_eq!(rt.pending_tasks(), 0);
    assert_eq!(selector.get_untracked(), 42, "selector reflects background result");
    store.with_state(|s| assert!(s.loaded && s.value == 42));
}

// --- Area 3: ImageCache LRU eviction, in-flight dedup, and stale-NodeId unmount cancellation. ---

#[test]
fn image_cache_evicts_least_recently_used_within_budget() {
    // Budget fits two 40-byte entries but not three.
    let mut cache = ImageCache::new(100);
    cache.insert("a", Arc::new(vec![0u8; 40]));
    cache.insert("b", Arc::new(vec![0u8; 40]));
    // Touch "a" so "b" becomes least-recently-used.
    assert!(cache.get("a").is_some());
    cache.insert("c", Arc::new(vec![0u8; 40]));

    assert!(cache.contains("a"), "recently-used entry retained");
    assert!(!cache.contains("b"), "least-recently-used entry evicted");
    assert!(cache.contains("c"));
    assert!(cache.used_bytes() <= cache.budget_bytes());
    assert_eq!(cache.len(), 2);
}

#[test]
fn image_loader_dedupes_in_flight_and_cancels_unmounted_nodes() {
    // Build three distinct image NodeIds from a runtime arena.
    let mut rt = Runtime::new();
    let (id1, id2, id3) = {
        let mut ids = (NodeId::default(), NodeId::default(), NodeId::default());
        rt.build(|cx| {
            cx.screen(|cx| {
                ids.0 = cx.image(scion_core::ImageSource::Url("u".into())).id();
                ids.1 = cx.image(scion_core::ImageSource::Url("u".into())).id();
                ids.2 = cx.image(scion_core::ImageSource::Url("v".into())).id();
            });
        });
        ids
    };

    let fetcher = Arc::new(
        MockImageFetcher::new()
            .with_response("u", vec![1, 2, 3, 4])
            .with_failure("v", "boom"),
    );
    let mut loader = ImageLoader::new(Arc::clone(&fetcher) as Arc<dyn scion_core::ImageFetcher>);

    // Two nodes request the same URL — only one network fetch is issued.
    loader.request(id1, "u");
    loader.request(id2, "u");
    assert_eq!(fetcher.fetch_count("u"), 1, "in-flight requests deduplicated");

    // A third node requests a failing URL.
    loader.request(id3, "v");

    // Cancel id2 before completions are applied.
    loader.unmount(id2);

    let deliveries = loader.poll_ready();
    // id1 gets the bytes; id2 was unmounted (cancelled); id3 fails.
    let delivered_ok: Vec<NodeId> = deliveries
        .iter()
        .filter(|(_, r)| r.is_ok())
        .map(|(n, _)| *n)
        .collect();
    assert!(delivered_ok.contains(&id1));
    assert!(!delivered_ok.contains(&id2), "unmounted node completion cancelled");
    assert_eq!(loader.state_of(id1), scion_core::ImageLoadState::Ready);
    assert_eq!(loader.state_of(id3), scion_core::ImageLoadState::Failed);
    assert!(loader.cache().contains("u"), "successful fetch cached");
}

// --- Area 4: FocusManager traversal + keyboard-overlap avoidance math. ---

#[test]
fn focus_manager_focus_next_wraps_in_registration_order() {
    let mut rt = Runtime::new();
    let (a, b, c) = {
        let mut ids = (NodeId::default(), NodeId::default(), NodeId::default());
        let sig = rt.create_signal(String::new());
        rt.build(|cx| {
            cx.screen(|cx| {
                ids.0 = cx.text_input(sig).id();
                ids.1 = cx.text_input(sig).id();
                ids.2 = cx.text_input(sig).id();
            });
        });
        ids
    };
    // Mounting registers inputs into focus order.
    let _ = rt.flush_mutations();

    assert_eq!(rt.focused_node(), None);
    assert_eq!(rt.focus_next(), Some(a));
    assert_eq!(rt.focus_next(), Some(b));
    assert_eq!(rt.focus_next(), Some(c));
    assert_eq!(rt.focus_next(), Some(a), "focus_next wraps around");

    rt.focus(b);
    assert_eq!(rt.focused_node(), Some(b));
    rt.blur();
    assert_eq!(rt.focused_node(), None);
}

#[test]
fn focus_manager_unit_traversal_and_keyboard_math() {
    let mut fm = FocusManager::new();
    // Allocate distinct NodeIds via a runtime build.
    let (a, b) = {
        let mut rt = Runtime::new();
        let mut ids = (NodeId::default(), NodeId::default());
        rt.build(|cx| {
            cx.screen(|cx| {
                ids.0 = cx.text("a").id();
                ids.1 = cx.text("b").id();
            });
        });
        ids
    };
    fm.register(a);
    fm.register(b);
    fm.register(a); // duplicate ignored
    assert_eq!(fm.order().len(), 2);
    assert_eq!(fm.focus_next(), Some(a));
    assert_eq!(fm.focus_next(), Some(b));
    assert_eq!(fm.focus_next(), Some(a));
    fm.remove(a);
    assert_eq!(fm.order().len(), 1);

    // Keyboard hidden -> no scroll.
    assert_eq!(keyboard_avoidance_offset(800.0, 852.0, 0.0, 12.0), 0.0);
    // Field already above the keyboard -> no scroll.
    assert_eq!(keyboard_avoidance_offset(300.0, 852.0, 336.0, 12.0), 0.0);
    // Field overlaps the keyboard -> scroll up so bottom + margin clears keyboard top (516).
    let offset = keyboard_avoidance_offset(700.0, 852.0, 336.0, 12.0);
    assert!((offset - (700.0 + 12.0 - 516.0)).abs() < f32::EPSILON);
    assert!(700.0 - offset + 12.0 <= 516.0 + 0.5);
}

// --- Area 4: gestures (long press / swipe / refresh) deliver typed callbacks. ---

fn handler_for(rt: &Runtime, id: NodeId, event: EventKind) -> scion_core::HandlerId {
    rt.get_node(id)
        .and_then(|n| n.event_handlers.get(&event).copied())
        .unwrap_or_else(|| panic!("node has no {event:?} handler"))
}

#[allow(deprecated)]
#[test]
fn gesture_handlers_dispatch_long_press_swipe_and_refresh() {
    let long_pressed = Rc::new(Cell::new(false));
    let swiped = Rc::new(RefCell::new(None::<SwipeDirection>));
    let refreshed = Rc::new(Cell::new(false));

    let mut rt = Runtime::new();
    let (card, list) = {
        let (lp, sw, rf) = (
            Rc::clone(&long_pressed),
            Rc::clone(&swiped),
            Rc::clone(&refreshed),
        );
        let mut ids = (NodeId::default(), NodeId::default());
        rt.build(|cx| {
            cx.screen(|cx| {
                ids.0 = cx
                    .view(|_| {})
                    .on_long_press(move || lp.set(true))
                    .on_swipe(move |dir| *sw.borrow_mut() = Some(dir))
                    .id();
                ids.1 = cx
                    .scroll_view(ScrollAxis::Vertical, |_| {})
                    .on_refresh(move || rf.set(true))
                    .id();
            });
        });
        ids
    };
    let _ = rt.flush_mutations();

    let lp_handler = handler_for(&rt, card, EventKind::LongPress);
    assert!(rt.dispatch_event(lp_handler, EventPayload::Empty));
    assert!(long_pressed.get(), "long-press callback fired");

    let sw_handler = handler_for(&rt, card, EventKind::Swipe);
    assert!(rt.dispatch_event(sw_handler, EventPayload::Swipe(SwipeDirection::Left)));
    assert_eq!(*swiped.borrow(), Some(SwipeDirection::Left));

    let rf_handler = handler_for(&rt, list, EventKind::Refresh);
    assert!(rt.dispatch_event(rf_handler, EventPayload::Empty));
    assert!(refreshed.get(), "refresh callback fired");
}

// --- Area 4: overlay backdrop dismiss + z-order above base route. ---

#[test]
fn overlay_renders_above_base_route_and_dismisses_on_backdrop() {
    let mut rt = Runtime::new();
    let visible = rt.create_signal(true);
    let (screen, overlay) = {
        let mut ids = (NodeId::default(), NodeId::default());
        rt.build(|cx| {
            ids.0 = cx
                .screen(|cx| {
                    cx.text("base content");
                    ids.1 = cx
                        .overlay(visible, true, |cx| {
                            cx.text("Toast");
                        })
                        .id();
                })
                .id();
        });
        ids
    };

    let ops = rt.flush_mutations();
    assert!(
        ops.iter()
            .any(|op| matches!(op, MutationOp::PresentOverlay { id, dismiss_on_backdrop: true } if *id == overlay)),
        "overlay emits PresentOverlay"
    );

    // Z-order: the overlay is the last child of the screen, rendered on top of base content.
    let screen_children = rt.get_node(screen).map(|n| n.children.clone()).unwrap();
    assert_eq!(
        screen_children.last().copied(),
        Some(overlay),
        "overlay is the top-most child"
    );

    // Visible while the signal is true.
    assert!(
        !rt.get_node(overlay)
            .unwrap()
            .resolved_visibility(&rt.viewport())
            .hidden
    );

    // Tapping the backdrop sets visible=false (dismiss_on_backdrop).
    let backdrop = handler_for(&rt, overlay, EventKind::Tap);
    assert!(rt.dispatch_event(backdrop, EventPayload::Click));
    assert!(!visible.get_untracked(), "backdrop tap cleared visibility signal");

    let _ = rt.flush_mutations();
    assert!(
        rt.get_node(overlay)
            .unwrap()
            .resolved_visibility(&rt.viewport())
            .hidden,
        "overlay hidden after backdrop dismiss"
    );

    // WidgetKind sanity: overlay is a container View.
    assert_eq!(rt.get_node(overlay).unwrap().kind, WidgetKind::View);
}

#[test]
fn focus_requested_before_mount_follows_create_view() {
    let mut rt = Runtime::new();
    let text = rt.create_signal(String::new());
    let mut input = NodeId::default();
    rt.build(|cx| {
        cx.screen(|cx| input = cx.text_input(text).id());
    });
    rt.focus(input);
    let ops = rt.flush_mutations();
    let created = ops
        .iter()
        .position(|op| matches!(op, MutationOp::CreateView { id, .. } if *id == input));
    let focused = ops
        .iter()
        .position(|op| matches!(op, MutationOp::SetFocus { id: Some(id) } if *id == input));
    assert!(created.unwrap() < focused.unwrap());
}

/// A shadow, gradient or choice of corners reaches the mounter once, when it changes.
#[test]
fn a_surface_is_sent_when_it_changes() {
    use scion_core::{Corners, Gradient, MutationOp, Runtime, Shadow, SurfaceStyle};

    let sent = |ops: Vec<MutationOp>| -> Vec<SurfaceStyle> {
        ops.into_iter()
            .filter_map(|op| if let MutationOp::SetSurface { surface, .. } = op { Some(*surface) } else { None })
            .collect()
    };
    let mut rt = Runtime::new();
    let raised = rt.create_signal(true);
    let other = rt.create_signal(0);
    rt.build(|cx| {
        cx.view(|_| {}).corners(Corners::TOP).reactive(move |patch| {
            other.get();
            patch.set_shadow(if raised.get() { Shadow::new(0x0000_0033, 4.0, 12.0) } else { Shadow::NONE });
            patch.set_gradient((!raised.get()).then(|| Gradient::linear(90.0, [1, 2])));
        });
        cx.view(|_| {});
    });
    let mounted = sent(rt.flush_mutations());
    assert_eq!(mounted.len(), 1, "a plain box sends none");
    assert_eq!((mounted[0].corners, mounted[0].shadow.is_some()), (Corners::TOP, true));

    other.set(1);
    assert_eq!(sent(rt.flush_mutations()), []);
    raised.set(false);
    let changed = sent(rt.flush_mutations());
    assert_eq!(changed.len(), 1);
    assert!(changed[0].shadow == Some(Shadow::NONE) && changed[0].gradient.is_some());
}

/// A flush starts its tasks first and builds keyed children after that. Nothing else has to happen on the screen
/// for the task of such a child to start: it used to wait for the next touch.
#[test]
fn the_task_of_a_keyed_child_asks_for_the_flush_that_starts_it() {
    let mut rt = Runtime::new();
    let wakes = Arc::new(AtomicUsize::new(0));
    rt.set_waker(Arc::new(CountingWaker(Arc::clone(&wakes))));
    let (open, loaded) = rt.build(|cx| {
        let (open, loaded) = (cx.use_state(Vec::<u8>::new()), cx.use_state(0));
        cx.screen(|cx| {
            cx.keyed(ContainerKind::VStack, move || open.get(), move |cx, key: &u8| {
                let key = i32::from(*key);
                cx.spawn(async move { loaded.set(key) });
                cx.text("child")
            });
        });
        (open, loaded)
    });
    rt.flush_mutations();
    open.set(vec![7]);
    let before = wakes.load(Ordering::SeqCst);
    rt.flush_mutations();
    assert_eq!(loaded.get_untracked(), 0, "this flush had started its tasks already");
    assert!(wakes.load(Ordering::SeqCst) > before, "nobody would flush again");
    rt.flush_mutations();
    assert_eq!(loaded.get_untracked(), 7);
}
