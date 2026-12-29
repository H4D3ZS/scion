//! Accessibility semantics, lifecycle and state snapshots, embedded native content, and nested
//! scrolling.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use scion_core::{
    A11yRole, Bloc, Effect, EventKind, EventPayload, Frame, HandlerId, LifecycleEvent, MutationOp,
    NavigationDecision, NavigationEvent, NavigationPhase, NodeId, Runtime, ScrollAxis,
    ScrollAxisLock, ScrollOwner, SemanticsIssue, SemanticsNode, SemanticsRole, SnapshotError,
    StateSnapshot, Viewport, WebViewConfig, WebViewError, WebViewPolicy, WidgetKind,
};

struct Counter;

#[derive(Clone, Copy, Debug, PartialEq)]
enum CounterEvent {
    Add(i64),
    Lifecycle(LifecycleEvent),
}

#[derive(Clone, Debug, Default, PartialEq)]
struct CounterState {
    total: i64,
    seen: Vec<LifecycleEvent>,
}

impl Bloc for Counter {
    type State = CounterState;
    type Event = CounterEvent;

    fn reduce(state: &mut CounterState, event: CounterEvent) -> Effect<CounterEvent> {
        match event {
            CounterEvent::Add(n) => state.total += n,
            CounterEvent::Lifecycle(event) => state.seen.push(event),
        }
        Effect::none()
    }
}

fn handler(ops: &[MutationOp], node: NodeId, kind: EventKind) -> HandlerId {
    ops.iter()
        .find_map(|op| match op {
            MutationOp::BindEvent {
                id,
                event,
                handler_id,
            } if *id == node && *event == kind => Some(*handler_id),
            _ => None,
        })
        .expect("bound handler")
}

// ---- Semantics ----

#[test]
fn semantics_come_from_explicit_metadata_then_from_the_widget() {
    let mut rt = Runtime::new();
    let (plain, described) = rt.build(|cx| {
        let mut ids = (NodeId::default(), NodeId::default());
        cx.screen(|cx| {
            ids.0 = cx.button("Save").id();
            ids.1 = cx
                .view(|_| {})
                .semantics(
                    SemanticsNode::new(SemanticsRole::Alert)
                        .label("Payment failed")
                        .hint("Opens billing")
                        .disabled(true),
                )
                .id();
        });
        ids
    });

    let implied = rt.get_node(plain).unwrap().semantics();
    assert_eq!(implied.role, Some(SemanticsRole::Button));
    assert_eq!(implied.label.as_deref(), Some("Save"));

    let explicit = rt.get_node(described).unwrap().semantics();
    assert_eq!(explicit.role, Some(SemanticsRole::Alert));
    assert_eq!(explicit.hint.as_deref(), Some("Opens billing"));
    assert!(explicit.disabled);

    let ops = rt.flush_mutations();
    assert!(ops.contains(&MutationOp::SetAccessibility {
        id: described,
        label: Some("Payment failed".into()),
        role: A11yRole::Alert,
        hint: Some("Opens billing".into()),
        disabled: true,
            test_id: None,
    }));
}

#[test]
fn every_semantics_role_survives_the_wire_role() {
    for role in [
        SemanticsRole::Button,
        SemanticsRole::TextInput,
        SemanticsRole::Heading,
        SemanticsRole::Image,
        SemanticsRole::List,
        SemanticsRole::Alert,
        SemanticsRole::Switch,
        SemanticsRole::Checkbox,
        SemanticsRole::Radio,
        SemanticsRole::Slider,
    ] {
        assert_eq!(SemanticsRole::from_a11y(A11yRole::from(role)), Some(role));
    }
}

#[test]
fn semantics_validation_flags_what_a_screen_reader_cannot_use() {
    let unnamed = SemanticsNode::new(SemanticsRole::Button);
    assert_eq!(unnamed.validate(true), Err(SemanticsIssue::MissingLabel));
    assert_eq!(unnamed.validate(false), Ok(()));
    assert_eq!(
        unnamed.clone().label("  ").validate(true),
        Err(SemanticsIssue::MissingLabel)
    );
    assert_eq!(
        unnamed.clone().label("Send").hint("Send").validate(true),
        Err(SemanticsIssue::HintRepeatsLabel)
    );
    assert_eq!(unnamed.label("Send").hint("Sends now").validate(true), Ok(()));
}

#[test]
fn tappable_containers_are_interactive_but_overlay_backdrops_are_not() {
    let mut rt = Runtime::new();
    let visible = rt.create_signal(true);
    let (card, backdrop, label) = rt.build(|cx| {
        let mut ids = (NodeId::default(), NodeId::default(), NodeId::default());
        cx.screen(|cx| {
            ids.0 = cx.vstack(|_| {}).on_tap(|| {}).id();
            ids.1 = cx.overlay(visible, true, |_| {}).id();
            ids.2 = cx.text("Hi").id();
        });
        ids
    });
    assert!(rt.get_node(card).unwrap().is_interactive());
    assert!(!rt.get_node(backdrop).unwrap().is_interactive());
    assert!(!rt.get_node(label).unwrap().is_interactive());
}

#[test]
fn disabling_a_node_later_emits_one_accessibility_update() {
    let mut rt = Runtime::new();
    let busy = rt.create_signal(false);
    let button = rt.build(|cx| {
        let mut id = NodeId::default();
        cx.screen(|cx| {
            id = cx
                .button("Pay")
                .reactive(move |patch| patch.set_a11y_disabled(busy.get()))
                .id();
        });
        id
    });
    rt.flush_mutations();
    rt.set_signal(busy, true);
    let ops = rt.flush_mutations();
    assert_eq!(
        ops,
        [MutationOp::SetAccessibility {
            id: button,
            label: None,
            role: A11yRole::None,
            hint: None,
            disabled: true,
            test_id: None,
        }]
    );
    assert!(rt.flush_mutations().is_empty());
}

// ---- Lifecycle and snapshots ----

#[test]
fn lifecycle_events_reach_stores_once_per_transition() {
    use LifecycleEvent::{Background, Foreground, Inactive, LowMemory};

    let mut rt = Runtime::new();
    let store = rt.create_store::<Counter>(CounterState::default());
    rt.on_lifecycle(store, |event| {
        (event != Inactive).then_some(CounterEvent::Lifecycle(event))
    });
    assert_eq!(rt.lifecycle_state(), None);

    for (event, delivered) in [
        (Foreground, true),
        (Foreground, false),
        (Inactive, true),
        (Background, true),
        (LowMemory, true),
        (LowMemory, true),
        (Background, false),
        (Foreground, true),
    ] {
        assert_eq!(rt.dispatch_lifecycle(event), delivered, "{event:?}");
    }
    assert_eq!(rt.lifecycle_state(), Some(Foreground));
    assert_eq!(
        rt.enter(|| store.state().seen),
        [Foreground, Background, LowMemory, LowMemory, Foreground]
    );
}

fn persistent_counter(rt: &mut Runtime) -> scion_core::Store<Counter> {
    let store = rt.create_store::<Counter>(CounterState::default());
    rt.persist_store(
        "counter",
        store,
        |state| state.total.to_string(),
        |raw| {
            raw.parse().ok().map(|total| CounterState {
                total,
                ..CounterState::default()
            })
        },
    );
    store
}

#[test]
fn backgrounding_snapshots_state_that_a_new_process_restores() {
    let saved = Rc::new(RefCell::new(Vec::new()));

    let mut first = Runtime::new();
    let store = persistent_counter(&mut first);
    // The event sent while backgrounding is part of the snapshot.
    first.on_lifecycle(store, |event| {
        (event == LifecycleEvent::Background).then_some(CounterEvent::Add(1))
    });
    let sink = Rc::clone(&saved);
    first.set_snapshot_sink(move |snapshot| *sink.borrow_mut() = snapshot.to_bytes());
    first.enter(|| store.dispatch(CounterEvent::Add(41)));
    first.dispatch_lifecycle(LifecycleEvent::Inactive);
    assert!(saved.borrow().is_empty());
    first.dispatch_lifecycle(LifecycleEvent::Background);
    drop(first);

    let mut second = Runtime::new();
    let store = persistent_counter(&mut second);
    let label = second.build(|cx| {
        let total = store.select(|state| state.total);
        let mut id = NodeId::default();
        cx.screen(|cx| id = cx.reactive_text(move || total.get().to_string()).id());
        id
    });
    second.flush_mutations();
    let snapshot = StateSnapshot::from_bytes(&saved.borrow()).expect("valid snapshot");
    assert_eq!(second.restore_state(&snapshot), 1);
    assert_eq!(second.enter(|| store.state().total), 42);
    assert!(second.flush_mutations().contains(&MutationOp::SetText {
        id: label,
        text: "42".into(),
    }));
}

#[test]
fn restoring_unreadable_state_leaves_the_store_alone() {
    let mut rt = Runtime::new();
    let store = persistent_counter(&mut rt);
    rt.enter(|| store.dispatch(CounterEvent::Add(7)));

    let mut snapshot = StateSnapshot::new();
    snapshot.insert("counter", "not a number");
    snapshot.insert("removed_feature", "1");
    assert_eq!(rt.restore_state(&snapshot), 0);
    assert_eq!(rt.enter(|| store.state().total), 7);
}

#[test]
fn snapshot_bytes_round_trip_and_reject_every_corruption() {
    let mut snapshot = StateSnapshot::new();
    snapshot.insert("cart", "{\"items\":[\"\u{1f48b}\"]}");
    snapshot.insert("empty", "");
    let bytes = snapshot.to_bytes();
    assert_eq!(StateSnapshot::from_bytes(&bytes), Ok(snapshot));
    assert_eq!(
        StateSnapshot::from_bytes(&StateSnapshot::new().to_bytes()),
        Ok(StateSnapshot::new())
    );

    for len in 0..bytes.len() {
        assert!(StateSnapshot::from_bytes(&bytes[..len]).is_err(), "cut at {len}");
    }
    for index in 0..bytes.len() {
        let mut flipped = bytes.clone();
        flipped[index] ^= 0x10;
        assert!(StateSnapshot::from_bytes(&flipped).is_err(), "flipped {index}");
    }
    let mut newer = bytes.clone();
    newer[4] = 9;
    assert_eq!(
        StateSnapshot::from_bytes(&newer),
        Err(SnapshotError::UnsupportedVersion(9))
    );
    assert_eq!(StateSnapshot::from_bytes(b"{}"), Err(SnapshotError::InvalidMagic));
}

// ---- Platform views ----

#[test]
fn platform_view_tracks_bounds_clipping_and_visibility() {
    let mut rt = Runtime::with_viewport(Viewport {
        width: 400.0,
        height: 800.0,
        ..Viewport::default()
    });
    let hidden = rt.create_signal(false);
    let (screen, panel, map, scrolled) = rt.build(|cx| {
        let mut panel = NodeId::default();
        let (mut map, mut scrolled) = (NodeId::default(), NodeId::default());
        let screen = cx
            .screen(|cx| {
                panel = cx
                    .vstack(|cx| map = cx.platform_view("map").height(200.0).id())
                    .reactive(move |patch| patch.set_hidden(hidden.get()))
                    .id();
                cx.scroll_view(ScrollAxis::Vertical, |cx| {
                    scrolled = cx.platform_view("ad").height(200.0).id();
                });
            })
            .id();
        (screen, panel, map, scrolled)
    });
    let ops = rt.flush_mutations();
    assert!(ops.contains(&MutationOp::BindPlatformView {
        id: map,
        slot: "map".into(),
        params: String::new(),
        gestures: scion_core::GestureOwnership::ScionFirst,
    }));
    assert_eq!(rt.platform_view_state(map), None, "not laid out yet");
    assert_eq!(rt.platform_view_state(panel), None, "not a platform view");

    let frame = |x, y, width, height| Frame {
        x,
        y,
        width,
        height,
    };
    rt.set_frame(screen, frame(0.0, 0.0, 400.0, 800.0));
    rt.set_frame(map, frame(0.0, 750.0, 400.0, 200.0));
    let state = rt.platform_view_state(map).unwrap();
    assert_eq!(state.slot.name(), "map");
    assert_eq!(state.bounds, frame(0.0, 750.0, 400.0, 200.0));
    assert_eq!(state.clip, frame(0.0, 750.0, 400.0, 50.0));
    assert!(state.visible);

    // Far down a scroll container, where only the native side knows what is on screen.
    rt.set_frame(scrolled, frame(0.0, 5000.0, 400.0, 200.0));
    let state = rt.platform_view_state(scrolled).unwrap();
    assert_eq!(state.clip, state.bounds);
    assert!(state.visible);

    // Moved off the screen.
    rt.set_frame(map, frame(0.0, 900.0, 400.0, 200.0));
    let state = rt.platform_view_state(map).unwrap();
    assert_eq!(state.clip.height, 0.0);
    assert!(!state.visible);

    // Hidden by an ancestor.
    rt.set_frame(map, frame(0.0, 150.0, 400.0, 200.0));
    assert!(rt.platform_view_state(map).unwrap().visible);
    rt.set_signal(hidden, true);
    rt.flush_mutations();
    assert!(!rt.platform_view_state(map).unwrap().visible);
}

#[test]
fn removing_a_platform_view_destroys_it_and_disposes_once() {
    let disposed = Rc::new(Cell::new(0));
    let mut rt = Runtime::new();
    let (panel, map) = rt.build(|cx| {
        let (mut panel, mut map) = (NodeId::default(), NodeId::default());
        let counter = Rc::clone(&disposed);
        cx.screen(|cx| {
            panel = cx
                .vstack(|cx| {
                    map = cx
                        .platform_view("map")
                        .on_dispose(move || counter.set(counter.get() + 1))
                        .id();
                })
                .id();
        });
        (panel, map)
    });
    rt.flush_mutations();
    assert_eq!(disposed.get(), 0);

    rt.remove_node(panel);
    assert_eq!(disposed.get(), 1);
    assert!(rt.flush_mutations().contains(&MutationOp::DestroyView { id: map }));
    assert_eq!(rt.platform_view_state(map), None);
    rt.remove_node(map);
    assert_eq!(disposed.get(), 1);
}

// ---- Web view ----

#[test]
fn web_view_policy_allows_only_https_on_listed_hosts() {
    let policy = WebViewPolicy::new(["accounts.example.com", "*.stripe.com"]).unwrap();
    for url in [
        "https://accounts.example.com",
        "https://accounts.example.com/login?next=/a#b",
        "HTTPS://Accounts.Example.COM/",
        "https://accounts.example.com:443/",
        "https://accounts.example.com./",
        "https://hooks.stripe.com/3ds",
        "https://a.b.stripe.com/",
    ] {
        assert_eq!(policy.decide(url), NavigationDecision::Allow, "{url}");
    }
    for url in [
        "http://accounts.example.com/",
        "javascript:alert(1)",
        "data:text/html,hi",
        "file:///etc/passwd",
        "about:blank",
        "",
        "accounts.example.com",
        // The wildcard covers subdomains only.
        "https://stripe.com/",
        "https://evilstripe.com/",
        "https://accounts.example.com.evil.com/",
        "https://evil.com/accounts.example.com",
        "https://evil.com#accounts.example.com",
        "https://evil.com?x=https://accounts.example.com",
        // Ways to make a URL look like it names one host while it loads another.
        "https://accounts.example.com@evil.com/",
        "https://accounts.example.com:x@evil.com/",
        "https://evil.com\\@accounts.example.com/",
        "https://accounts.example.com\\.evil.com/",
        "https://evil.com\t.accounts.example.com/",
        "https://accounts.example.com%2eevil.com/",
        "https://accounts.ex\u{0430}mple.com/",
        "https://accounts.example.com:8443/",
        "https://[::1]/",
        "https:///accounts.example.com",
        "https://",
    ] {
        assert!(
            matches!(policy.decide(url), NavigationDecision::Block(_)),
            "{url:?} must be blocked"
        );
    }
}

#[test]
fn web_view_callbacks_match_whole_urls() {
    let policy = WebViewPolicy::new(["accounts.example.com"])
        .unwrap()
        .with_callback("myapp://oauth")
        .unwrap()
        .with_callback("https://app.example.com/3ds")
        .unwrap();
    for url in [
        "myapp://oauth",
        "myapp://oauth?code=1",
        "MyApp://oauth#token",
        "https://app.example.com/3ds/done",
    ] {
        assert_eq!(policy.decide(url), NavigationDecision::Callback, "{url}");
    }
    for url in [
        "myapp://oauth-evil",
        "myapp://oauth@evil",
        "myapp://other",
        "https://app.example.com/3dsx",
        "https://app.example.com/",
    ] {
        assert!(matches!(policy.decide(url), NavigationDecision::Block(_)), "{url}");
    }
}

#[test]
fn web_view_rejects_unsafe_configuration() {
    for host in ["*", "*.com", "", "com", "example.com/path", "https://example.com", "*.*.com"] {
        assert!(
            matches!(
                WebViewPolicy::new([host]),
                Err(WebViewError::InvalidHostPattern(_))
            ),
            "{host:?}"
        );
    }
    let policy = || WebViewPolicy::new(["example.com"]).unwrap();
    for callback in ["javascript://x", "file://x", "http://example.com/cb", "myapp://", "myapp"] {
        assert!(policy().with_callback(callback).is_err(), "{callback:?}");
    }
    assert_eq!(
        WebViewConfig::new("http://example.com", policy()),
        Err(WebViewError::NotHttps)
    );
    assert_eq!(
        WebViewConfig::new("https://evil.com", policy()),
        Err(WebViewError::HostNotAllowed("evil.com".into()))
    );
    for url in ["https://example.com/a|b", "https://example.com/\u{e9}", "https://example.com/{}"] {
        assert_eq!(
            WebViewConfig::new(url, policy()),
            Err(WebViewError::MalformedUrl),
            "{url}"
        );
    }
}

#[test]
fn web_view_loads_reports_navigation_and_follows_its_signal() {
    let config = |path: &str| {
        WebViewConfig::new(
            format!("https://example.com/{path}"),
            WebViewPolicy::new(["example.com"]).unwrap(),
        )
        .unwrap()
    };
    let mut rt = Runtime::new();
    let page = rt.create_signal("login".to_string());
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&seen);
    let web = rt.build(|cx| {
        let mut id = NodeId::default();
        cx.screen(|cx| {
            id = cx
                .web_view(config("login"))
                .reactive(move |patch| patch.set_web_view(config(&page.get())))
                .on_navigation(move |event| log.borrow_mut().push(event))
                .id();
        });
        id
    });
    let ops = rt.flush_mutations();
    assert!(ops.contains(&MutationOp::CreateView {
        id: web,
        kind: WidgetKind::WebView,
    }));
    assert!(ops.contains(&MutationOp::LoadWebView {
        id: web,
        config: config("login"),
    }));

    let event = NavigationEvent {
        phase: NavigationPhase::Callback,
        url: "myapp://oauth?code=1".into(),
    };
    let navigation = handler(&ops, web, EventKind::Navigation);
    rt.dispatch_event(navigation, EventPayload::Navigation(event.clone()));
    rt.dispatch_event(navigation, EventPayload::Click);
    assert_eq!(*seen.borrow(), [event]);

    rt.set_signal(page, "done".to_string());
    assert_eq!(
        rt.flush_mutations(),
        [MutationOp::LoadWebView {
            id: web,
            config: config("done"),
        }]
    );
}

// ---- Rich text input ----

#[test]
fn rich_text_input_binds_both_ways_and_takes_focus() {
    let mut rt = Runtime::new();
    let note = rt.create_signal("one\ntwo".to_string());
    let editor = rt.build(|cx| {
        let mut id = NodeId::default();
        cx.screen(|cx| id = cx.rich_text_input(note).id());
        id
    });
    let ops = rt.flush_mutations();
    assert_eq!(rt.get_node(editor).unwrap().min_lines, 3);
    assert!(ops.contains(&MutationOp::SetText {
        id: editor,
        text: "one\ntwo".into(),
    }));

    let edited = handler(&ops, editor, EventKind::TextChanged);
    rt.dispatch_event(edited, EventPayload::Text("one\ntwo\nthree".into()));
    assert_eq!(rt.get_signal(note), "one\ntwo\nthree");
    rt.set_signal(note, "cleared".to_string());
    assert!(rt.flush_mutations().contains(&MutationOp::SetText {
        id: editor,
        text: "cleared".into(),
    }));
    assert_eq!(rt.focus_next(), Some(editor));
}

// ---- Nested scrolling ----

#[test]
fn carousel_in_a_feed_locks_to_one_axis_per_drag() {
    let mut lock = ScrollAxisLock::new(ScrollAxis::Vertical, ScrollAxis::Horizontal);

    assert_eq!(lock.update(3.0, 2.0, true), ScrollOwner::Undecided);
    assert_eq!(lock.constrain(3.0, 2.0), (0.0, 0.0));
    assert_eq!(lock.update(12.0, 5.0, true), ScrollOwner::Inner);
    // Turning vertical later in the same drag does not hand over.
    assert_eq!(lock.update(14.0, 90.0, true), ScrollOwner::Inner);
    assert_eq!(lock.constrain(14.0, 90.0), (14.0, 0.0));

    lock.end();
    assert_eq!(lock.update(5.0, 12.0, true), ScrollOwner::Outer);
    assert_eq!(lock.update(90.0, 14.0, true), ScrollOwner::Outer);
    assert_eq!(lock.constrain(90.0, 14.0), (0.0, 14.0));
}

#[test]
fn a_carousel_at_its_edge_keeps_the_drag_its_parent_cannot_use() {
    let mut lock = ScrollAxisLock::new(ScrollAxis::Vertical, ScrollAxis::Horizontal);
    assert_eq!(lock.update(20.0, 0.0, false), ScrollOwner::Inner);
}

#[test]
fn same_axis_nesting_yields_at_the_inner_edge() {
    let mut lock = ScrollAxisLock::new(ScrollAxis::Vertical, ScrollAxis::Vertical).with_slop(4.0);
    assert_eq!(lock.update(0.0, 5.0, true), ScrollOwner::Inner);
    lock.end();
    assert_eq!(lock.update(0.0, 5.0, false), ScrollOwner::Outer);
}

#[test]
fn only_non_vertical_scroll_containers_announce_their_axis() {
    let mut rt = Runtime::new();
    let (feed, carousel) = rt.build(|cx| {
        let (mut feed, mut carousel) = (NodeId::default(), NodeId::default());
        cx.screen(|cx| {
            feed = cx
                .scroll_view(ScrollAxis::Vertical, |cx| {
                    carousel = cx.scroll_view(ScrollAxis::Horizontal, |_| {}).id();
                })
                .id();
        });
        (feed, carousel)
    });
    let ops = rt.flush_mutations();
    let position = |wanted: &MutationOp| ops.iter().position(|op| op == wanted);
    let axis = position(&MutationOp::SetScrollAxis {
        id: carousel,
        axis: ScrollAxis::Horizontal,
    });
    let attach = position(&MutationOp::AttachChild {
        parent: feed,
        child: carousel,
        index: 0,
    });
    assert!(axis.is_some() && axis < attach, "sent before the view is attached");
    assert!(!ops
        .iter()
        .any(|op| matches!(op, MutationOp::SetScrollAxis { id, .. } if *id == feed)));
}
