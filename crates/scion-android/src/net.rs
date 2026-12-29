//! `scion::net` over the Android runner's `ScionNet` (`HttpURLConnection`: platform TLS, HTTP/2,
//! the network security config; WebSockets over the platform `SSLSocket`). No OkHttp, no Gradle.
//!
//! Requests start with one JNI call into `ScionNet` and run on its worker threads. Results come
//! back through `ScionNet.nativeOn*`, fill the awaiting future and wake its task, whose waker
//! posts a flush to the main `Looper`. Nothing polls.

use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use jni::errors::ThrowRuntimeExAndDefault;
use jni::objects::{Global, JByteArray, JClass, JObjectArray, JString, JValue};
use jni::sys::{jint, jlong};
use jni::{Env, EnvUnowned, jni_sig, jni_str};
use scion_net::ws::{EventSink, Message, Socket, SocketEvent};
use scion_net::{ChunkSink, Done, NetError, Request, Response, Transport};

struct Bridge {
    vm: jni::JavaVM,
    class: Global<JClass<'static>>,
}

/// `ScionNet`, resolved on the UI thread: worker threads attached from Rust only see the system
/// class loader, which cannot find app classes.
static BRIDGE: OnceLock<Bridge> = OnceLock::new();
static NEXT_ID: AtomicI64 = AtomicI64::new(1);

enum Route {
    Http { chunk: Option<ChunkSink>, done: Option<Done> },
    Socket(Option<EventSink>),
}

static ROUTES: Mutex<Option<HashMap<i64, Route>>> = Mutex::new(None);

fn routes<R>(f: impl FnOnce(&mut HashMap<i64, Route>) -> R) -> R {
    f(ROUTES.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert_default())
}

/// Resolves `ScionNet` and makes [`AndroidTransport`] the transport behind `scion::net`. Called
/// by `nativeInit` on the UI thread.
pub(crate) fn install(env: &mut Env<'_>) -> jni::errors::Result<()> {
    if BRIDGE.get().is_none() {
        let class = env.find_class(jni_str!("dev/scion/runner/ScionNet"))?;
        let _ = BRIDGE.set(Bridge { vm: env.get_java_vm()?, class: env.new_global_ref(&class)? });
    }
    scion_net::set_transport(Arc::new(AndroidTransport));
    Ok(())
}

/// Runs `f` with `ScionNet` on an attached thread.
fn call(f: impl FnOnce(&mut Env<'_>, &Global<JClass<'static>>) -> jni::errors::Result<()>) -> Result<(), NetError> {
    let bridge = BRIDGE.get().ok_or_else(|| NetError::Unsupported("ScionNet is not initialized".into()))?;
    bridge
        .vm
        .attach_current_thread(|env| f(env, &bridge.class))
        .map_err(|e: jni::errors::Error| NetError::Transport(e.to_string()))
}

fn string_array<'local>(env: &mut Env<'local>, pairs: &[(String, String)]) -> jni::errors::Result<JObjectArray<'local, JString<'local>>> {
    let empty = JString::from_str(env, "")?;
    let array = JObjectArray::<JString>::new(env, pairs.len() * 2, &empty)?;
    for (i, (name, value)) in pairs.iter().enumerate() {
        let (name, value) = (JString::from_str(env, name)?, JString::from_str(env, value)?);
        array.set_element(env, 2 * i, &name)?;
        array.set_element(env, 2 * i + 1, &value)?;
    }
    Ok(array)
}

/// The `ScionNet` transport.
#[derive(Clone, Copy, Debug, Default)]
pub struct AndroidTransport;

impl Transport for AndroidTransport {
    fn start(&self, request: Request, on_chunk: Option<ChunkSink>, done: Done) -> Box<dyn FnOnce() + Send> {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let stream = on_chunk.is_some();
        routes(|r| r.insert(id, Route::Http { chunk: on_chunk, done: Some(done) }));
        let timeout_ms = jint::try_from(request.timeout.as_millis()).unwrap_or(jint::MAX);
        let started = call(|env, class| {
            let method = JString::from_str(env, request.method.as_str())?;
            let url = JString::from_str(env, &request.url)?;
            let headers = string_array(env, &request.headers)?;
            let body = env.byte_array_from_slice(&request.body)?;
            env.call_static_method(
                class,
                jni_str!("start"),
                jni_sig!("(JLjava/lang/String;Ljava/lang/String;[Ljava/lang/String;[BIZ)V"),
                &[
                    JValue::Long(id),
                    JValue::Object(method.as_ref()),
                    JValue::Object(url.as_ref()),
                    JValue::Object(headers.as_ref()),
                    JValue::Object(body.as_ref()),
                    JValue::Int(timeout_ms),
                    JValue::Bool(stream),
                ],
            )?;
            Ok(())
        });
        if let Err(e) = started
            && let Some(Route::Http { done: Some(done), .. }) = routes(|r| r.remove(&id))
        {
            done(Err(e));
        }
        Box::new(move || {
            if routes(|r| r.remove(&id)).is_some() {
                let _ = call(|env, class| {
                    env.call_static_method(class, jni_str!("cancel"), jni_sig!("(J)V"), &[JValue::Long(id)])?;
                    Ok(())
                });
            }
        })
    }

    fn websocket(&self, url: &str, mut events: EventSink) -> Result<Box<dyn Socket>, NetError> {
        let messages = move |event: SocketEvent| {
            if event != SocketEvent::Opened {
                events(event);
            }
        };
        self.open_websocket(url, &[], Box::new(messages))
    }

    fn open_websocket(
        &self,
        url: &str,
        headers: &[(String, String)],
        events: EventSink,
    ) -> Result<Box<dyn Socket>, NetError> {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        routes(|r| r.insert(id, Route::Socket(Some(events))));
        let opened = call(|env, class| {
            let url = JString::from_str(env, url)?;
            let headers = string_array(env, headers)?;
            env.call_static_method(
                class,
                jni_str!("wsOpen"),
                jni_sig!("(JLjava/lang/String;[Ljava/lang/String;)V"),
                &[
                    JValue::Long(id),
                    JValue::Object(url.as_ref()),
                    JValue::Object(headers.as_ref()),
                ],
            )?;
            Ok(())
        });
        if let Err(e) = opened {
            routes(|r| r.remove(&id));
            return Err(e);
        }
        Ok(Box::new(AndroidSocket { id }))
    }
}

struct AndroidSocket {
    id: i64,
}

impl Socket for AndroidSocket {
    fn send(&self, message: Message) {
        let (text, bytes) = match message {
            Message::Text(t) => (true, t.into_bytes()),
            Message::Binary(b) => (false, b),
        };
        let _ = call(|env, class| {
            let data = env.byte_array_from_slice(&bytes)?;
            env.call_static_method(
                class,
                jni_str!("wsSend"),
                jni_sig!("(JZ[B)V"),
                &[JValue::Long(self.id), JValue::Bool(text), JValue::Object(data.as_ref())],
            )?;
            Ok(())
        });
    }

    fn close(&self) {
        // Closed by the app: no event follows.
        if routes(|r| r.remove(&self.id)).is_some() {
            let _ = call(|env, class| {
                env.call_static_method(class, jni_str!("wsClose"), jni_sig!("(J)V"), &[JValue::Long(self.id)])?;
                Ok(())
            });
        }
    }
}

/// `ScionNet` error kinds, as in `NetError`.
fn net_error(kind: jint, message: String) -> NetError {
    match kind {
        0 => NetError::Unsupported(message),
        2 => NetError::Timeout,
        3 => NetError::Cancelled,
        5 => NetError::Unreachable(message),
        _ => NetError::Transport(message),
    }
}

fn bytes(env: &Env<'_>, array: &JByteArray<'_>) -> jni::errors::Result<Vec<u8>> {
    if array.is_null() { Ok(Vec::new()) } else { env.convert_byte_array(array) }
}

/// Streamed body bytes of request `id` (worker thread).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionNet_nativeOnChunk<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    id: jlong,
    data: JByteArray<'caller>,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        let data = bytes(env, &data)?;
        let sink = routes(|r| match r.get_mut(&id) {
            Some(Route::Http { chunk, .. }) => chunk.take(),
            _ => None,
        });
        // Sinks run outside the lock: they wake tasks, which may start or cancel requests.
        if let Some(mut sink) = sink {
            sink(&data);
            routes(|r| {
                if let Some(Route::Http { chunk, .. }) = r.get_mut(&id) {
                    *chunk = Some(sink);
                }
            });
        }
        Ok(())
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

/// Request `id` finished (worker thread): `error < 0` on success, else a `NetError` kind.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_dev_scion_runner_ScionNet_nativeOnDone<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    id: jlong,
    status: jint,
    headers: JObjectArray<'caller, JString<'caller>>,
    body: JByteArray<'caller>,
    error: jint,
    message: JString<'caller>,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        let Some(Route::Http { done: Some(done), .. }) = routes(|r| r.remove(&id)) else { return Ok(()) };
        if error >= 0 {
            let message = if message.is_null() { String::new() } else { message.try_to_string(env)? };
            done(Err(net_error(error, message)));
            return Ok(());
        }
        let mut pairs = Vec::new();
        if !headers.is_null() {
            let len = headers.len(env)?;
            for i in (0..len.saturating_sub(1)).step_by(2) {
                let name = headers.get_element(env, i)?.try_to_string(env)?;
                let value = headers.get_element(env, i + 1)?.try_to_string(env)?;
                pairs.push((name.to_ascii_lowercase(), value));
            }
        }
        done(Ok(Response { status: u16::try_from(status).unwrap_or(0), headers: pairs, body: bytes(env, &body)? }));
        Ok(())
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

/// Socket `id` event (reader thread): 0 text, 1 binary, 2 closed cleanly, 3 failed (`reason`),
/// 4 opened.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionNet_nativeOnWsEvent<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    id: jlong,
    kind: jint,
    data: JByteArray<'caller>,
    reason: JString<'caller>,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        let event = match kind {
            0 => SocketEvent::Message(Message::Text(String::from_utf8_lossy(&bytes(env, &data)?).into_owned())),
            1 => SocketEvent::Message(Message::Binary(bytes(env, &data)?)),
            2 => SocketEvent::Closed(None),
            4 => SocketEvent::Opened,
            _ => SocketEvent::Closed(Some(if reason.is_null() {
                "connection lost".into()
            } else {
                reason.try_to_string(env)?
            })),
        };
        let closed = matches!(event, SocketEvent::Closed(_));
        let sink = routes(|r| match r.get_mut(&id) {
            Some(Route::Socket(sink)) => sink.take(),
            _ => None,
        });
        if let Some(mut sink) = sink {
            sink(event);
            routes(|r| {
                if closed {
                    r.remove(&id);
                } else if let Some(Route::Socket(slot)) = r.get_mut(&id) {
                    *slot = Some(sink);
                }
            });
        }
        Ok(())
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}
