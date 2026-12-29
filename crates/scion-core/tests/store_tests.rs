use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

use scion_core::{
    Bloc, Effect, EffectContext, EffectDispatcher, EventKind, EventPayload, MutationOp, NodeId,
    Runtime, StoreId, StoreObserver,
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct AppState {
    count: i32,
    label: String,
    log: Vec<String>,
    query_committed: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum AppEvent {
    Increment,
    SetLabel(String),
    EmitChainStart,
    StepA,
    StepB,
    StepC,
    TriggerDelay(u64, String),
    CommitLog(String),
    SearchInput(String),
    CommitSearch(String),
    RunCustomSync,
}

struct AppBloc;

impl Bloc for AppBloc {
    type State = AppState;
    type Event = AppEvent;

    fn reduce(state: &mut Self::State, event: Self::Event) -> Effect<Self::Event> {
        match event {
            AppEvent::Increment => {
                state.count += 1;
                Effect::none()
            }
            AppEvent::SetLabel(next) => {
                state.label = next;
                Effect::none()
            }
            AppEvent::EmitChainStart => {
                state.log.push("start".to_string());
                Effect::batch(vec![
                    Effect::emit(AppEvent::StepA),
                    Effect::emit(AppEvent::StepB),
                ])
            }
            AppEvent::StepA => {
                state.log.push("A".to_string());
                Effect::emit(AppEvent::StepC)
            }
            AppEvent::StepB => {
                state.log.push("B".to_string());
                Effect::none()
            }
            AppEvent::StepC => {
                state.log.push("C".to_string());
                Effect::none()
            }
            AppEvent::TriggerDelay(ms, msg) => Effect::delay(ms, AppEvent::CommitLog(msg)),
            AppEvent::CommitLog(msg) => {
                state.log.push(msg);
                Effect::none()
            }
            AppEvent::SearchInput(q) => Effect::debounce("search", 250, AppEvent::CommitSearch(q)),
            AppEvent::CommitSearch(q) => {
                state.query_committed = q;
                Effect::none()
            }
            AppEvent::RunCustomSync => Effect::custom(|ctx| {
                let now = ctx.now_ms();
                ctx.dispatch(AppEvent::CommitLog(format!("custom@{now}")));
            }),
        }
    }
}

struct RecordingObserver {
    events: Rc<RefCell<Vec<String>>>,
    transitions: Rc<RefCell<Vec<(String, usize)>>>,
}

impl StoreObserver for RecordingObserver {
    fn on_event(&mut self, _store_id: StoreId, store_name: &str, event: &dyn Any) {
        let ev = event
            .downcast_ref::<AppEvent>()
            .map(|e| format!("{e:?}"))
            .unwrap_or_else(|| "unknown".to_string());
        self.events.borrow_mut().push(format!("{store_name}:{ev}"));
    }

    fn on_transition(
        &mut self,
        _store_id: StoreId,
        store_name: &str,
        _state: &dyn Any,
        changed_selectors: usize,
    ) {
        self.transitions
            .borrow_mut()
            .push((store_name.to_string(), changed_selectors));
    }
}

#[test]
fn unidirectional_dispatch_reduce_observer_and_custom_effect() {
    let rt = Runtime::new();
    let events = Rc::new(RefCell::new(Vec::new()));
    let transitions = Rc::new(RefCell::new(Vec::new()));
    rt.add_store_observer(RecordingObserver {
        events: Rc::clone(&events),
        transitions: Rc::clone(&transitions),
    });

    let store = rt.create_debug_store::<AppBloc>(AppState::default());
    let count_sel = store.select(|s| s.count);

    store.dispatch(AppEvent::Increment);
    store.dispatch(AppEvent::Increment);
    assert_eq!(store.with_state(|s| s.count), 2);
    assert_eq!(count_sel.get(), 2);

    // Custom synchronous effect dispatches back into the store.
    store.dispatch(AppEvent::RunCustomSync);
    assert_eq!(store.with_state(|s| s.log.clone()), vec!["custom@0"]);

    // Verify StoreObserver recorded events and changed-selector counts.
    assert_eq!(events.borrow().len(), 4); // 2 Increment + RunCustomSync + CommitLog
    assert_eq!(transitions.borrow()[0].1, 1); // count selector changed
    assert_eq!(transitions.borrow()[2].1, 0); // RunCustomSync did not change count

    // Custom deferred dispatcher escape hatch (`Box<dyn FnOnce(&mut EffectContext<E>)>`).
    struct AsyncBloc;
    struct AsyncState {
        loaded: String,
    }
    enum AsyncEvent {
        Fetch(Rc<RefCell<Option<EffectDispatcher<AsyncEvent>>>>),
        Loaded(String),
    }
    impl Bloc for AsyncBloc {
        type State = AsyncState;
        type Event = AsyncEvent;
        fn reduce(state: &mut Self::State, event: Self::Event) -> Effect<Self::Event> {
            match event {
                AsyncEvent::Fetch(slot) => Effect::custom(Box::new(
                    move |ctx: &mut EffectContext<AsyncEvent>| {
                        *slot.borrow_mut() = Some(ctx.dispatcher());
                    },
                )),
                AsyncEvent::Loaded(data) => {
                    state.loaded = data;
                    Effect::none()
                }
            }
        }
    }

    let async_store = rt.create_store::<AsyncBloc>(AsyncState {
        loaded: String::new(),
    });
    let captured: Rc<RefCell<Option<EffectDispatcher<AsyncEvent>>>> = Rc::new(RefCell::new(None));
    async_store.dispatch(AsyncEvent::Fetch(Rc::clone(&captured)));
    assert_eq!(async_store.with_state(|s| s.loaded.clone()), "");

    // Simulate external/network completion dispatching back on main thread.
    let dispatcher = captured.borrow_mut().take().expect("captured dispatcher");
    dispatcher.dispatch(AsyncEvent::Loaded("ok-200".to_string()));
    assert_eq!(async_store.with_state(|s| s.loaded.clone()), "ok-200");
}

#[test]
fn fine_grained_selector_isolation_dirties_only_changed_slice_nodes() {
    let mut rt = Runtime::new();
    let store = rt.create_debug_store::<AppBloc>(AppState {
        count: 0,
        label: "initial".to_string(),
        ..AppState::default()
    });

    let count_sel = store.select(|s| s.count);
    let label_sel = store.select(|s| s.label.clone());

    let mut count_node = NodeId::default();
    let mut label_node = NodeId::default();
    let mut static_node = NodeId::default();

    rt.build(|cx| {
        cx.screen(|cx| {
            count_node = cx
                .reactive_text(move || format!("Count: {}", count_sel.get()))
                .id();
            label_node = cx
                .reactive_text(move || format!("Label: {}", label_sel.get()))
                .id();
            static_node = cx.text("Static").id();
        });
    });

    let _ = rt.flush_mutations();
    assert!(rt.dirty_nodes().is_empty());

    // Mutating `state.label` must ONLY dirty `label_node` — never `count_node` or `static_node`!
    store.dispatch(AppEvent::SetLabel("updated".to_string()));
    assert_eq!(rt.dirty_nodes(), [label_node].into_iter().collect());
    assert!(!rt.is_node_dirty(count_node));
    assert!(!rt.is_node_dirty(static_node));

    let ops = rt.flush_mutations();
    assert_eq!(
        ops,
        vec![MutationOp::SetText {
            id: label_node,
            text: "Label: updated".to_string(),
        }]
    );

    // Setting `state.label` to the same value marks ZERO nodes dirty.
    store.dispatch(AppEvent::SetLabel("updated".to_string()));
    assert!(rt.dirty_nodes().is_empty());
    assert!(rt.flush_mutations().is_empty());

    // Mutating `state.count` must ONLY dirty `count_node`!
    store.dispatch(AppEvent::Increment);
    assert_eq!(rt.dirty_nodes(), [count_node].into_iter().collect());
    let ops2 = rt.flush_mutations();
    assert_eq!(
        ops2,
        vec![MutationOp::SetText {
            id: count_node,
            text: "Count: 1".to_string(),
        }]
    );
}

#[test]
fn deterministic_effect_delay_and_debounce_run_on_virtual_clock_in_0ms() {
    let mut rt = Runtime::new();
    let store = rt.create_debug_store::<AppBloc>(AppState::default());

    // 1. Effect::delay fires at exact VirtualClock deadline.
    store.dispatch(AppEvent::TriggerDelay(150, "delayed-ok".to_string()));
    assert!(store.with_state(|s| s.log.is_empty()));

    rt.advance_clock(149);
    assert!(store.with_state(|s| s.log.is_empty()));

    rt.advance_clock(1);
    assert_eq!(rt.clock().now_ms(), 150);
    assert_eq!(store.with_state(|s| s.log.clone()), vec!["delayed-ok"]);

    // 2. Rapid Effect::debounce dispatches coalesce cleanly so only the latest fires.
    store.dispatch(AppEvent::SearchInput("s".to_string()));
    rt.advance_clock(100);
    store.dispatch(AppEvent::SearchInput("sc".to_string()));
    rt.advance_clock(100);
    store.dispatch(AppEvent::SearchInput("scion".to_string()));
    rt.advance_clock(249);
    assert_eq!(store.with_state(|s| s.query_committed.clone()), "");

    rt.advance_clock(1);
    assert_eq!(store.with_state(|s| s.query_committed.clone()), "scion");
    assert_eq!(rt.clock().pending_count(), 0);
}

#[test]
fn effect_batch_and_chained_emit_execute_in_deterministic_fifo_order() {
    let rt = Runtime::new();
    let store = rt.create_debug_store::<AppBloc>(AppState::default());

    store.dispatch(AppEvent::EmitChainStart);
    // Start emits batch([StepA, StepB]); StepA emits StepC (FIFO -> start, A, B, C).
    assert_eq!(
        store.with_state(|s| s.log.clone()),
        vec!["start", "A", "B", "C"]
    );
}

#[test]
fn then_if_runs_callback_only_when_predicate_holds_post_mutation() {
    let rt = Runtime::new();
    let store = rt.create_store::<AppBloc>(AppState::default());
    let ran = Rc::new(RefCell::new(0u32));

    // After one Increment, count == 1; predicate (>= 2) is false -> callback skipped.
    let r1 = Rc::clone(&ran);
    store.then_if(
        AppEvent::Increment,
        |s| s.count >= 2,
        move || *r1.borrow_mut() += 1,
    );
    assert_eq!(store.with_state(|s| s.count), 1);
    assert_eq!(*ran.borrow(), 0, "callback must not run while predicate is false");

    // After the second Increment, count == 2; predicate holds -> callback runs exactly once.
    let r2 = Rc::clone(&ran);
    store.then_if(
        AppEvent::Increment,
        |s| s.count >= 2,
        move || *r2.borrow_mut() += 1,
    );
    assert_eq!(store.with_state(|s| s.count), 2);
    assert_eq!(*ran.borrow(), 1, "callback runs once the post-mutation state qualifies");
}

#[test]
fn use_store_retrieves_singleton_across_siblings_and_children_with_zero_nesting() {
    let mut rt = Runtime::new();
    let mut label_id = NodeId::default();
    let mut btn_id = NodeId::default();

    rt.build(|cx| {
        cx.create_debug_store::<AppBloc>(AppState::default());

        cx.screen(|cx| {
            // Child 1 reads via `cx.use_store::<AppBloc>()` without any provider wrapper.
            cx.vstack(|cx| {
                let store = cx.use_store::<AppBloc>();
                let count = store.select(|s| s.count);
                label_id = cx
                    .reactive_text(move || format!("Store count: {}", count.get()))
                    .id();
            });

            // Sibling child 2 dispatches via `cx.use_store::<AppBloc>()` with zero Rc::clone.
            cx.hstack(|cx| {
                let store = cx.use_store::<AppBloc>();
                btn_id = cx
                    .button("+1")
                    .on_tap(move || store.dispatch(AppEvent::Increment))
                    .id();
            });
        });
    });

    let mount_ops = rt.flush_mutations();
    let tap_handler = mount_ops
        .iter()
        .find_map(|op| match op {
            MutationOp::BindEvent {
                id,
                event: EventKind::Tap,
                handler_id,
            } if *id == btn_id => Some(*handler_id),
            _ => None,
        })
        .expect("button tap handler");

    assert!(rt.dispatch_event(tap_handler, EventPayload::Click));
    let diff = rt.flush_mutations();
    assert_eq!(
        diff,
        vec![MutationOp::SetText {
            id: label_id,
            text: "Store count: 1".to_string(),
        }]
    );

    // Bounded debug action history ring buffer caps cleanly at 100 entries.
    #[cfg(debug_assertions)]
    {
        let store = rt.use_store::<AppBloc>();
        for _ in 0..120 {
            store.dispatch(AppEvent::Increment);
        }
        let history = rt.store_history();
        assert_eq!(history.len(), 100);
        assert!(history.last().unwrap().state_debug.contains("count: 121"));
    }
}

/// Each host prints these snapshots to whoever asks, so what is hidden has to be hidden in them.
#[cfg(debug_assertions)]
#[test]
fn a_snapshot_and_the_history_name_a_secret_and_do_not_hold_it() {
    #[derive(Clone, Debug, Default)]
    struct SignIn {
        user: String,
        password: String,
        pin: Option<u32>,
        headers: Vec<(String, String)>,
    }
    #[derive(Clone, Debug)]
    enum SignInEvent {
        UserChanged(String),
        PasswordChanged(String),
        TokenArrived { raw: String },
    }
    struct SignInBloc;
    impl Bloc for SignInBloc {
        type State = SignIn;
        type Event = SignInEvent;
        fn reduce(state: &mut SignIn, event: SignInEvent) -> Effect<SignInEvent> {
            match event {
                SignInEvent::UserChanged(user) => state.user = user,
                SignInEvent::PasswordChanged(password) => state.password = password,
                SignInEvent::TokenArrived { raw } => state.headers.push(("X-Session".into(), raw)),
            }
            Effect::none()
        }
    }

    let rt = Runtime::new();
    let store = rt.create_debug_store::<SignInBloc>(SignIn { pin: Some(80_085), ..SignIn::default() });
    store.dispatch(SignInEvent::UserChanged("ada".into()));
    store.dispatch(SignInEvent::PasswordChanged("hunter2".into()));
    store.dispatch(SignInEvent::TokenArrived { raw: "s3ss10n".into() });

    let shown = format!("{:?} {:?}", rt.store_snapshots(), rt.store_history());
    for secret in ["hunter2", "80085", "s3ss10n"] {
        assert!(!shown.contains(secret), "{secret} in {shown}");
    }
    for plain in ["ada", "password", "PasswordChanged", "X-Session", "[REDACTED]"] {
        assert!(shown.contains(plain), "{plain} not in {shown}");
    }
    store.with_state(|state| {
        assert_eq!((state.password.as_str(), state.pin), ("hunter2", Some(80_085)), "the state itself is whole");
    });
}
