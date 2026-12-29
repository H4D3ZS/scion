//! Every request ends, and the store hears how: `Done`, or `Failed` with one of the five reasons.

#[cfg(feature = "remote-openai")]
use std::io::{BufRead, BufReader, Write};
#[cfg(feature = "remote-openai")]
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::{Duration, Instant};

use scion_ai::{
    Accelerator, AiEffect, AiError, CancelToken, ChatMessage, ChatRequest, ChunkSink, CompletionStats, EngineCapabilities,
    HybridRouterEngine, LlmEngine, MockLlmEngine, StreamChunk,
};
// The tests of the engine that asks a server are built with it, and the others without it too.
#[cfg(feature = "remote-openai")]
use scion_ai::{RemoteOpenAiEngine, ToolSpec};
use scion_core::{Bloc, Effect, Runtime};

#[cfg(feature = "remote-openai")]
const KEY: &str = "sk-hunter2-hunter2-hunter2";

struct Turn;

struct State {
    ask: Option<Effect<Event>>,
    heard: Vec<StreamChunk>,
}

enum Event {
    Start,
    Chunk(StreamChunk),
}

impl Bloc for Turn {
    type State = State;
    type Event = Event;

    fn reduce(state: &mut State, event: Event) -> Effect<Event> {
        match event {
            Event::Start => return state.ask.take().unwrap_or_default(),
            Event::Chunk(chunk) => state.heard.push(chunk),
        }
        Effect::none()
    }
}

/// Everything a store hears about one request. The runtime has no spawner, so the effect ends first.
fn hear_with(engine: impl LlmEngine, req: ChatRequest, cancel: CancelToken) -> Vec<StreamChunk> {
    let mut rt = Runtime::new();
    let ask = AiEffect::stream_chat(Arc::new(engine), req, cancel, Event::Chunk);
    let store = rt.create_store::<Turn>(State { ask: Some(ask), heard: Vec::new() });
    store.dispatch(Event::Start);
    rt.drain_inbox();
    store.with_state(|state| state.heard.clone())
}

fn question() -> ChatRequest {
    ChatRequest::new(vec![ChatMessage::user("hi")])
}

fn hear(engine: impl LlmEngine) -> Vec<StreamChunk> {
    hear_with(engine, question(), CancelToken::new())
}

fn token(text: &str) -> StreamChunk {
    StreamChunk::Token(text.into())
}

/// A server for one request. `answer` writes to the connection, which closes when it returns.
#[cfg(feature = "remote-openai")]
fn server(answer: impl FnOnce(&mut TcpStream) + Send + 'static) -> RemoteOpenAiEngine {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let (mut connection, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(connection.try_clone().unwrap());
        let (mut line, mut length) = (String::new(), 0);
        while reader.read_line(&mut line).is_ok_and(|n| n > 2) {
            if let Some(value) = line.to_lowercase().strip_prefix("content-length:") {
                length = value.trim().parse().unwrap();
            }
            line.clear();
        }
        std::io::Read::read_exact(&mut reader, &mut vec![0; length]).unwrap();
        answer(&mut connection);
    });
    RemoteOpenAiEngine::new(format!("http://{address}"), "m").with_api_key(KEY)
}

/// A chat stream with these `data:` lines, and then the end of the connection.
#[cfg(feature = "remote-openai")]
fn stream_of(events: &'static [&'static str]) -> RemoteOpenAiEngine {
    server(move |connection| {
        connection.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n").unwrap();
        for event in events {
            write!(connection, "data: {event}\n\n").unwrap();
        }
    })
}

#[cfg(feature = "remote-openai")]
const HELLO: &str = r#"{"choices":[{"delta":{"content":"Hello"},"finish_reason":null}]}"#;

#[cfg(feature = "remote-openai")]
#[test]
fn a_refused_connection_is_heard() {
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let heard = hear(RemoteOpenAiEngine::new(format!("http://me:hunter2@127.0.0.1:{port}"), "m"));
    let [StreamChunk::Failed(AiError::Blocked(why))] = heard.as_slice() else { panic!("{heard:?}") };
    assert!(why.contains("cannot be reached") && !why.contains("hunter2"), "{why}");
}

#[cfg(feature = "remote-openai")]
#[test]
fn a_server_that_never_answers_is_inconclusive_after_the_limit() {
    let engine = server(|_| std::thread::sleep(Duration::from_secs(5)));
    let started = Instant::now();
    let heard = hear_with(engine, question().with_silence_limit(Duration::from_millis(200)), CancelToken::new());
    assert!(matches!(heard.as_slice(), [StreamChunk::Failed(AiError::Inconclusive(_))]), "{heard:?}");
    assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
}

/// Says one word, and then nothing for longer than any test waits. It ignores the cancel token.
struct Stuck;

impl LlmEngine for Stuck {
    fn stream_chat(&self, _: ChatRequest, _: CancelToken, mut say: ChunkSink) -> Result<CompletionStats, AiError> {
        say(token("Well"));
        std::thread::sleep(Duration::from_secs(10));
        say(token("too late"));
        Ok(CompletionStats::default())
    }

    fn embed(&self, _: &[&str]) -> Result<Vec<Vec<f32>>, AiError> {
        Err(AiError::Unsupported("no embeddings".into()))
    }

    fn capabilities(&self) -> EngineCapabilities {
        EngineCapabilities { context_window: 1, accelerator: Accelerator::CpuNeon, estimated_ram_bytes: 0, ready: Ok(()) }
    }
}

#[test]
fn an_engine_that_never_returns_does_not_keep_the_store_waiting() {
    let started = Instant::now();
    let heard = hear_with(Stuck, question().with_silence_limit(Duration::from_millis(100)), CancelToken::new());
    assert_eq!(heard[0], token("Well"));
    assert!(matches!(&heard[1..], [StreamChunk::Failed(AiError::Inconclusive(why))] if why.contains("0.1 s")), "{heard:?}");

    let cancel = CancelToken::new();
    let button = cancel.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        button.cancel();
    });
    let heard = hear_with(Stuck, question(), cancel);
    assert!(matches!(heard.last(), Some(StreamChunk::Failed(AiError::Inconclusive(why))) if why.contains("cancelled")), "{heard:?}");
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
}

#[test]
fn a_request_cancelled_before_it_starts_was_not_executed() {
    let cancel = CancelToken::new();
    cancel.cancel();
    let heard = hear_with(MockLlmEngine::new(), question(), cancel);
    assert!(matches!(heard.as_slice(), [StreamChunk::Failed(AiError::NotExecuted(_))]), "{heard:?}");
}

#[cfg(feature = "remote-openai")]
#[test]
fn a_stream_that_breaks_off_is_not_a_complete_answer() {
    let heard = hear(stream_of(&[HELLO]));
    assert!(matches!(heard.as_slice(), [first, StreamChunk::Failed(AiError::Inconclusive(_))] if *first == token("Hello")), "{heard:?}");
}

#[cfg(feature = "remote-openai")]
#[test]
fn a_stream_is_complete_with_done_or_with_a_finish_reason() {
    for end in ["[DONE]", r#"{"choices":[{"delta":{},"finish_reason":"stop"}]}"#] {
        let events: &'static [&'static str] = Box::leak(Box::new([HELLO, end]));
        let heard = hear(stream_of(events));
        assert!(matches!(heard.as_slice(), [first, StreamChunk::Done(_)] if *first == token("Hello")), "{end}: {heard:?}");
    }
}

#[cfg(feature = "remote-openai")]
#[test]
fn no_failure_repeats_the_api_key() {
    let refused = server(|connection| {
        connection.write_all(b"HTTP/1.1 401 Unauthorized\r\ncontent-length: 0\r\n\r\n").unwrap();
    });
    assert!(!format!("{refused:?}").contains("hunter2"), "{refused:?}");
    let heard = hear(refused);
    assert!(matches!(heard.as_slice(), [StreamChunk::Failed(AiError::Blocked(_))]), "{heard:?}");

    let quoting = hear(stream_of(&[r#"{"error":{"message":"bad key sk-hunter2-hunter2-hunter2 for m"}}"#]));
    let [StreamChunk::Failed(AiError::Failed(why))] = quoting.as_slice() else { panic!("{quoting:?}") };
    assert!(why.contains("bad key") && !why.contains("hunter2"), "{why}");
}

#[cfg(feature = "remote-openai")]
#[test]
fn tools_are_refused_and_not_dropped() {
    let mut req = question();
    req.tools.push(ToolSpec { name: "pay".into(), description: String::new(), schema_json: "{}".into() });
    let heard = hear_with(RemoteOpenAiEngine::new("http://127.0.0.1:1", "m"), req, CancelToken::new());
    assert!(matches!(heard.as_slice(), [StreamChunk::Failed(AiError::Unsupported(_))]), "{heard:?}");
}

fn router(chain: Vec<MockLlmEngine>) -> HybridRouterEngine {
    HybridRouterEngine::new(chain.into_iter().map(|engine| Box::new(engine) as Box<dyn LlmEngine>).collect())
}

/// An engine that says it is ready, sends `words` and then fails.
fn broken(words: &[&str], why: AiError) -> MockLlmEngine {
    MockLlmEngine::new().with_answer(words.iter().map(ToString::to_string)).failing_with(why)
}

#[test]
fn the_router_asks_the_next_engine_when_a_ready_one_fails() {
    let heard = hear(router(vec![
        broken(&[], AiError::Blocked("no server".into())),
        MockLlmEngine::new().with_answer(["second".to_string()]),
    ]));
    assert!(matches!(heard.as_slice(), [first, StreamChunk::Done(_)] if *first == token("second")), "{heard:?}");
}

#[test]
fn the_router_never_joins_two_answers() {
    let heard = hear(router(vec![
        broken(&["half"], AiError::Failed("overloaded".into())),
        MockLlmEngine::new().with_answer(["whole".to_string()]),
    ]));
    assert!(matches!(heard.as_slice(), [first, StreamChunk::Failed(AiError::Failed(_))] if *first == token("half")), "{heard:?}");
}

/// Nothing is sent a second time on its own when the first may have been answered.
#[test]
fn the_router_does_not_ask_again_when_the_first_engine_may_have_answered() {
    let heard = hear(router(vec![
        broken(&[], AiError::Inconclusive("no answer".into())),
        MockLlmEngine::new().with_answer(["second".to_string()]),
    ]));
    assert!(matches!(heard.as_slice(), [StreamChunk::Failed(AiError::Inconclusive(_))]), "{heard:?}");
}

#[test]
fn a_heavy_request_starts_at_the_remote_engine_and_can_still_come_back() {
    let local = || MockLlmEngine::new().with_answer(["local".to_string()]);
    let remote = broken(&[], AiError::Blocked("no server".into())).with_accelerator(Accelerator::Remote);
    let heavy = router(vec![local(), remote]).with_heavy_reasoning_escalation(true);
    let heard = hear_with(heavy, question().with_thinking_budget(8192), CancelToken::new());
    assert_eq!(heard[0], token("local"), "{heard:?}");
}

#[test]
fn a_router_without_an_answer_says_what_each_engine_said() {
    let none = router(vec![MockLlmEngine::new().unavailable(), MockLlmEngine::new().unavailable()]);
    assert!(matches!(none.capabilities().ready, Err(AiError::Unsupported(_))));
    assert!(none.embed(&["x"]).is_err());
    let heard = hear(router(vec![MockLlmEngine::new().unavailable(), broken(&[], AiError::Blocked("no server".into()))]));
    let [StreamChunk::Failed(AiError::Blocked(why))] = heard.as_slice() else { panic!("{heard:?}") };
    assert!(why.contains("marked unavailable") && why.contains("no server"), "{why}");
    assert!(matches!(hear(router(Vec::new())).as_slice(), [StreamChunk::Failed(AiError::Unsupported(_))]));
}

/// The README may not offer an engine that says it cannot answer.
#[cfg(feature = "apple-foundation-models")]
#[test]
fn what_cannot_answer_says_so_at_once_and_the_readme_agrees() {
    let apple = scion_ai::AppleFoundationModelsEngine::new();
    assert!(matches!(apple.capabilities().ready, Err(AiError::Unsupported(_))));
    assert!(matches!(hear(apple).as_slice(), [StreamChunk::Failed(AiError::Unsupported(_))]));

    let readme = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../README.md")).unwrap();
    let row = readme.lines().find(|line| line.starts_with("| On-device AI |")).expect("the comparison has a row for it");
    let scion = row.split('|').nth(2).unwrap();
    assert!(scion.contains("Not yet"), "{scion}");
}

#[cfg(feature = "local-llama")]
#[test]
fn llama_says_that_it_is_unsupported() {
    let heard = hear(scion_ai::LlamaEngine::new());
    assert!(matches!(heard.as_slice(), [StreamChunk::Failed(AiError::Unsupported(_))]), "{heard:?}");
}
