//! Integration tests for the zero-bridge AI runtime: streaming into a `Store<B>` via the
//! `MainThreadWaker`, hybrid fallback/escalation, model lifecycle, and the memory guard.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use scion_ai::{
    AiEffect, CancelToken, ChatMessage, ChatRequest, DeviceMemoryGuard, DeviceMemoryProfile,
    HybridRouterEngine, LlmEngine, MockLlmEngine, ModelManager, QuantTier, StreamChunk,
};
use scion_ai::{Accelerator, DownloadError};
use scion_core::{Bloc, Effect, MainThreadWaker, Runtime, TaskSpawner};

struct ChatState {
    engine: Arc<dyn LlmEngine>,
    req: ChatRequest,
    cancel: CancelToken,
    thinking: String,
    text: String,
    tool_calls: usize,
    done: bool,
}

enum ChatEvent {
    Start,
    Chunk(StreamChunk),
}

struct ChatBloc;

impl Bloc for ChatBloc {
    type State = ChatState;
    type Event = ChatEvent;

    fn reduce(state: &mut Self::State, event: Self::Event) -> Effect<Self::Event> {
        match event {
            ChatEvent::Start => AiEffect::stream_chat(
                Arc::clone(&state.engine),
                state.req.clone(),
                state.cancel.clone(),
                ChatEvent::Chunk,
            ),
            ChatEvent::Chunk(chunk) => {
                match chunk {
                    StreamChunk::ThinkingDelta(d) => state.thinking.push_str(&d),
                    StreamChunk::Token(t) => state.text.push_str(&t),
                    StreamChunk::ToolCall { .. } => state.tool_calls += 1,
                    StreamChunk::Done(_) => state.done = true,
                    StreamChunk::Failed(_) => {}
                }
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

/// A spawner that runs the task on a real OS thread and joins it, so dispatches are enqueued before
/// we drain (proving the Send inbox + waker path deterministically).
fn joining_spawner() -> TaskSpawner {
    Arc::new(|task: Box<dyn FnOnce() + Send>| {
        std::thread::spawn(task).join().expect("task thread");
    })
}

fn chat_runtime(engine: Arc<dyn LlmEngine>, req: ChatRequest, cancel: CancelToken) -> (Runtime, scion_core::Store<ChatBloc>, Arc<AtomicUsize>) {
    let rt = Runtime::new();
    let wakes = Arc::new(AtomicUsize::new(0));
    rt.set_waker(Arc::new(CountingWaker(Arc::clone(&wakes))));
    rt.set_task_spawner(joining_spawner());
    let store = rt.create_store::<ChatBloc>(ChatState {
        engine,
        req,
        cancel,
        thinking: String::new(),
        text: String::new(),
        tool_calls: 0,
        done: false,
    });
    (rt, store, wakes)
}

#[test]
fn stream_chat_pushes_chunks_into_store_via_waker() {
    let engine: Arc<dyn LlmEngine> = Arc::new(
        MockLlmEngine::new()
            .with_thinking(["reason-a".into(), "reason-b".into()])
            .with_tool_call("t1", "search", "{\"q\":\"shoes\"}")
            .with_answer(["Hello".into(), " world".into()]),
    );
    let req = ChatRequest::new(vec![ChatMessage::user("hi")]);
    let (mut rt, store, wakes) = chat_runtime(engine, req, CancelToken::new());

    store.dispatch(ChatEvent::Start);
    assert!(wakes.load(Ordering::SeqCst) >= 1, "background chunks woke the main thread");
    assert!(rt.pending_tasks() >= 1);

    let processed = rt.drain_inbox();
    assert!(processed >= 5, "thinking(2) + tool(1) + tokens(2) + done(1)");
    store.with_state(|s| {
        assert_eq!(s.thinking, "reason-areason-b");
        assert_eq!(s.text, "Hello world");
        assert_eq!(s.tool_calls, 1);
        assert!(s.done);
    });
}

#[test]
fn thinking_budget_truncates_reasoning_deltas() {
    let engine: Arc<dyn LlmEngine> = Arc::new(
        MockLlmEngine::new()
            .with_thinking(["a".into(), "b".into(), "c".into()])
            .with_answer(["answer".into()]),
    );
    let req = ChatRequest::new(vec![ChatMessage::user("hi")]).with_thinking_budget(1);
    let (mut rt, store, _) = chat_runtime(engine, req, CancelToken::new());
    store.dispatch(ChatEvent::Start);
    rt.drain_inbox();
    store.with_state(|s| {
        assert_eq!(s.thinking, "a", "only 1 reasoning delta under budget=1");
        assert_eq!(s.text, "answer");
    });
}

#[test]
fn cancel_token_aborts_stream() {
    let engine: Arc<dyn LlmEngine> =
        Arc::new(MockLlmEngine::new().with_answer(["x".into(), "y".into()]));
    let cancel = CancelToken::new();
    cancel.cancel(); // pre-cancelled
    let req = ChatRequest::new(vec![ChatMessage::user("hi")]);
    let (mut rt, store, _) = chat_runtime(engine, req, cancel);
    store.dispatch(ChatEvent::Start);
    rt.drain_inbox();
    store.with_state(|s| {
        assert_eq!(s.text, "", "cancelled before any token");
        assert!(!s.done);
    });
}

#[test]
fn hybrid_router_falls_back_when_unavailable() {
    // Apple FM unavailable (iPhone XR / Android) -> falls through to the local engine.
    let apple = Box::new(MockLlmEngine::new().unavailable()) as Box<dyn LlmEngine>;
    let local = Box::new(
        MockLlmEngine::new()
            .with_answer(["local-answer".into()])
            .with_accelerator(Accelerator::Metal),
    ) as Box<dyn LlmEngine>;
    let router = HybridRouterEngine::new(vec![apple, local]);

    PASS_THROUGH.with(|p| p.borrow_mut().clear());
    router
        .stream_chat(
            ChatRequest::new(vec![ChatMessage::user("hi")]),
            CancelToken::new(),
            Box::new(|c| {
                if let StreamChunk::Token(t) = c {
                    PASS_THROUGH.with(|p| p.borrow_mut().push_str(&t));
                }
            }),
        )
        .expect("router streams via fallback");
    let got = PASS_THROUGH.with(|p| p.borrow().clone());
    assert_eq!(got, "local-answer");
}

thread_local! {
    static PASS_THROUGH: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

#[test]
fn hybrid_router_escalates_heavy_reasoning_to_remote() {
    let local = Box::new(
        MockLlmEngine::new()
            .with_answer(["local".into()])
            .with_accelerator(Accelerator::CpuNeon),
    ) as Box<dyn LlmEngine>;
    let remote = Box::new(
        MockLlmEngine::new()
            .with_answer(["remote".into()])
            .with_accelerator(Accelerator::Remote),
    ) as Box<dyn LlmEngine>;
    let router =
        HybridRouterEngine::new(vec![local, remote]).with_heavy_reasoning_escalation(true);

    PASS_THROUGH.with(|p| p.borrow_mut().clear());
    router
        .stream_chat(
            ChatRequest::new(vec![ChatMessage::user("hard problem")]).with_thinking_budget(8192),
            CancelToken::new(),
            Box::new(|c| {
                if let StreamChunk::Token(t) = c {
                    PASS_THROUGH.with(|p| p.borrow_mut().push_str(&t));
                }
            }),
        )
        .expect("router escalates");
    PASS_THROUGH.with(|p| assert_eq!(*p.borrow(), "remote", "heavy reasoning routed to remote"));
}

#[test]
fn model_manager_verifies_sha256_and_rejects_corruption() {
    let dir = std::env::temp_dir().join(format!("scion_models_{}", std::process::id()));
    let mgr = ModelManager::new(&dir);
    let bytes = b"GGUF-fake-weights".to_vec();
    let good = scion_ai::model_sha256_hex(&bytes);

    // Correct digest installs atomically.
    let path = mgr.install_bytes("tiny.gguf", &bytes, &good).expect("install");
    assert!(path.is_file());
    assert!(mgr.is_installed("tiny.gguf"));
    assert!(!mgr.part_path("tiny.gguf").exists(), "part file renamed away");

    // A wrong digest is rejected and leaves nothing behind.
    let err = mgr
        .install_bytes("bad.gguf", &bytes, &"0".repeat(64))
        .unwrap_err();
    assert!(matches!(err, DownloadError::ChecksumMismatch { .. }));
    assert!(!mgr.is_installed("bad.gguf"));
    assert!(!mgr.part_path("bad.gguf").exists());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn device_memory_guard_sizes_by_profile_and_shrinks_on_warning() {
    const GIB: u64 = 1024 * 1024 * 1024;
    // 3 GB iPhone with ~1.3 GB available -> smallest tier, tiny context.
    let low = DeviceMemoryGuard::new(DeviceMemoryProfile::new(3 * GIB, 13 * GIB / 10));
    assert_eq!(low.recommend_quant(), QuantTier::Q3_K_M);
    assert_eq!(low.recommend_n_ctx(), 1024);
    assert!(low.should_unload_idle_on_warning());
    assert_eq!(low.kv_ctx_after_memory_warning(4096), 2048);

    // 8 GB device with ~5 GB available -> best tier, large context.
    let high = DeviceMemoryGuard::new(DeviceMemoryProfile::new(8 * GIB, 5 * GIB));
    assert_eq!(high.recommend_quant(), QuantTier::Q4_K_M);
    assert_eq!(high.recommend_n_ctx(), 4096);
    assert!(!high.should_unload_idle_on_warning());
}

#[test]
fn default_features_exclude_native_inference_backends() {
    let manifest = include_str!("../Cargo.toml");
    let default = manifest
        .lines()
        .find(|line| line.starts_with("default ="))
        .expect("default feature list");
    assert!(!default.contains("local-llama") && !default.contains("local-candle"));
    assert!(default.contains("apple-foundation-models") && default.contains("remote-openai"));
}
