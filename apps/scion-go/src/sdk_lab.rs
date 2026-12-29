//! Interactive **SDK & Hardware Lab** — a scrollable showcase that drives every Wave 1
//! `scion::sdk::*` capability with live controls and result readouts.
//!
//! Synchronous capabilities (permissions status, device/battery/network telemetry, secure store,
//! SQLite, filesystem, clipboard, brightness) update their readouts immediately on the UI thread.
//! Asynchronous capabilities (push token, camera/photo capture, media save, audio round-trip,
//! biometrics, location) deliver on OS callback threads, so they append to a thread-safe event log
//! that the **"↻ Refresh async results"** button snapshots onto the UI thread — this keeps the
//! reactive runtime single-threaded and sound (no cross-thread `Signal` writes).

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use scion::prelude::*;
use scion::sdk;

/// Shared, thread-safe Lab state written by async OS callbacks and snapshotted on the UI thread.
#[derive(Default)]
pub struct LabState {
    /// Rolling async event log (most-recent last).
    pub log: Vec<String>,
    /// Path of the most recently captured photo (for the MediaLibrary save button).
    pub last_photo: Option<PathBuf>,
    /// Path of the most recently recorded audio clip (for the AudioPlayer round-trip).
    pub last_audio: Option<PathBuf>,
}

/// Process-wide handle to [`LabState`].
pub type LabBus = Arc<Mutex<LabState>>;

/// Creates an empty [`LabBus`].
#[must_use]
pub fn new_bus() -> LabBus {
    Arc::new(Mutex::new(LabState::default()))
}

fn log(bus: &LabBus, line: impl Into<String>) {
    let mut st = bus.lock().unwrap_or_else(PoisonError::into_inner);
    st.log.push(line.into());
    let len = st.log.len();
    if len > 40 {
        st.log.drain(0..len - 40);
    }
}

fn snapshot(bus: &LabBus) -> String {
    let st = bus.lock().unwrap_or_else(PoisonError::into_inner);
    if st.log.is_empty() {
        "— run an async action, then tap ↻ —".to_string()
    } else {
        st.log.iter().rev().take(14).cloned().collect::<Vec<_>>().join("\n")
    }
}

/// Copy-able bundle of the Lab's reactive readout signals.
#[derive(Clone, Copy)]
pub struct LabHandles {
    /// Async event-log snapshot (refreshed on demand).
    pub event_log: Signal<String>,
    perm: Signal<String>,
    device: Signal<String>,
    battery: Signal<String>,
    network: Signal<String>,
    secure: Signal<String>,
    sqlite: Signal<String>,
    filesystem: Signal<String>,
    clipboard: Signal<String>,
    brightness: Signal<String>,
    systemui: Signal<String>,
    biometric: Signal<String>,
    torch_on: Signal<bool>,
    facing_front: Signal<bool>,
    keep_awake: Signal<bool>,
    audio_recording: Signal<bool>,
    zoom: Signal<f32>,
}

impl LabHandles {
    /// Creates all readout signals inside `rt`.
    pub fn new(rt: &mut Runtime) -> Self {
        let s = |rt: &mut Runtime, v: &str| rt.create_signal(v.to_string());
        Self {
            event_log: s(rt, "— run an async action, then tap ↻ —"),
            perm: s(rt, "—"),
            device: s(rt, "tap Read"),
            battery: s(rt, "tap Read"),
            network: s(rt, "tap Read"),
            secure: s(rt, "—"),
            sqlite: s(rt, "—"),
            filesystem: s(rt, "tap Read"),
            clipboard: s(rt, "—"),
            brightness: s(rt, "tap Read"),
            systemui: s(rt, "—"),
            biometric: s(rt, "tap Check"),
            torch_on: rt.create_signal(false),
            facing_front: rt.create_signal(false),
            keep_awake: rt.create_signal(false),
            audio_recording: rt.create_signal(false),
            zoom: rt.create_signal(1.0_f32),
        }
    }
}

// --- small UI helpers -------------------------------------------------------------------------

fn section(cx: &mut UiContext<'_>, theme: Theme, title: &str) {
    cx.text(title)
        .font_size(12.0)
        .font_weight(800)
        .text_color(theme.accent);
}

fn readout(cx: &mut UiContext<'_>, theme: Theme, label: &'static str, sig: Signal<String>) {
    cx.vstack(move |cx| {
        cx.text(label)
            .font_size(10.5)
            .font_weight(700)
            .text_color(theme.ink_muted);
        cx.reactive_text(move || sig.get())
            .font_size(12.0)
            .font_family("monospace")
            .text_color(theme.ink);
    })
    .width_pct(100.0)
    .gap(2.0);
}

fn card<F: FnOnce(&mut UiContext<'_>) + 'static>(cx: &mut UiContext<'_>, theme: Theme, body: F) {
    cx.vstack(body)
        .width_pct(100.0)
        .padding(Insets::all(12.0))
        .gap(8.0)
        .background(theme.surface_elevated)
        .corner_radius(theme.radius_card)
        .border(1.0, theme.hairline);
}

fn chip<'a>(cx: &'a mut UiContext<'_>, theme: Theme, label: &str) -> NodeBuilder<'a> {
    cx.button(label)
        .font_size(12.0)
        .font_weight(700)
        .text_color(theme.ink)
        .background(theme.chip_bg)
        .corner_radius(8.0)
        .border(1.0, theme.hairline)
        .min_height(38.0)
        .padding(Insets { top: 6.0, bottom: 6.0, left: 12.0, right: 12.0 })
}

fn accent_btn<'a>(cx: &'a mut UiContext<'_>, theme: Theme, label: &str) -> NodeBuilder<'a> {
    cx.button(label)
        .font_size(12.0)
        .font_weight(700)
        .text_color(theme.accent_ink)
        .background(theme.accent)
        .corner_radius(8.0)
        .min_height(38.0)
        .padding(Insets { top: 6.0, bottom: 6.0, left: 12.0, right: 12.0 })
}

// --- the Lab ----------------------------------------------------------------------------------

/// Builds the SDK & Hardware Lab inside the current runtime build pass.
#[allow(clippy::too_many_lines, reason = "the Lab is one flat declarative screen building every SDK control group inline")]
pub fn build_sdk_lab(cx: &mut UiContext<'_>, theme: Theme, h: LabHandles, bus: &LabBus) {
    cx.scroll_view(ScrollAxis::Vertical, move |cx| {
        let bus = bus.clone();
        cx.vstack(move |cx| {
            cx.text("SDK & HARDWARE LAB")
                .font_size(11.0)
                .font_weight(800)
                .text_color(theme.accent);
            cx.text("Every Wave 1 native capability, live.")
                .font_size(18.0)
                .font_weight(700)
                .text_color(theme.ink);

            // Global async-result refresh + log.
            {
                let bus_r = bus.clone();
                card(cx, theme, move |cx| {
                    accent_btn(cx, theme, "↻ Refresh async results")
                        .tag("lab_refresh")
                        .width_pct(100.0)
                        .on_tap(move || {
                            // Fold any live QR payloads into the log, then snapshot to the UI thread.
                            for r in scion_platform::qr::drain_scanned_qr() {
                                log(&bus_r, format!("QR: {}", r.payload));
                            }
                            h.event_log.set(snapshot(&bus_r));
                        });
                    readout(cx, theme, "ASYNC EVENT LOG", h.event_log);
                });
            }

            // ---------------------------------------------------------------- Push & Permissions
            section(cx, theme, "PUSH & PERMISSIONS");
            {
                let bus_tok = bus.clone();
                card(cx, theme, move |cx| {
                    readout(cx, theme, "PERMISSION STATUS", h.perm);
                    cx.hstack(move |cx| {
                        chip(cx, theme, "Check Notif").on_tap(move || {
                            h.perm.set(format!("notifications: {:?}", sdk::permissions::status(sdk::permissions::Permission::Notifications)));
                        });
                        chip(cx, theme, "Request Notif").on_tap(move || {
                            h.perm.set(format!("notifications: {:?}", sdk::permissions::request(sdk::permissions::Permission::Notifications)));
                        });
                    })
                    .width_pct(100.0)
                    .gap(8.0);
                    cx.hstack(move |cx| {
                        accent_btn(cx, theme, "Schedule 5s Notif").on_tap(move || {
                            let n = sdk::push::LocalNotification {
                                id: 1,
                                title: "Scion Go".into(),
                                body: "SDK Lab local notification fired.".into(),
                                delay_secs: 5,
                                badge: Some(1),
                            };
                            let _ = sdk::push::schedule_local(&n);
                        });
                        chip(cx, theme, "Clear Badge").on_tap(move || sdk::push::set_badge(0));
                    })
                    .width_pct(100.0)
                    .gap(8.0);
                    accent_btn(cx, theme, "Register APNs Token")
                        .width_pct(100.0)
                        .on_tap(move || {
                            let bus_cb = bus_tok.clone();
                            sdk::push::on_token(move |t| {
                                log(&bus_cb, format!("APNs token: {}", t.token));
                            });
                            match sdk::push::register() {
                                Ok(()) => log(&bus_tok, "push::register() ok — awaiting on_token"),
                                Err(e) => log(&bus_tok, format!("push::register() err: {e}")),
                            }
                        });
                });
            }

            // ---------------------------------------------------------------- Camera & Media
            section(cx, theme, "CAMERA & MEDIA");
            {
                let bus_cap = bus.clone();
                let bus_save = bus.clone();
                let bus_pick = bus.clone();
                let bus_rec = bus.clone();
                let bus_play = bus.clone();
                card(cx, theme, move |cx| {
                    cx.text("Live camera preview")
                        .font_size(10.5)
                        .font_weight(700)
                        .text_color(theme.ink_muted);
                    cx.platform_view(sdk::camera::CAMERA_PREVIEW_SLOT)
                        .tag("lab_camera_preview")
                        .width_pct(100.0)
                        .height(Dimension::Px(180.0))
                        .corner_radius(10.0)
                        .background(0x090B_10FF);
                    cx.hstack(move |cx| {
                        accent_btn(cx, theme, "Capture Photo").on_tap(move || {
                            let bus_cb = bus_cap.clone();
                            sdk::camera::capture_photo(Box::new(move |res| match res {
                                Ok(m) => {
                                    let size = std::fs::metadata(&m.path).map(|md| md.len()).unwrap_or(0);
                                    {
                                        let mut st = bus_cb.lock().unwrap_or_else(PoisonError::into_inner);
                                        st.last_photo = Some(m.path.clone());
                                        st.log.push(format!("Photo: {} ({size} bytes)", m.path.display()));
                                    }
                                }
                                Err(e) => log(&bus_cb, format!("capture err: {e}")),
                            }));
                        });
                        chip(cx, theme, "Torch").on_tap(move || {
                            h.torch_on.update(|v| *v = !*v);
                            sdk::camera::toggle_torch(h.torch_on.get());
                        });
                        chip(cx, theme, "Flip").on_tap(move || {
                            h.facing_front.update(|v| *v = !*v);
                            let f = if h.facing_front.get() { sdk::camera::CameraFacing::Front } else { sdk::camera::CameraFacing::Back };
                            sdk::camera::switch_camera(f);
                        });
                    })
                    .width_pct(100.0)
                    .gap(8.0);
                    cx.hstack(move |cx| {
                        chip(cx, theme, "Zoom −").on_tap(move || {
                            h.zoom.update(|z| *z = (*z / 1.25).max(1.0));
                            sdk::camera::set_zoom(h.zoom.get());
                        });
                        cx.reactive_text(move || format!("{:.2}×", h.zoom.get()))
                            .font_size(12.0)
                            .font_family("monospace")
                            .text_color(theme.ink)
                            .flex_grow(1.0);
                        chip(cx, theme, "Zoom +").on_tap(move || {
                            h.zoom.update(|z| *z = (*z * 1.25).min(8.0));
                            sdk::camera::set_zoom(h.zoom.get());
                        });
                    })
                    .width_pct(100.0)
                    .align_items(Align::Center)
                    .gap(8.0);
                    cx.hstack(move |cx| {
                        chip(cx, theme, "Pick Photo").on_tap(move || {
                            let bus_cb = bus_pick.clone();
                            sdk::photos::pick(sdk::photos::PhotoPickerOptions::default(), Box::new(move |res| match res {
                                Ok(items) => log(&bus_cb, format!("Picked {} item(s)", items.len())),
                                Err(e) => log(&bus_cb, format!("pick err: {e}")),
                            }));
                        });
                        chip(cx, theme, "Save Last Photo").on_tap(move || {
                            let path = bus_save.lock().unwrap_or_else(PoisonError::into_inner).last_photo.clone();
                            match path {
                                Some(p) => {
                                    let bus_cb = bus_save.clone();
                                    sdk::media_library::save_image(p, Box::new(move |res| match res {
                                        Ok(id) => log(&bus_cb, format!("Saved to library: {id}")),
                                        Err(e) => log(&bus_cb, format!("save err: {e}")),
                                    }));
                                }
                                None => log(&bus_save, "No captured photo yet"),
                            }
                        });
                    })
                    .width_pct(100.0)
                    .gap(8.0);
                    cx.hstack(move |cx| {
                        accent_btn(cx, theme, "Start Rec").on_tap(move || {
                            let path = sdk::filesystem::cache_dir().join("scion-lab-rec.m4a");
                            match sdk::audio::start_recording(&path) {
                                Ok(()) => {
                                    h.audio_recording.set(true);
                                    bus_rec.lock().unwrap_or_else(PoisonError::into_inner).last_audio = Some(path);
                                    log(&bus_rec, "Recording…");
                                }
                                Err(e) => log(&bus_rec, format!("rec err: {e}")),
                            }
                        });
                        chip(cx, theme, "Stop & Play").on_tap(move || {
                            if sdk::audio::is_recording() {
                                match sdk::audio::stop_recording() {
                                    Ok(p) => {
                                        h.audio_recording.set(false);
                                        match sdk::audio::play(&p, false, 1.0) {
                                            Ok(id) => log(&bus_play, format!("Playing clip (sound #{})", id.0)),
                                            Err(e) => log(&bus_play, format!("play err: {e}")),
                                        }
                                    }
                                    Err(e) => log(&bus_play, format!("stop err: {e}")),
                                }
                            } else {
                                log(&bus_play, "Not recording");
                            }
                        });
                    })
                    .width_pct(100.0)
                    .gap(8.0);
                    cx.text("Video playback")
                        .font_size(10.5)
                        .font_weight(700)
                        .text_color(theme.ink_muted);
                    cx.platform_view(sdk::video::VIDEO_VIEW_SLOT)
                        .tag("lab_video_view")
                        .width_pct(100.0)
                        .height(Dimension::Px(170.0))
                        .corner_radius(10.0)
                        .background(0x090B_10FF);
                    cx.hstack(move |cx| {
                        accent_btn(cx, theme, "Load Sample").on_tap(move || {
                            let _ = sdk::video::load("https://commondatastorage.googleapis.com/gtv-videos-bucket/sample/BigBuckBunny.mp4");
                        });
                        chip(cx, theme, "Play").on_tap(sdk::video::play);
                        chip(cx, theme, "Pause").on_tap(sdk::video::pause);
                    })
                    .width_pct(100.0)
                    .gap(8.0);
                });
            }

            // ---------------------------------------------------------------- Identity & Location
            section(cx, theme, "IDENTITY & LOCATION");
            {
                let bus_bio = bus.clone();
                let bus_loc = bus.clone();
                card(cx, theme, move |cx| {
                    readout(cx, theme, "BIOMETRICS", h.biometric);
                    cx.hstack(move |cx| {
                        chip(cx, theme, "Check").on_tap(move || {
                            let a = sdk::biometrics::availability();
                            h.biometric.set(format!("{:?} · can_auth={}", a.kind, a.can_authenticate));
                        });
                        accent_btn(cx, theme, "Authenticate").on_tap(move || {
                            let bus_cb = bus_bio.clone();
                            let opts = sdk::biometrics::BiometricPromptOptions {
                                reason: "Unlock the SDK Lab".into(),
                                fallback_to_passcode: true,
                                title: "Scion Go".into(),
                                subtitle: "Biometric demo".into(),
                            };
                            sdk::biometrics::authenticate(opts, Box::new(move |res| match res {
                                Ok(o) => log(&bus_cb, format!("Biometric ok: {o:?}")),
                                Err(e) => log(&bus_cb, format!("Biometric err: {e}")),
                            }));
                        });
                    })
                    .width_pct(100.0)
                    .gap(8.0);
                    cx.hstack(move |cx| {
                        accent_btn(cx, theme, "Get Location").on_tap(move || {
                            let bus_cb = bus_loc.clone();
                            sdk::location::current_position(sdk::location::LocationOptions::default(), Box::new(move |res| match res {
                                Ok(l) => log(&bus_cb, format!("{:.5}, {:.5} (±{:.0}m)", l.latitude, l.longitude, l.accuracy_m)),
                                Err(e) => log(&bus_cb, format!("location err: {e}")),
                            }));
                        });
                        chip(cx, theme, "Req When-In-Use").on_tap(move || {
                            sdk::location::request_permission(sdk::location::LocationAccess::WhenInUse);
                        });
                    })
                    .width_pct(100.0)
                    .gap(8.0);
                });
            }

            // ---------------------------------------------------------------- Storage & Files
            section(cx, theme, "STORAGE & FILES");
            {
                let bus_doc = bus.clone();
                card(cx, theme, move |cx| {
                    readout(cx, theme, "SECURE STORE", h.secure);
                    accent_btn(cx, theme, "SecureStore round-trip")
                        .width_pct(100.0)
                        .on_tap(move || {
                            let r = (|| -> Result<String, scion_platform::PlatformError> {
                                sdk::secure_store::set("lab_token", "s3cr3t-42")?;
                                let got = sdk::secure_store::get("lab_token")?.unwrap_or_default();
                                sdk::secure_store::delete("lab_token")?;
                                let after = sdk::secure_store::contains("lab_token")?;
                                Ok(format!("set/get='{got}' · deleted(contains={after})"))
                            })();
                            h.secure.set(match r { Ok(s) => s, Err(e) => format!("err: {e}") });
                        });
                    readout(cx, theme, "SQLITE", h.sqlite);
                    accent_btn(cx, theme, "SQLite insert/query/rollback")
                        .width_pct(100.0)
                        .on_tap(move || {
                            let r = (|| -> Result<String, scion_platform::PlatformError> {
                                let mut db = sdk::sqlite::Database::open_in_memory()?;
                                db.execute("CREATE TABLE t(id INTEGER, name TEXT)", &[])?;
                                db.execute("INSERT INTO t VALUES(?1, ?2)", &[sdk::sqlite::SqlValue::Integer(1), sdk::sqlite::SqlValue::Text("scion".into())])?;
                                let rows = db.query("SELECT name FROM t", &[])?;
                                let rolled = db.transaction(|tx| {
                                    tx.execute("INSERT INTO t VALUES(?1, ?2)", &[sdk::sqlite::SqlValue::Integer(2), sdk::sqlite::SqlValue::Text("ghost".into())])?;
                                    Err::<(), _>(scion_platform::PlatformError::System("intentional rollback".into()))
                                });
                                let after = db.query("SELECT id FROM t", &[])?;
                                Ok(format!("rows={} rollback={} final={}", rows.len(), rolled.is_err(), after.len()))
                            })();
                            h.sqlite.set(match r { Ok(s) => s, Err(e) => format!("err: {e}") });
                        });
                    readout(cx, theme, "FILESYSTEM", h.filesystem);
                    cx.hstack(move |cx| {
                        chip(cx, theme, "Read Paths").on_tap(move || {
                            h.filesystem.set(format!(
                                "docs={}\ncache={}\nsupport={}",
                                sdk::filesystem::documents_dir().display(),
                                sdk::filesystem::cache_dir().display(),
                                sdk::filesystem::app_support_dir().display(),
                            ));
                        });
                        chip(cx, theme, "Pick Document").on_tap(move || {
                            let bus_cb = bus_doc.clone();
                            sdk::document_picker::pick(sdk::document_picker::DocumentPickerOptions { copy_to_cache: true, ..Default::default() }, Box::new(move |res| match res {
                                Ok(docs) => log(&bus_cb, format!("Picked {} doc(s)", docs.len())),
                                Err(e) => log(&bus_cb, format!("doc err: {e}")),
                            }));
                        });
                    })
                    .width_pct(100.0)
                    .gap(8.0);
                });
            }

            // ---------------------------------------------------------------- UX & Device
            section(cx, theme, "UX & DEVICE");
            card(cx, theme, move |cx| {
                cx.text("Haptics")
                    .font_size(10.5)
                    .font_weight(700)
                    .text_color(theme.ink_muted);
                cx.hstack(move |cx| {
                    chip(cx, theme, "Light").on_tap(|| sdk::haptics::impact(sdk::haptics::ImpactStyle::Light));
                    chip(cx, theme, "Medium").on_tap(|| sdk::haptics::impact(sdk::haptics::ImpactStyle::Medium));
                    chip(cx, theme, "Heavy").on_tap(|| sdk::haptics::impact(sdk::haptics::ImpactStyle::Heavy));
                    chip(cx, theme, "Select").on_tap(sdk::haptics::selection);
                })
                .width_pct(100.0)
                .gap(6.0);
                cx.hstack(move |cx| {
                    chip(cx, theme, "Success").on_tap(|| sdk::haptics::notification(sdk::haptics::NotificationFeedback::Success));
                    chip(cx, theme, "Warning").on_tap(|| sdk::haptics::notification(sdk::haptics::NotificationFeedback::Warning));
                    chip(cx, theme, "Error").on_tap(|| sdk::haptics::notification(sdk::haptics::NotificationFeedback::Error));
                })
                .width_pct(100.0)
                .gap(6.0);

                readout(cx, theme, "CLIPBOARD", h.clipboard);
                cx.hstack(move |cx| {
                    chip(cx, theme, "Copy").on_tap(move || {
                        sdk::clipboard::set_string("Copied from Scion Go SDK Lab");
                        h.clipboard.set("copied".into());
                    });
                    chip(cx, theme, "Paste").on_tap(move || {
                        h.clipboard.set(format!("paste: {:?}", sdk::clipboard::get_string()));
                    });
                    chip(cx, theme, "Share").on_tap(move || {
                        let _ = sdk::share::share_text("Shared from Scion Go SDK Lab", "Scion Go");
                    });
                    chip(cx, theme, "Browser").on_tap(move || {
                        let _ = sdk::browser::open("https://scion.dev", sdk::browser::BrowserOptions::default());
                    });
                })
                .width_pct(100.0)
                .gap(6.0);

                readout(cx, theme, "SYSTEM UI", h.systemui);
                cx.hstack(move |cx| {
                    chip(cx, theme, "Keep Awake").on_tap(move || {
                        h.keep_awake.update(|v| *v = !*v);
                        sdk::system_ui::set_keep_awake(h.keep_awake.get());
                        h.systemui.set(format!("keep_awake={}", h.keep_awake.get()));
                    });
                    chip(cx, theme, "Brightness").on_tap(move || {
                        h.brightness.set(format!("{:.0}%", sdk::system_ui::get_brightness() * 100.0));
                    });
                    chip(cx, theme, "Rotate All").on_tap(move || {
                        sdk::system_ui::set_orientation(sdk::system_ui::OrientationLock::All);
                        h.systemui.set("orientation=All".into());
                    });
                })
                .width_pct(100.0)
                .gap(6.0);
                readout(cx, theme, "BRIGHTNESS", h.brightness);

                readout(cx, theme, "DEVICE", h.device);
                readout(cx, theme, "BATTERY", h.battery);
                readout(cx, theme, "NETWORK", h.network);
                accent_btn(cx, theme, "Read Device Telemetry")
                    .width_pct(100.0)
                    .on_tap(move || {
                        let d = sdk::device::info();
                        h.device.set(format!("{} {} · {} {}", d.brand, d.model, d.os_name, d.os_version));
                        let b = sdk::device::battery();
                        h.battery.set(format!("{:.0}% · {:?} · lowpower={}", (b.level.max(0.0)) * 100.0, b.state, b.low_power_mode));
                        let n = sdk::network::status();
                        h.network.set(format!("{:?} · connected={} · expensive={}", n.kind, n.is_connected, n.is_expensive));
                    });
            });

            // Honest platform-notes footer.
            cx.text("Platform notes: Android camera::start_recording returns Unavailable; Android VideoView mute is a no-op; Android local notifications fire via Handler.postDelayed (process-lived); APNs tokens require a signed .mobileprovision with aps-environment.")
                .font_size(10.0)
                .text_color(theme.ink_muted)
                .width_pct(100.0);
        })
        .width_pct(100.0)
        .padding(Insets::all(14.0))
        .gap(10.0);
    })
    .width_pct(100.0)
    .flex_grow(1.0);
}
