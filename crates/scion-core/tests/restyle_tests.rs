//! A switch between light and dark builds the app again and keeps what the user was doing.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use scion_core::{
    Appearance, Bloc, ContainerKind, Dimension, Effect, Insets, LaunchReason, NodeId, Runtime, Selector, Signal, StateSnapshot,
    Store, StoreId, StoreObserver, UiContext, Viewport, after_ms, frame_loop,
};

const LIGHT: u32 = 0xFFFF_FFFF;
const DARK: u32 = 0x0000_00FF;

struct Cart;

impl Bloc for Cart {
    type State = Vec<String>;
    type Event = String;

    fn reduce(items: &mut Self::State, item: String) -> Effect<String> {
        items.push(item);
        Effect::none()
    }
}

/// What a user leaves behind in a small app: open screens, a draft on each, a cart.
#[derive(Clone, Copy)]
struct App {
    screens: Signal<Vec<u32>>,
    cart: Store<Cart>,
    in_cart: Selector<usize>,
    label: Signal<String>,
    canvas: NodeId,
}

type Drafts = Rc<RefCell<Vec<(u32, Signal<String>)>>>;

fn app(rt: &mut Runtime, drafts: &Drafts) -> App {
    drafts.borrow_mut().clear();
    let drafts = Rc::clone(drafts);
    rt.build(|cx| {
        let fill = if cx.viewport().dark_mode { DARK } else { LIGHT };
        let screens = cx.use_state(vec![1]);
        let cart = cx.create_store::<Cart>(Vec::new());
        let in_cart = cart.select(Vec::len);
        let label = cx.use_derived(move || format!("{} open, {} in the cart, on {fill:08X}", screens.with(Vec::len), in_cart.get()));
        let canvas = cx
            .screen(move |cx| {
                cx.keyed(ContainerKind::ZStack, move || screens.get(), move |cx, id: &u32| {
                    let draft = cx.use_state(String::new());
                    drafts.borrow_mut().push((*id, draft));
                    cx.text_input(draft)
                });
            })
            .background(fill)
            .id();
        App { screens, cart, in_cart, label, canvas }
    })
}

/// What a host does when the system switches.
fn switch(rt: &mut Runtime, dark: bool, build: impl FnOnce(&mut Runtime)) {
    rt.set_viewport(Viewport { dark_mode: dark, ..rt.viewport() });
    assert!(rt.needs_restyle());
    let mut next = rt.successor();
    build(&mut next);
    next.adopt_mounted_from(rt);
    *rt = next;
    rt.flush_mutations();
}

fn draft_of(drafts: &Drafts, screen: u32) -> Signal<String> {
    drafts.borrow().iter().find(|(id, _)| *id == screen).expect("the screen is open").1
}

#[test]
fn a_switch_keeps_the_route_the_drafts_and_the_stores() {
    let mut rt = Runtime::new();
    let drafts = Drafts::default();
    let first = app(&mut rt, &drafts);
    rt.flush_mutations();
    first.screens.update(|open| open.push(2));
    rt.flush_mutations();
    draft_of(&drafts, 1).set("behind".into());
    draft_of(&drafts, 2).set("half a sentence".into());
    first.cart.dispatch("socks".into());
    rt.flush_mutations();
    let before = (rt.signal_count(), rt.store_count(), rt.node_count());

    for dark in [true, false, true, false, true] {
        let mut now = None;
        switch(&mut rt, dark, |rt| now = Some(app(rt, &drafts)));
        let now = now.unwrap();
        assert_eq!(now.screens.get_untracked(), [1, 2], "both screens are open");
        assert_eq!(draft_of(&drafts, 1).get_untracked(), "behind");
        assert_eq!(draft_of(&drafts, 2).get_untracked(), "half a sentence");
        assert_eq!((now.screens, now.cart), (first.screens, first.cart), "a handle that something kept is still good");
        let fill = if dark { DARK } else { LIGHT };
        assert_eq!(rt.get_node(now.canvas).unwrap().background.color_rgba, fill, "in the new colors");
        assert_eq!(now.label.get_untracked(), format!("2 open, 1 in the cart, on {fill:08X}"), "and worked out again");
        assert_eq!((rt.signal_count(), rt.store_count(), rt.node_count()), before, "nothing piles up");
    }

    // The new tree listens: to the store, to the signals, and to the end of a screen.
    first.cart.dispatch("shoes".into());
    rt.flush_mutations();
    assert_eq!((first.in_cart.get_untracked(), first.label.get_untracked().as_str()), (2, "2 open, 2 in the cart, on 000000FF"));
    first.screens.set(vec![1]);
    rt.flush_mutations();
    assert_eq!(rt.signal_count(), before.0 - 1, "a screen that closes takes its draft with it");
}

#[test]
fn a_rebuild_the_app_asks_for_starts_over() {
    let mut rt = Runtime::new();
    let drafts = Drafts::default();
    let old = app(&mut rt, &drafts);
    rt.flush_mutations();
    old.cart.dispatch("socks".into());
    old.screens.set(vec![1, 2]);
    rt.flush_mutations();

    assert!(!rt.needs_restyle());
    let mut next = rt.successor();
    let fresh = app(&mut next, &drafts);
    assert_eq!(fresh.screens.get_untracked(), [1]);
    assert!(fresh.cart.state().is_empty());
}

#[test]
fn a_screen_that_was_not_open_at_the_switch_finds_its_state_when_it_opens() {
    fn tabs(rt: &mut Runtime, notes: &Drafts) -> Signal<Vec<u32>> {
        notes.borrow_mut().clear();
        let notes = Rc::clone(notes);
        rt.build(move |cx| {
            // A tab host builds only the tab that is open; the others are there once they were visited.
            let shown = cx.use_state(vec![0]);
            cx.keyed(ContainerKind::ZStack, move || shown.get(), move |cx, tab: &u32| {
                let note = cx.use_state(String::new());
                notes.borrow_mut().push((*tab, note));
                cx.text_input(note)
            });
            shown
        })
    }
    let mut rt = Runtime::new();
    let notes = Drafts::default();
    let shown = tabs(&mut rt, &notes);
    rt.flush_mutations();
    shown.set(vec![0, 1]);
    rt.flush_mutations();
    draft_of(&notes, 1).set("kept".into());

    // The host starts with the open tab alone, as `RouterHost` does.
    rt.set_viewport(Viewport { dark_mode: true, ..rt.viewport() });
    let mut next = rt.successor();
    shown.set(vec![0]);
    tabs(&mut next, &notes);
    next.flush_mutations();
    assert_eq!(notes.borrow().len(), 1);
    shown.set(vec![0, 1]);
    next.flush_mutations();
    assert_eq!(draft_of(&notes, 1).get_untracked(), "kept");
}

#[test]
fn what_the_new_tree_does_not_ask_for_is_disposed() {
    fn build(rt: &mut Runtime) -> Signal<i32> {
        rt.build(|cx| {
            let taps = cx.use_state(0);
            if !cx.viewport().dark_mode {
                // Only the light screen has a hint, and what belongs to it.
                let hint = cx.use_state(String::from("Tap the sun"));
                cx.create_store::<Cart>(Vec::new());
                cx.reactive_text(move || hint.get());
            }
            cx.button("+1").on_tap(move || taps.update(|n| *n += 1));
            taps
        })
    }
    let mut rt = Runtime::new();
    let taps = build(&mut rt);
    rt.flush_mutations();
    taps.set(3);
    assert_eq!((rt.signal_count(), rt.store_count()), (2, 1));
    switch(&mut rt, true, |rt| {
        build(rt);
    });
    assert_eq!((rt.signal_count(), rt.store_count()), (1, 0));
    assert_eq!(taps.get_untracked(), 3);
}

#[test]
fn what_the_builder_starts_runs_once_however_often_the_appearance_switches() {
    let frames = Rc::new(Cell::new(0));
    let polls = Rc::new(Cell::new(0));
    let build = |rt: &mut Runtime| {
        let (frames, polls) = (Rc::clone(&frames), Rc::clone(&polls));
        rt.build(move |cx: &mut UiContext<'_>| {
            cx.screen(|_| {});
            frame_loop(move |_| {
                frames.set(frames.get() + 1);
                true
            });
            cx.spawn(async move {
                loop {
                    polls.set(polls.get() + 1);
                    scion_core::sleep_ms(1_000).await;
                }
            });
        });
    };
    let mut rt = Runtime::new();
    build(&mut rt);
    rt.flush_mutations();
    for dark in [true, false, true] {
        switch(&mut rt, dark, build);
    }
    assert_eq!(rt.live_tasks(), 1);
    assert_eq!(rt.clock().pending_count(), 2, "one frame loop and one wait");
    frames.set(0);
    polls.set(0);
    rt.advance_clock(1_000);
    rt.flush_mutations();
    assert_eq!((frames.get(), polls.get()), (1, 1));
}

#[test]
fn a_store_still_hears_what_was_on_its_way() {
    struct Later;
    impl Bloc for Later {
        type State = Vec<u8>;
        type Event = u8;
        fn reduce(seen: &mut Vec<u8>, event: u8) -> Effect<u8> {
            seen.push(event);
            if event == 1 { Effect::delay(500, 2) } else { Effect::none() }
        }
    }
    let build = |rt: &mut Runtime| {
        rt.build(|cx| {
            cx.screen(|_| {});
            cx.create_store::<Later>(Vec::new())
        })
    };
    let mut rt = Runtime::new();
    let store = build(&mut rt);
    rt.flush_mutations();
    store.dispatch(1);
    switch(&mut rt, true, |rt| {
        build(rt);
    });
    rt.advance_clock(500);
    assert_eq!(store.state(), [1, 2]);
}

/// The user chose light and the system is dark. Everything the host reports says dark.
#[test]
fn an_app_with_its_own_appearance_is_not_built_again_for_the_systems() {
    let dark = Viewport { dark_mode: true, ..Viewport::default() };
    let mut rt = Runtime::with_viewport(dark);
    rt.set_appearance(Appearance::Light);
    rt.build(|cx| {
        assert!(!cx.viewport().dark_mode);
        cx.screen(|_| {});
    });
    rt.flush_mutations();
    for keyboard_height in [0.0, 120.0, 336.0] {
        rt.set_viewport(Viewport { keyboard_height, ..dark });
        assert!(!rt.needs_restyle(), "the keyboard is not an appearance");
        assert!(!rt.viewport().dark_mode);
    }
    assert_eq!(rt.viewport().keyboard_height, 336.0, "the rest of the viewport arrives");
    // iOS reports the keyboard and the text size on their own.
    rt.set_viewport(Viewport { keyboard_height: 0.0, ..rt.host_viewport() });
    assert!(rt.host_viewport().dark_mode, "the system is dark as before");

    // Built again after the user went back to the system's, it finds the one the system has.
    let mut next = rt.successor();
    next.set_appearance(Appearance::System);
    assert!(next.viewport().dark_mode);
}

/// A row whose height was computed from the text size kept it when somebody changed that with the screen open: the text grew,
/// and the row cut it off.
#[test]
fn a_new_text_size_builds_the_tree_again_over_its_state() {
    let build = |rt: &mut Runtime| {
        rt.build(|cx| {
            let height = 44.0 * cx.viewport().font_scale;
            let name = cx.use_state(String::new());
            (name, cx.view(|_| {}).height(height).id())
        })
    };
    let mut rt = Runtime::new();
    rt.set_viewport(Viewport { font_scale: 1.5, ..rt.viewport() });
    assert!(!rt.needs_restyle(), "there is no tree yet");
    let (name, row) = build(&mut rt);
    assert_eq!(rt.get_node(row).unwrap().layout.height, Dimension::Px(66.0));
    rt.flush_mutations();
    name.set("Ada".into());

    rt.set_viewport(Viewport { font_scale: 2.0, ..rt.viewport() });
    assert!(rt.needs_restyle());
    let mut next = rt.successor();
    let (kept, row) = build(&mut next);
    assert!(next.adopt_mounted_from(&rt), "in the views that are there");
    assert_eq!((kept, kept.get_untracked().as_str()), (name, "Ada"));
    assert_eq!(next.get_node(row).unwrap().layout.height, Dimension::Px(88.0));
    // Once, and not for what a phone reports all the time.
    next.set_viewport(Viewport { keyboard_height: 336.0, width: 320.0, ..next.viewport() });
    assert!(!next.needs_restyle());
}

#[test]
fn a_closure_that_reads_the_viewport_runs_again_when_it_changes_and_only_then() {
    let mut rt = Runtime::new();
    let runs = Rc::new(Cell::new(0));
    let counted = Rc::clone(&runs);
    let (follows, bar) = rt.build(|cx| {
        let follows = cx.use_state(true);
        let bar = cx
            .view(|_| {})
            .reactive(move |patch| {
                counted.set(counted.get() + 1);
                let bottom = if follows.get() { patch.viewport().keyboard_height } else { 10.0 };
                patch.set_padding(Insets { bottom, ..Insets::ZERO });
            })
            .id();
        cx.view(|_| {}).reactive(|patch| patch.set_opacity(1.0));
        (follows, bar)
    });
    rt.flush_mutations();
    rt.clear_layout_dirty();
    let padding = |rt: &Runtime| rt.get_node(bar).unwrap().layout.padding.bottom;
    let keyboard = |rt: &mut Runtime, keyboard_height| {
        rt.set_viewport(Viewport { keyboard_height, ..rt.viewport() });
        rt.flush_mutations();
    };
    keyboard(&mut rt, 336.0);
    assert_eq!(padding(&rt), 336.0, "the keyboard came up");
    keyboard(&mut rt, 0.0);
    assert_eq!(padding(&rt), 0.0, "and went");

    follows.set(false);
    rt.flush_mutations();
    let settled = runs.get();
    keyboard(&mut rt, 336.0);
    assert_eq!((padding(&rt), runs.get()), (10.0, settled), "it no longer reads it");
}

/// How many subscriptions there are now, and the most there were at once.
#[derive(Clone, Default)]
struct Count(Rc<Cell<(u32, u32)>>);

struct Subscription(Count);

impl Subscription {
    fn new(count: &Count) -> Self {
        let (now, most) = count.0.get();
        count.0.set((now + 1, most.max(now + 1)));
        Self(count.clone())
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        let (now, most) = self.0.0.get();
        self.0.0.set((now - 1, most));
    }
}

/// An app with a subscription of its own, one of a container and one of each open screen. In the dark
/// it has a node more, so its containers do not get the ids they have in the light.
fn subscribed(rt: &mut Runtime, [app, container, screen]: &[Count; 3]) -> Signal<Vec<u32>> {
    let (app, container, screen) = (app.clone(), container.clone(), screen.clone());
    rt.build(move |cx| {
        let open = cx.use_state(vec![1]);
        let dark = cx.viewport().dark_mode;
        cx.own(Subscription::new(&app));
        cx.screen(move |cx| {
            if dark {
                cx.text("Good night");
            }
            cx.own(Subscription::new(&container));
            cx.keyed(ContainerKind::ZStack, move || open.get(), move |cx, _: &u32| {
                cx.own(Subscription::new(&screen));
                cx.text("a map that follows the user")
            });
        });
        open
    })
}

/// A kept screen is in another container than before. Taken for something inside the screen, the new
/// container would be given what the screen owns, and it stays when the screen is closed.
#[test]
fn what_a_screen_owns_after_a_switch_ends_with_the_screen() {
    let counts = <[Count; 3]>::default();
    let mut rt = Runtime::new();
    let open = subscribed(&mut rt, &counts);
    rt.flush_mutations();
    switch(&mut rt, true, |rt| {
        subscribed(rt, &counts);
    });
    assert_eq!(counts[2].0.get().0, 1);
    open.set(Vec::new());
    rt.flush_mutations();
    assert_eq!(counts.map(|count| count.0.get().0), [1, 1, 0], "the screen's is gone and the others are not");
}

#[test]
fn a_subscription_ends_before_the_builder_makes_the_next() {
    let counts = <[Count; 3]>::default();
    let mut rt = Runtime::new();
    subscribed(&mut rt, &counts);
    rt.flush_mutations();
    for dark in [true, false, true] {
        switch(&mut rt, dark, |rt| {
            subscribed(rt, &counts);
        });
    }
    assert_eq!(counts.map(|count| count.0.get()), [(1, 1); 3]);
}

#[test]
fn a_kept_screen_still_takes_its_timers_and_handlers_along() {
    let ran = Rc::new(RefCell::new(Vec::new()));
    let build = |rt: &mut Runtime| {
        let ran = Rc::clone(&ran);
        rt.build(move |cx| {
            let open = cx.use_state(vec![1]);
            cx.keyed(ContainerKind::ZStack, move || open.get(), move |cx, _: &u32| {
                let (heard, late) = (Rc::clone(&ran), Rc::clone(&ran));
                cx.on_launch(move |_| heard.borrow_mut().push("launch"));
                after_ms(100, move || late.borrow_mut().push("timer"));
                cx.text("screen")
            });
            open
        })
    };
    let mut rt = Runtime::new();
    let open = build(&mut rt);
    rt.flush_mutations();
    switch(&mut rt, true, |rt| {
        build(rt);
    });
    rt.dispatch_launch(LaunchReason::User);
    assert_eq!(*ran.borrow(), ["launch"], "the one of the new tree");
    open.set(Vec::new());
    rt.flush_mutations();
    assert_eq!(rt.clock().pending_count(), 0, "neither the timer from before the switch nor the one from after");
    rt.dispatch_launch(LaunchReason::User);
    rt.advance_clock(1_000);
    assert_eq!(*ran.borrow(), ["launch"]);
}

/// Three deep: a flow, its tabs, and the screens of each tab.
#[test]
fn a_tab_that_waits_ends_with_the_flow_around_it_and_takes_its_screens_along() {
    fn build(rt: &mut Runtime, tabs_of: &Rc<Cell<Option<Signal<Vec<u32>>>>>) -> Signal<Vec<u32>> {
        let tabs_of = Rc::clone(tabs_of);
        rt.build(move |cx| {
            let flows = cx.use_state(vec![0]);
            cx.keyed(ContainerKind::ZStack, move || flows.get(), move |cx, _: &u32| {
                let tabs = cx.use_state(vec![0]);
                tabs_of.set(Some(tabs));
                cx.keyed(ContainerKind::ZStack, move || tabs.get(), |cx, _: &u32| {
                    cx.keyed(ContainerKind::ZStack, || vec![0], |cx, _: &u32| {
                        let draft = cx.use_state(String::new());
                        cx.create_store::<Cart>(Vec::new());
                        cx.text_input(draft)
                    })
                })
            });
            flows
        })
    }
    let tabs_of = Rc::new(Cell::new(None));
    let mut rt = Runtime::new();
    let flows = build(&mut rt, &tabs_of);
    let tabs = tabs_of.get().unwrap();
    tabs.set(vec![0, 1]);
    rt.flush_mutations();

    rt.set_viewport(Viewport { dark_mode: true, ..rt.viewport() });
    let mut next = rt.successor();
    tabs.set(vec![0]);
    build(&mut next, &tabs_of);
    next.flush_mutations();
    assert_eq!((next.signal_count(), next.store_count()), (4, 2), "the second tab waits with its draft and its store");
    flows.set(Vec::new());
    next.flush_mutations();
    assert_eq!((next.signal_count(), next.store_count()), (1, 0));
}

#[test]
fn an_observer_the_builder_adds_hears_each_event_once() {
    struct Audit(Rc<Cell<u32>>);
    impl StoreObserver for Audit {
        fn on_event(&mut self, _: StoreId, _: &str, _: &dyn Any) {
            self.0.set(self.0.get() + 1);
        }
    }
    let heard = Rc::new(Cell::new(0));
    let build = |rt: &mut Runtime| {
        let audit = Audit(Rc::clone(&heard));
        rt.build(|cx| {
            cx.add_store_observer(audit);
            cx.screen(|_| {});
            cx.create_store::<Cart>(Vec::new())
        })
    };
    let mut rt = Runtime::new();
    let cart = build(&mut rt);
    rt.flush_mutations();
    for dark in [true, false] {
        switch(&mut rt, dark, |rt| {
            build(rt);
        });
    }
    cart.dispatch("socks".into());
    assert_eq!(heard.get(), 1);
}

/// An app restores what was saved in its builder, and the builder runs again at a switch.
#[test]
fn a_switch_does_not_bring_an_old_snapshot_back() {
    let mut saved = StateSnapshot::new();
    saved.insert("cart", "socks");
    let build = |rt: &mut Runtime| {
        let cart = rt.create_store::<Cart>(Vec::new());
        rt.persist_store("cart", cart, |items| items.join(","), |raw| Some(raw.split(',').map(String::from).collect()));
        rt.restore_state(&saved);
        rt.build(|cx| cx.screen(|_| {}).id());
        cart
    };
    let mut rt = Runtime::new();
    let cart = build(&mut rt);
    rt.flush_mutations();
    cart.dispatch("shoes".into());
    assert!(!rt.is_restyling());
    switch(&mut rt, true, |rt| {
        assert!(rt.is_restyling(), "for what the builder restores by itself");
        build(rt);
    });
    assert!(!rt.is_restyling());
    assert_eq!(cart.state(), ["socks", "shoes"]);
    assert_eq!(rt.snapshot_state(|_| None).get("cart"), Some("socks,shoes"), "and it is still saved");

    let mut again = rt.successor();
    assert_eq!(build(&mut again).state(), ["socks"], "an app that starts over starts from what was saved");
}

/// The builder may change what it has just made. It is built again over a value that nobody had changed, and may do it then as
/// well: a list of payments that is brought up to the new day, and is counted up for it.
#[test]
fn a_builder_changes_what_it_made_when_it_is_built_again_as_well() {
    /// How a number is kept, what it starts from in the first tree and in the second, what somebody made of it between, and
    /// what it is once the second builder has counted it up.
    type Case = (&'static str, fn(&UiContext<'_>, Signal<i32>), [i32; 2], Option<i32>, i32);
    let cases: [Case; 5] = [
        ("restored, and nobody touched it", |cx, n| cx.restores(n), [5, 5], None, 6),
        ("over a suggestion, and nobody chose", |cx, n| cx.restores_over(n), [5, 7], None, 8),
        ("what was chosen is what it starts from by now", |cx, n| cx.restores(n), [5, 7], Some(7), 8),
        ("restored, and somebody changed it", |cx, n| cx.restores(n), [5, 5], Some(9), 10),
        ("not restored", |_, _| {}, [5, 5], None, 6),
    ];
    for (name, keep, [first, second], chosen, expected) in cases {
        for is_in_an_effect in [false, true] {
            let build = |rt: &mut Runtime, start: i32, is_counted: bool| {
                let n = rt.build(|cx| {
                    let n = cx.use_state(start);
                    keep(cx, n);
                    if is_counted && is_in_an_effect {
                        cx.use_effect(move || n.update(|n| *n += 1));
                    } else if is_counted {
                        n.update(|n| *n += 1);
                    }
                    cx.view(|_| {});
                    n
                });
                rt.flush_mutations();
                n
            };
            let mut rt = Runtime::new();
            let n = build(&mut rt, first, false);
            if let Some(chosen) = chosen {
                n.set(chosen);
            }
            switch(&mut rt, true, |rt| _ = build(rt, second, true));
            // The first run of an effect leaves alone what somebody had chosen and got back.
            let expected = if is_in_an_effect && chosen == Some(9) { 9 } else { expected };
            assert_eq!(n.get_untracked(), expected, "{name}, in an effect: {is_in_an_effect}");
        }
    }
}
