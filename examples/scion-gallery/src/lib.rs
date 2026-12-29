//! `scion-gallery` — the living catalog of Scion's first-party design system.
//!
//! One adaptive app (bottom glass dock on phones, side rail on wide tablets) with six tabs:
//!
//! 1. **Catalog** — every control, field, feedback, overlay, and media primitive, plus the
//!    **theme lab**: all five presets rendered side by side in light and dark.
//! 2. **Social** — the flagship `SocialFeed` screen (composer, stories, posts, comments, profile).
//! 3. **Store** — the flagship `Storefront` (hero carousel, filters, listing grid, reviews,
//!    order summary, tracking timeline, booking, sticky checkout).
//! 4. **Chat** — the flagship `ChatRoom` (inbox + thread in a master/detail split).
//! 5. **Stats** — the flagship fintech / SaaS `Dashboard` (KPIs, ledger, accounts).
//!
//! Every screen is plain Safe Rust over native views. [`build_gallery`] is the testable entry
//! point used by the multi-viewport audit in `tests/`.

#![deny(unsafe_code)]
#![warn(missing_docs)]

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use scion_ui::prelude::*;
use scion_ui::virtualize::{virtual_grid, virtual_list};

/// Gallery tabs in navigation order: `(symbol, label)` (five, per the tab-bar guideline).
pub const TABS: [(&str, &str); 5] = [
    ("person.2", "Feed"),
    ("bag", "Store"),
    ("bubble.left.and.bubble.right", "Chat"),
    ("chart.bar", "Money"),
    ("wand.and.stars", "Lab"),
];

/// Lab sub-pages, in segmented-control order.
pub const LAB_PAGES: [&str; 9] =
    ["Themes", "Motion", "Recipes", "Components", "Shaders", "Lists", "Physics", "Display", "Native"];

/// Live appearance choice in the theme lab.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Appearance {
    /// Follow the system light / dark setting.
    #[default]
    System,
    /// Force light.
    Light,
    /// Force dark.
    Dark,
}

/// Gallery selections that survive a live rebuild (kept outside the runtime on purpose).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GalleryState {
    /// Active preset.
    pub preset: Preset,
    /// Appearance override.
    pub appearance: Appearance,
    /// Tab to reopen after a rebuild.
    pub tab: usize,
    /// Lab sub-page to reopen after a rebuild.
    pub lab: usize,
}

thread_local! {
    // Already `const`: clippy reports `missing_const_for_thread_local` here on Android only.
    #[allow(clippy::missing_const_for_thread_local, reason = "false positive on the Android target")]
    static STATE: std::cell::Cell<GalleryState> = const { std::cell::Cell::new(GalleryState {
        preset: Preset::Editorial,
        appearance: Appearance::System,
        tab: 0,
        lab: 0,
    }) };
}

/// Current gallery selections.
#[must_use]
pub fn gallery_state() -> GalleryState {
    STATE.with(std::cell::Cell::get)
}

/// Switches preset / appearance and rebuilds the whole app live on its next frame.
pub fn switch_theme(preset: Preset, appearance: Appearance) {
    STATE.with(|s| {
        let mut st = s.get();
        st.preset = preset;
        st.appearance = appearance;
        s.set(st);
    });
    request_rebuild();
}

/// Maximum centered content width on expanded viewports.
pub const MAX_CONTENT_WIDTH: f32 = 1040.0;

/// Live handles a test (or a debug hook) can drive after [`build_gallery`].
#[derive(Clone, Copy, Debug)]
pub struct GalleryHandles {
    /// Active tab index into [`TABS`].
    pub tab: Signal<usize>,
    /// Bottom sheet visibility.
    pub sheet: Signal<bool>,
    /// Alert dialog visibility.
    pub alert: Signal<bool>,
    /// Action sheet visibility.
    pub actions: Signal<bool>,
    /// Toast visibility.
    pub toast: Signal<bool>,
    /// Lab sub-page index into [`LAB_PAGES`].
    pub catalog: Signal<usize>,
    /// Feed photo lightbox (hero morph from collage tiles).
    pub lightbox: Lightbox,
    /// Store product-detail sheet (hero morph from listing stages).
    pub detail: ProductDetail,
}

/// `run_app` builder: the Editorial preset following the system light/dark appearance.
/// Debug builds honor `SCION_GALLERY_PRESET=<editorial|social|fintech|warm|midnight>` and
/// `SCION_GALLERY_TAB=<0..4>` / `SCION_GALLERY_THEMES=1` for screenshot automation.
pub fn build_app(rt: &mut Runtime) {
    // `scion bench` launches the gallery with `SCION_BENCH=<scenario>`.
    if scion_ui::bench::mount_from_env(rt) {
        return;
    }
    register_native_demo_views();
    // Reassigned only by the debug screenshot automation below.
    #[cfg_attr(not(debug_assertions), allow(unused_mut))]
    let mut state = gallery_state();
    #[cfg(debug_assertions)]
    if let Some(p) = std::env::var("SCION_GALLERY_PRESET").ok().and_then(|name| {
        Preset::ALL.into_iter().find(|p| p.name().replace(' ', "").eq_ignore_ascii_case(&name.replace(' ', "")))
    }) {
        state.preset = p;
        STATE.with(|s| s.set(state));
    }
    rt.set_appearance(match state.appearance {
        Appearance::System => scion_ui::prelude::Appearance::System,
        Appearance::Light => scion_ui::prelude::Appearance::Light,
        Appearance::Dark => scion_ui::prelude::Appearance::Dark,
    });
    let handles = build_gallery(rt, state.preset);
    handles.tab.set(state.tab);
    handles.catalog.set(state.lab);
    // Live FPS / jank HUD in debug builds (a no-op in release); `SCION_PERF_OVERLAY=0` hides it.
    if std::env::var("SCION_PERF_OVERLAY").is_ok_and(|v| v == "0") {
        ScionPerfOverlay::hide();
    } else {
        ScionPerfOverlay::show();
    }
    let tab = handles.tab;
    rt.build(|cx| cx.use_effect(move || ScionPerfOverlay::set_route(TABS[tab.get().min(TABS.len() - 1)].1)));
    #[cfg(debug_assertions)]
    {
        if let Some(tab) = std::env::var("SCION_GALLERY_TAB").ok().and_then(|t| t.parse::<usize>().ok()) {
            handles.tab.set(tab.min(TABS.len() - 1));
        }
        // Screenshot automation for the live rebuild path: switch preset after launch.
        if let Some(p) = std::env::var("SCION_GALLERY_DEMO_SWITCH").ok().and_then(|name| {
            Preset::ALL.into_iter().find(|p| p.name().replace(' ', "").eq_ignore_ascii_case(&name.replace(' ', "")))
        }) && gallery_state().preset != p
        {
            rt.schedule_after(2_000, move || switch_theme(p, Appearance::System));
        }
        if let Some(lab) = std::env::var("SCION_GALLERY_LAB").ok().and_then(|t| t.parse::<usize>().ok()) {
            handles.catalog.set(lab.min(LAB_PAGES.len() - 1));
        }
        // Hero automation: `lightbox:N` / `detail:N` opens at 2s and closes at 4s.
        if let Some((kind, n)) = std::env::var("SCION_GALLERY_HERO").ok().and_then(|v| {
            let (k, n) = v.split_once(':')?;
            Some((k.to_string(), n.parse::<usize>().ok()?))
        }) {
            let (lightbox, detail) = (handles.lightbox, handles.detail);
            let lb = kind == "lightbox";
            handles.tab.set(if lb { 0 } else { 1 });
            rt.schedule_after(2_000, move || if lb { lightbox.show(n) } else { detail.show(n) });
            rt.schedule_after(4_000, move || if lb { lightbox.close() } else { detail.close() });
        }
    }
}

/// Builds the full gallery with `preset` (resolved for the viewport's dark mode) into `rt`.
pub fn build_gallery(rt: &mut Runtime, preset: Preset) -> GalleryHandles {
    let vp = rt.viewport();
    let theme = preset.theme(vp.dark_mode);
    let handles = GalleryHandles {
        tab: rt.create_signal(0usize),
        sheet: rt.create_signal(false),
        alert: rt.create_signal(false),
        actions: rt.create_signal(false),
        toast: rt.create_signal(false),
        catalog: rt.create_signal(0usize),
        lightbox: Lightbox::from_signals(rt.create_signal(false), rt.create_signal(0), feed_media(theme).len()),
        detail: ProductDetail::from_signals(rt.create_signal(false), rt.create_signal(0), listings().len()),
    };
    let (lightbox, detail) = (handles.lightbox, handles.detail);
    let tab = handles.tab;
    rt.build(move |cx| {
        let bag = cx.create_signal(0u32);
        cx.zstack(move |cx| {
            cx.screen(move |cx| {
                adaptive_nav(
                    cx,
                    "Scion",
                    &TABS,
                    theme,
                    move |i| tab.get() == i,
                    move |i| {
                        tab.set(i);
                        STATE.with(|s| {
                            let mut st = s.get();
                            st.tab = i;
                            s.set(st);
                        });
                    },
                    move |cx| {
                        page(cx, 0, tab, theme, move |cx| social_page(cx, theme, lightbox));
                        storefront(cx, tab, theme, detail, bag);
                        page(cx, 2, tab, theme, |cx| chat_page(cx, theme));
                        page(cx, 3, tab, theme, |cx| dashboard_page(cx, theme));
                        page(cx, 4, tab, theme, move |cx| catalog_page(cx, theme, handles));
                    },
                );
            })
            // Screen owns top/left/right; the tab dock owns the home-indicator inset.
            .tag(SAFE_NO_BOTTOM_TAG)
            .background(theme.surface)
            .avoid_keyboard(KeyboardBehavior::PadBottom)
            .width(Dimension::Percent(100.0))
            .height(Dimension::Percent(100.0));
            overlays(cx, theme, handles);
            media_lightbox(cx, lightbox, &feed_media(theme), theme);
            product_detail(cx, detail, &listings(), theme, move |_| {
                bag.update(|b| *b += 1);
                detail.close();
            });
        })
        .width(Dimension::Px(vp.width))
        .height(Dimension::Px(vp.height))
        .on_compact(move |s| s.width(Dimension::Percent(100.0)).height(Dimension::Percent(100.0)))
        .on_medium(move |s| s.width(Dimension::Percent(100.0)).height(Dimension::Percent(100.0)))
        .on_expanded(move |s| s.width(Dimension::Percent(100.0)).height(Dimension::Percent(100.0)));
    });
    handles
}

/// Horizontal page gutter: 16pt below 390pt, 20pt from 390pt, 32pt on expanded viewports.
#[must_use]
pub fn gutter(width: f32) -> f32 {
    if width >= 840.0 {
        32.0
    } else if width >= 390.0 {
        20.0
    } else {
        16.0
    }
}

/// A tab page: a vertical scroller (reset to the top on every tab switch) holding a centered,
/// max-width content column with fluid gutters.
fn page(
    cx: &mut UiContext<'_>,
    index: usize,
    tab: Signal<usize>,
    theme: Theme,
    body: impl FnOnce(&mut UiContext<'_>),
) {
    let vp = cx.viewport();
    let g = gutter(vp.width);
    let scroll = cx
        .scroll_view(ScrollAxis::Vertical, move |cx| {
            column(cx, g, theme, body);
        })
        .width(Dimension::Percent(100.0))
        .flex_grow(1.0)
        .min_height(Dimension::Px(0.0));
    reset_scroll_on(scroll, move || tab.get() as u64)
        .reactive(move |patch| patch.set_hidden(tab.get() != index));
}

/// The centered max-width content column with responsive gutters.
fn column(cx: &mut UiContext<'_>, g: f32, theme: Theme, body: impl FnOnce(&mut UiContext<'_>)) {
    cx.vstack(body)
        .gap(theme.xl)
        .padding(Insets {
            top: theme.l,
            bottom: theme.xxl,
            left: g,
            right: g,
        })
        .width(Dimension::Percent(100.0))
        .max_width(MAX_CONTENT_WIDTH)
        .align_self(Align::Center)
        .on_medium(|s| s.padding(Insets { top: theme.l, bottom: theme.xxl, left: 20.0, right: 20.0 }))
        .on_expanded(|s| s.padding(Insets { top: theme.xl, bottom: theme.xxl, left: 32.0, right: 32.0 }));
}

fn section(cx: &mut UiContext<'_>, title: &str, theme: Theme, body: impl FnOnce(&mut UiContext<'_>)) {
    let title = title.to_string();
    cx.vstack(move |cx| {
        styled_text(cx, title, TextStyle::title(theme));
        body(cx);
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0));
}

fn header(cx: &mut UiContext<'_>, eyebrow: &str, title: &str, theme: Theme) {
    let eyebrow = eyebrow.to_uppercase();
    let title = title.to_string();
    cx.vstack(move |cx| {
        styled_text(cx, eyebrow, TextStyle::caption(theme).weight(800));
        styled_text(cx, title, TextStyle::display(theme));
    })
    .gap(theme.xs)
    .width(Dimension::Percent(100.0));
}

// ---------------------------------------------------------------------------------------------
// 1. Components
// ---------------------------------------------------------------------------------------------

fn catalog_page(cx: &mut UiContext<'_>, theme: Theme, h: GalleryHandles) {
    // Eight sub-pages: a scrolling chip rail keeps every target 44pt on a 320pt phone.
    filter_chip_rail(cx, &LAB_PAGES, h.catalog, theme);
    let pages: [fn(&mut UiContext<'_>, Theme, GalleryHandles); 9] = [
        |cx, t, _| themes_page(cx, t),
        motion_page,
        |cx, t, _| recipes_page(cx, t),
        components_page,
        |cx, t, _| shaders_page(cx, t),
        |cx, t, _| lists_page(cx, t),
        |cx, t, _| physics_page(cx, t),
        |cx, t, _| display_page(cx, t),
        |cx, t, _| native_page(cx, t),
    ];
    for (i, build) in pages.into_iter().enumerate() {
        cx.vstack(move |cx| build(cx, theme, h))
            .gap(theme.xl)
            .width(Dimension::Percent(100.0))
            .reactive(move |patch| {
                let on = h.catalog.get() == i;
                patch.set_hidden(!on);
                if on {
                    STATE.with(|s| {
                        let mut st = s.get();
                        st.lab = i;
                        s.set(st);
                    });
                }
            });
    }
}

/// Rows / photos in the Lists stress page.
pub const STRESS_ITEMS: usize = 1_000;
/// Distinct generated photos cycled through the stress feed.
const PHOTOS: usize = 12;
/// Generated photo edge in pixels (large on purpose: the pipeline downsamples to the frame).
const PHOTO_PX: usize = 512;

/// `file://` URL of generated photo `i % PHOTOS`, written to the temp directory on first use.
/// Real apps pass `https://` URLs; local files keep the gallery deterministic and offline while
/// exercising the same off-main decode / downsample / cache / fade pipeline.
#[must_use]
pub fn photo_url(i: usize) -> String {
    let i = i % PHOTOS;
    // A `wasm32` guest (`scion dev` hot reload, OTA) has no filesystem to write the photos to, so
    // it shows their placeholder color instead.
    if cfg!(target_family = "wasm") {
        return format!("file:///scion-gallery-photo-{i}.png");
    }
    let path = std::env::temp_dir().join(format!("scion-gallery-photo-{i}.png"));
    if !path.exists() {
        let _ = std::fs::write(&path, photo_png(i));
    }
    format!("file://{}", path.display())
}

/// A 512x512 RGB gradient "photo" with a soft sun disc, as an uncompressed PNG.
fn photo_png(seed: usize) -> Vec<u8> {
    const HUES: [[u8; 3]; PHOTOS] = [
        [30, 58, 138], [154, 52, 18], [15, 118, 110], [109, 40, 217], [190, 24, 93], [180, 83, 9],
        [3, 105, 161], [77, 124, 15], [126, 34, 206], [185, 28, 28], [21, 94, 117], [161, 98, 7],
    ];
    let (a, b) = (HUES[seed], HUES[(seed + 5) % PHOTOS]);
    let n = PHOTO_PX;
    let (cx, cy, r) = (n as f32 * (0.3 + 0.04 * (seed % 5) as f32), n as f32 * 0.35, n as f32 * 0.16);
    let mut raw = Vec::with_capacity(n * (3 * n + 1));
    for y in 0..n {
        raw.push(0); // filter: none
        for x in 0..n {
            let t = (x + y) as f32 / (2 * n) as f32;
            let d = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt();
            let sun = (1.0 - ((d - r) / 24.0).clamp(0.0, 1.0)) * 0.85;
            for c in 0..3 {
                let base = f32::from(a[c]) * (1.0 - t) + f32::from(b[c]) * t;
                raw.push((base + (255.0 - base) * sun) as u8);
            }
        }
    }
    let crc = |chunk: &[u8]| -> u32 {
        !chunk.iter().fold(!0u32, |mut c, byte| {
            c ^= u32::from(*byte);
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
            c
        })
    };
    let mut zlib = vec![0x78, 0x01];
    for (i, block) in raw.chunks(65_535).enumerate() {
        let last = (i + 1) * 65_535 >= raw.len();
        let len = block.len() as u16;
        zlib.push(u8::from(last));
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    let (mut s1, mut s2) = (1u32, 0u32);
    for byte in &raw {
        s1 = (s1 + u32::from(*byte)) % 65_521;
        s2 = (s2 + s1) % 65_521;
    }
    zlib.extend_from_slice(&((s2 << 16) | s1).to_be_bytes());
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8], data: &[u8]| {
        png.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        png.extend_from_slice(&body);
        png.extend_from_slice(&crc(&body).to_be_bytes());
    };
    let mut ihdr = (n as u32).to_be_bytes().to_vec();
    ihdr.extend_from_slice(&(n as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    chunk(b"IDAT", &zlib);
    chunk(b"IEND", &[]);
    png
}

fn stress_row(cx: &mut UiContext<'_>, index: Signal<usize>, theme: Theme) {
    cx.hstack(move |cx| {
        cx.image(ImageSource::Url(photo_url(0)))
            .a11y_label("Product photo")
            .background(theme.stage)
            .corner_radius(12.0)
            .width(Dimension::Px(56.0))
            .height(Dimension::Px(56.0))
            .flex_shrink(0.0)
            .reactive(move |patch| patch.set_image(ImageSource::Url(photo_url(index.get())), ContentMode::Cover));
        cx.vstack(move |cx| {
            cx.reactive_text(move || format!("Drop #{:04}", index.get() + 1))
                .text_style(TextStyle::body(theme).weight(700));
            reactive_rich_text(
                cx,
                move || {
                    let i = index.get();
                    let price = 49 + (i * 37) % 180;
                    let mut spans = vec![Span::new(format!("${price}")).bold().tabular()];
                    // Separators stay unstyled so the strike covers only the old price.
                    if i.is_multiple_of(3) {
                        spans.push(Span::new(" "));
                        spans.push(Span::new(format!("${}", price + 40)).struck().color(theme.ink_muted).tabular());
                    }
                    spans.push(Span::new("  "));
                    spans.push(Span::new(format!("#{}", ["running", "trail", "studio", "travel"][i % 4])).color(theme.info).weight(600));
                    spans
                },
                TextStyle::caption(theme),
            );
        })
        .gap(2.0)
        .flex_grow(1.0)
        .min_width(Dimension::Px(0.0));
    })
    .align_items(Align::Center)
    .gap(theme.m)
    .padding(Insets::symmetric(theme.s, 0.0))
    .background(theme.surface_elevated)
    .corner_radius(theme.radius_card)
    .width(Dimension::Percent(100.0))
    .height(Dimension::Percent(100.0));
}

/// Dynamic refresh-rate verification: the panel's ceiling, the live budget, Low Power state, and
/// a one-second measurement driven by presentation timestamps (the display idles again after).
/// Slot of the Lab's embedded OS view: a `UIActivityIndicatorView` on iOS, an
/// `android.widget.ProgressBar` on Android (see [`register_native_demo_views`]).
pub const NATIVE_SPINNER_SLOT: &str = "gallery:native-spinner";

/// Registers the host views the Lab's "Native" page embeds. Idempotent; `build_app` calls it.
pub fn register_native_demo_views() {
    #[cfg(target_os = "ios")]
    {
        use objc2::MainThreadMarker;
        use objc2_ui_kit::{UIActivityIndicatorView, UIActivityIndicatorViewStyle};
        let Some(mtm) = MainThreadMarker::new() else { return };
        scion_ios::register_platform_view_with(
            NATIVE_SPINNER_SLOT,
            mtm,
            scion_ios::PlatformViewHandlers {
                // `{"style":"large"}` picks the large indicator; anything else the medium one.
                create: Box::new(|params, mtm| {
                    let style = if params.contains("large") {
                        UIActivityIndicatorViewStyle::Large
                    } else {
                        UIActivityIndicatorViewStyle::Medium
                    };
                    let spinner = UIActivityIndicatorView::initWithActivityIndicatorStyle(mtm.alloc(), style);
                    spinner.setHidesWhenStopped(false);
                    spinner.startAnimating();
                    spinner.into_super()
                }),
                // `{"animating":false}` pauses it; the view is kept.
                update: Some(Box::new(|view, params, _mtm| {
                    if let Some(spinner) = view.downcast_ref::<UIActivityIndicatorView>() {
                        if params.contains("\"animating\":false") {
                            spinner.stopAnimating();
                        } else {
                            spinner.startAnimating();
                        }
                    }
                })),
                unmount: Some(Box::new(|view, _mtm| {
                    if let Some(spinner) = view.downcast_ref::<UIActivityIndicatorView>() {
                        spinner.stopAnimating();
                    }
                })),
            },
        );
    }
    #[cfg(target_os = "android")]
    {
        scion_android::register_platform_view_with(
            NATIVE_SPINNER_SLOT,
            scion_android::PlatformViewHandlers {
                create: Box::new(|env, activity, _params| {
                    env.new_object(
                        jni::jni_str!("android/widget/ProgressBar"),
                        jni::jni_sig!("(Landroid/content/Context;)V"),
                        &[jni::objects::JValue::Object(activity)],
                    )
                }),
                // `{"animating":false}` hides the bar (`View.INVISIBLE`); anything else shows it.
                update: Some(Box::new(|env, view, params| {
                    let visibility: i32 = if params.contains("\"animating\":false") { 4 } else { 0 };
                    env.call_method(view, jni::jni_str!("setVisibility"), jni::jni_sig!("(I)V"), &[jni::objects::JValue::Int(visibility)])?;
                    Ok(())
                })),
                unmount: None,
            },
        );
    }
}

fn native_page(cx: &mut UiContext<'_>, theme: Theme) {
    let animating = cx.use_state(true);
    header(cx, "Platform view", "Native", theme);
    section(cx, "An OS view inside the tree", theme, move |cx| {
        cx.text(
            "`cx.platform_view_with(slot, params)` mounts the view the host registered for the slot. \
             taffy sizes and clips it, it keeps its place in z-order, and new params reach the host's \
             update handler without recreating it. On the desktop preview the slot is empty.",
        )
        .text_style(TextStyle::body(theme));
        card(cx, theme, move |cx| {
            cx.platform_view_with(NATIVE_SPINNER_SLOT, r#"{"style":"large"}"#)
                .tag("native-spinner")
                .a11y_label("Native activity indicator")
                .height(96.0)
                .width(Dimension::Percent(100.0))
                .reactive(move |patch| {
                    patch.set_platform_params(format!(r#"{{"style":"large","animating":{}}}"#, animating.get()));
                });
            toggle_switch(cx, "Animating (an update, not a remount)", animating, theme);
        });
    });
    section(cx, "Gesture ownership", theme, move |cx| {
        cx.text(
            "`.gesture_ownership(GestureOwnership::HostFirst)` keeps every touch that starts on the \
             native view (a live map, a canvas); the default lets this page scroll over it.",
        )
        .text_style(TextStyle::body(theme));
        cx.platform_view_with(NATIVE_SPINNER_SLOT, r#"{"style":"medium"}"#)
            .gesture_ownership(GestureOwnership::HostFirst)
            .tag("native-host-first")
            .a11y_label("Native view that owns its touches")
            .height(64.0)
            .width(Dimension::Percent(100.0))
            .background(theme.surface_elevated)
            .corner_radius(theme.radius_card);
    });
}

fn display_page(cx: &mut UiContext<'_>, theme: Theme) {
    let measured = cx.use_state(None::<(f32, u32)>);
    let measuring = cx.use_state(false);
    header(cx, "Refresh rate", "Display", theme);
    section(cx, "This display", theme, move |cx| {
        card(cx, theme, move |cx| {
            let row = |cx: &mut UiContext<'_>, label: &'static str, value: Box<dyn Fn() -> String>| {
                cx.hstack(move |cx| {
                    cx.text(label).text_style(TextStyle::body(theme)).flex_grow(1.0);
                    cx.reactive_text(value).text_style(TextStyle::body(theme).tabular().weight(600));
                })
                .align_items(Align::Center)
                .min_height(theme.min_hit)
                .width(Dimension::Percent(100.0));
            };
            // Re-read whenever a measurement finishes (caps change with the screen / power mode).
            row(cx, "Panel maximum", Box::new(move || {
                let _ = measured.get();
                format!("{:.0} Hz", display::caps().max_hz)
            }));
            row(cx, "Running at", Box::new(move || {
                let _ = measured.get();
                format!("{:.0} Hz", display::active_hz())
            }));
            row(cx, "Frame budget", Box::new(move || {
                let _ = measured.get();
                format!("{:.2} ms", f64::from(display::budget_us(display::active_hz())) / 1000.0)
            }));
            row(cx, "Dropped above", Box::new(move || {
                let _ = measured.get();
                format!("{:.2} ms", f64::from(display::jank_threshold_us(display::active_hz())) / 1000.0)
            }));
            row(cx, "Low Power / Battery Saver", Box::new(move || {
                let _ = measured.get();
                if display::caps().low_power { "On (ambient 30 Hz)".into() } else { "Off".into() }
            }));
        });
    });
    section(cx, "Measure", theme, move |cx| {
        cx.reactive_text(move || match (measuring.get(), measured.get()) {
            (true, _) => "Measuring for one second at the panel maximum…".to_string(),
            (false, Some((hz, frames))) => format!("{hz:.0} Hz measured ({frames} frames in 1 s); idle again"),
            (false, None) => "Idle: nothing animates, so the display can drop to its floor.".to_string(),
        })
        .text_style(TextStyle::body(theme).color(theme.ink_secondary));
        button(cx, "Measure refresh rate", ButtonVariant::Primary, theme).on_tap(move || {
            if measuring.get_untracked() {
                return;
            }
            measuring.set(true);
            let start = std::rc::Rc::new(std::cell::Cell::new(None::<u64>));
            let frames = std::rc::Rc::new(std::cell::Cell::new(0u32));
            frame_loop(move |now| {
                let t0 = *start.get().get_or_insert(now);
                start.set(Some(t0));
                frames.set(frames.get() + 1);
                let elapsed = now - t0;
                if elapsed < 1_000 {
                    return true;
                }
                let n = frames.get() - 1;
                measured.set(Some((n as f32 * 1_000.0 / elapsed as f32, n)));
                measuring.set(false);
                false
            });
        });
        button(cx, "Toggle perf HUD", ButtonVariant::Secondary, theme).on_tap(ScionPerfOverlay::toggle);
    });
}

fn physics_page(cx: &mut UiContext<'_>, theme: Theme) {
    use scion_ui::motion::animate_to;
    header(cx, "Physics & ripples", "Feel", theme);

    section(cx, "Spatial vs. effects springs", theme, move |cx| {
        styled_text(cx, "Spatial (left) moves with a natural settle; effects (right) fades without overshoot. Tap repeatedly: both retarget mid-flight.", TextStyle::caption(theme));
        let flipped = cx.create_signal(false);
        let (mut spatial, mut effects) = (None, None);
        cx.hstack(|cx| {
            spatial = Some(cx.view(|_| {}).width(Dimension::Px(44.0)).height(Dimension::Px(44.0)).corner_radius(22.0).background(theme.accent).a11y_label("Spatial spring dot").id());
            cx.view(|_| {}).flex_grow(1.0);
            effects = Some(cx.view(|_| {}).width(Dimension::Px(44.0)).height(Dimension::Px(44.0)).corner_radius(22.0).background(theme.accent_alt).a11y_label("Effects spring dot").id());
        })
        .align_items(Align::Center)
        .width(Dimension::Percent(100.0));
        let (Some(spatial), Some(effects)) = (spatial, effects) else { return };
        button(cx, "Animate", ButtonVariant::Secondary, theme).on_tap(move || {
            let on = !flipped.get_untracked();
            flipped.set(on);
            let shift = MotionTransform { translate_x: if on { 120.0 } else { 0.0 }, ..MotionTransform::IDENTITY };
            animate_to(spatial, shift, Spring::spatial());
            animate_to(effects, MotionTransform { opacity: if on { 0.2 } else { 1.0 }, ..MotionTransform::IDENTITY }, Spring::effects());
        });
    });

    section(cx, "Touch-origin feedback", theme, move |cx| {
        for (name, style, color) in [
            ("Ripple (Material 3)", FeedbackStyle::Ripple, (theme.ink & 0xFFFF_FF00) | 0x29),
            ("Press + ring (shadcn)", FeedbackStyle::Compress, theme.ink_secondary),
            ("Bloom (glass)", FeedbackStyle::Bloom, (theme.accent & 0xFFFF_FF00) | 0x40),
        ] {
            cx.vstack(move |cx| {
                styled_text(cx, name, TextStyle::body(theme).weight(600));
                styled_text(cx, "Press anywhere: it starts under your finger", TextStyle::caption(theme));
            })
            .a11y_label(name)
            .a11y_role(A11yRole::Button)
            .gap(theme.xs)
            .padding(Theme::inset(theme.l))
            .background(theme.surface_elevated)
            .border(theme.hairline_width, theme.hairline)
            .corner_radius(theme.radius_card)
            .width(Dimension::Percent(100.0))
            .touch_feedback_style(style, color)
            .on_tap(|| {});
        }
    });

    section(cx, "Rubber-band drag", theme, move |cx| {
        cx.vstack(|cx| {
            Icon::system("hand.draw", 28.0, theme.accent_ink).mount(cx);
        })
        .a11y_label("Drag handle")
        .justify_content(Justify::Center)
        .align_items(Align::Center)
        .width(Dimension::Px(88.0))
        .height(Dimension::Px(88.0))
        .corner_radius(theme.radius_card)
        .background(theme.accent)
        .align_self(Align::Center)
        .rubber_band_drag(false, 40.0);
    });

    let palette = cx.create_signal(false);
    let menu = cx.create_signal(false);
    section(cx, "Command palette & menu", theme, move |cx| {
        button(cx, "Open command palette", ButtonVariant::Secondary, theme).on_tap(move || palette.set(true));
        let trigger = button(cx, "Options", ButtonVariant::Secondary, theme).on_tap(move || menu.set(true)).id();
        dropdown_menu(
            cx,
            menu,
            trigger,
            &[
                scion_ui::kit::popover::MenuItem::new("Edit").icon("pencil").shortcut("⌘E"),
                scion_ui::kit::popover::MenuItem::new("Duplicate").icon("plus.square.on.square"),
                scion_ui::kit::popover::MenuItem::new("Delete").icon("trash").destructive().separated(),
            ],
            theme,
            |_| {},
        );
    });
    command_palette(
        cx,
        palette,
        &[
            Command::new("new", "New project", "Projects").icon("plus").shortcut("⌘N").keywords(&["create"]),
            Command::new("open", "Open recent", "Projects").icon("clock"),
            Command::new("invite", "Invite teammate", "Team").icon("person.badge.plus"),
            Command::new("billing", "Billing", "Settings").icon("creditcard").keywords(&["invoice", "plan"]),
            Command::new("theme", "Toggle dark mode", "Settings").icon("moon").shortcut("⌘D"),
        ],
        theme,
        |_| {},
    );

    let open = cx.create_signal(0b001u64);
    section(cx, "Accordion", theme, move |cx| {
        accordion(cx, &["What is Scion?", "Is it native?", "Can I eject components?"], open, true, theme, move |cx, i| {
            let body = ["A Rust UI framework that drives real native views.", "Yes: UIKit and Android views, laid out by taffy.", "Yes: `scion ui eject <name>` copies the source into your app."][i];
            styled_text(cx, body, TextStyle::body(theme).color(theme.ink_muted));
        });
    });

    section(cx, "Data table", theme, move |cx| {
        let rows: Vec<Vec<String>> = [
            ("Acme Corp", "$12,400.00", "Paid", "Mar 2"),
            ("Globex", "$980.50", "Pending", "Mar 4"),
            ("Initech", "$4,215.00", "Paid", "Mar 7"),
            ("Umbrella", "$18,900.00", "Overdue", "Feb 21"),
            ("Hooli", "$2,050.00", "Paid", "Mar 9"),
        ]
        .iter()
        .map(|(a, b, c, d)| vec![(*a).into(), (*b).into(), (*c).into(), (*d).into()])
        .collect();
        data_table(
            cx,
            &[TableColumn::text("Customer"), TableColumn::numeric("Amount"), TableColumn::text("Status"), TableColumn::text("Due")],
            &rows,
            theme,
        );
    });

    section(cx, "Navigation & breadcrumbs", theme, move |cx| {
        breadcrumb(cx, &["Home", "Workspace", "Projects", "Scion", "Settings"], theme, |_| {});
        let tab = cx.create_signal(0usize);
        navigation_bar(cx, &[("house", "Home"), ("magnifyingglass", "Search"), ("bell", "Inbox"), ("person", "Profile")], tab, theme, |_| {});
    });
}

fn lists_page(cx: &mut UiContext<'_>, theme: Theme) {
    use scion_ui::virtualize::{OVERSCAN_ROWS, pool_size};
    header(cx, "Performance", "1,000-item recycler", theme);
    let vp = cx.viewport();
    let height = (vp.height * 0.6).clamp(360.0, 640.0);
    let (row, gap) = (76.0, 8.0);
    let cells = pool_size(height, row + gap, OVERSCAN_ROWS);
    section(cx, "Virtual list", theme, move |cx| {
        styled_text(
            cx,
            format!("{STRESS_ITEMS} rows on {cells} recycled native cells; photos decode off the main thread at their exact size."),
            TextStyle::caption(theme),
        );
        // No tag here: a virtual list already carries `scion:live-scroll`, and a second tag would
        // replace it, so the list would stop reporting every tick and nothing would say why.
        virtual_list(cx, || STRESS_ITEMS, row, gap, height, move |cx, i| stress_row(cx, i, theme))
            .width(Dimension::Percent(100.0));
    });
    let columns = match vp.size_class() {
        SizeClass::Compact => 3,
        SizeClass::Medium => 4,
        SizeClass::Expanded => 5,
    };
    section(cx, "Virtual grid", theme, move |cx| {
        virtual_grid(cx, || STRESS_ITEMS, columns, 110.0, 4.0, height, move |cx, i| {
            cx.image(ImageSource::Url(photo_url(0)))
                .a11y_label("Photo")
                .background(theme.stage)
                .corner_radius(8.0)
                .width(Dimension::Percent(100.0))
                .height(Dimension::Percent(100.0))
                .reactive(move |patch| patch.set_image(ImageSource::Url(photo_url(i.get())), ContentMode::Cover));
        })
        // As above: a second tag would replace the list's own `scion:live-scroll`.
        .width(Dimension::Percent(100.0));
    });
}

/// One captioned shader panel: `height` tall, rounded, painted by `shader`.
/// `base` is the solid background under the shader: the first-frame / no-GPU fallback, and what
/// the contrast audit measures `ink` against.
#[allow(clippy::too_many_arguments, reason = "a shader panel needs its geometry, colors, caption and shader as distinct inputs")]
fn shader_panel(
    cx: &mut UiContext<'_>,
    title: &str,
    caption: &str,
    height: f32,
    shader: Shader,
    base: u32,
    ink: u32,
    theme: Theme,
) {
    let (title, caption) = (title.to_string(), caption.to_string());
    cx.vstack(move |cx| {
        styled_text(cx, title, TextStyle::title(theme).color(ink));
        styled_text(cx, caption, TextStyle::caption(theme).color(ink));
    })
    .justify_content(Justify::End)
    .gap(theme.xs)
    .padding(Insets::all(theme.l))
    .corner_radius(theme.radius_card)
    .background(base)
    .height(Dimension::Px(height))
    .width(Dimension::Percent(100.0))
    .shader(shader);
}

fn shaders_page(cx: &mut UiContext<'_>, theme: Theme) {
    header(cx, "Graphics", "Shaders & Glass", theme);
    section(cx, "Aurora mesh + Liquid Glass", theme, move |cx| {
        cx.vstack(move |cx| {
            cx.hstack(move |cx| {
                Icon::system("sparkles", 18.0, theme.ink).mount(cx);
                // Shrinks and wraps instead of pushing the pill off-screen at large Dynamic Type.
                styled_text(cx, "Floating on glass", TextStyle::label(theme).weight(700).color(theme.ink))
                    .flex_shrink(1.0)
                    .min_width(Dimension::Px(0.0));
            })
            .glass()
            .max_width(Dimension::Percent(100.0))
            // Tints the iOS 26 glass; Android's translucent surface; what the audit measures.
            .background(theme.surface)
            .align_items(Align::Center)
            .gap(theme.s)
            .padding(Insets::symmetric(theme.l, theme.m))
            .corner_radius(theme.radius_pill);
        })
        .align_items(Align::Center)
        .justify_content(Justify::Center)
        .background(theme.accent)
        .corner_radius(theme.radius_card)
        .height(Dimension::Px(220.0))
        .width(Dimension::Percent(100.0))
        .shader(Shader::aurora_from(&theme));
    });
    section(cx, "Touch ripple", theme, move |cx| {
        shader_panel(cx, "Tap anywhere", "Each touch-down sends a ring from your finger", 150.0,
            Shader::touch_ripple_from(&theme).intensity(0.8), theme.surface_elevated, theme.ink, theme);
    });
    section(cx, "Specular foil", theme, move |cx| {
        shader_panel(cx, "Scion Black", "Iridescent foil sweeping across a premium card", 200.0,
            Shader::specular_foil(0x1B1B_1FFF, 0x3A3A_44FF, theme.accent), 0x1B1B_1FFF, 0xFFFF_FFFF, theme);
    });
    section(cx, "Noise grain", theme, move |cx| {
        shader_panel(cx, "Film grain", "Animated texture over a flat surface", 130.0,
            Shader::noise_grain_from(&theme), theme.stage, theme.ink, theme)
    });
}

fn motion_page(cx: &mut UiContext<'_>, theme: Theme, h: GalleryHandles) {
    header(cx, "Motion", "Micro-interactions", theme);
    let count = cx.create_signal(1_284.0f64);
    section(cx, "Animated counter", theme, move |cx| {
        cx.hstack(move |cx| {
            animated_counter(cx, move || count.get(), |v| scion_ui::blocks::grouped(v as u64), TextStyle::display(theme))
                .flex_grow(1.0);
            button(cx, "\u{2212}", ButtonVariant::Secondary, theme)
                .a11y_label("Decrease")
                .width(Dimension::Px(56.0))
                .interactive_press()
                .on_tap(move || count.update(|c| *c = (*c - 37.0).max(0.0)));
            button(cx, "+", ButtonVariant::Primary, theme)
                .a11y_label("Increase")
                .width(Dimension::Px(56.0))
                .interactive_press()
                .on_tap(move || count.update(|c| *c += 37.0));
        })
        .align_items(Align::Center)
        .gap(theme.s)
        .width(Dimension::Percent(100.0));
    });
    let liked = cx.create_signal(false);
    section(cx, "Like burst", theme, move |cx| {
        like_burst(cx, liked, 2_400, theme);
    });
    section(cx, "Swipe actions", theme, |cx| {
        for (who, initials, msg) in [("Ava Reed", "AV", "Swipe me left"), ("Noah Kim", "NO", "Rubber-band past the actions")] {
            let convo = Conversation {
                name: who.into(),
                initials: initials.into(),
                last_message: msg.into(),
                time: "now".into(),
                unread: 1,
                online: true,
            };
            swipe_action_row(
                cx,
                vec![
                    SwipeAction::favorite(theme, || {}),
                    SwipeAction::archive(theme, || {}),
                    SwipeAction::delete(theme, || {}),
                ],
                theme,
                move |cx| {
                    conversation_row(cx, &convo, theme).on_tap(|| {});
                },
            );
        }
    });
    let shown = cx.create_signal(true);
    section(cx, "Staggered entrance", theme, move |cx| {
        button(cx, "Replay cascade", ButtonVariant::Secondary, theme)
            .interactive_press()
            .on_tap(move || {
                shown.set(false);
                shown.set(true);
            });
        cx.vstack(move |cx| {
            staggered_entrance(cx, &["Morning run", "Design review", "Lunch with Sol", "Ship v0.4"], DEFAULT_STAGGER_MS, move |cx, i, title| {
                list_row(cx, ["figure.run", "paintbrush", "fork.knife", "paperplane"][i], *title, theme)
                    .reactive(move |patch| patch.set_hidden(!shown.get()))
                    .on_tap(|| {})
            });
        })
        .gap(theme.s)
        .width(Dimension::Percent(100.0));
    });
    let ring = cx.create_signal(0.35f32);
    section(cx, "Progress arc", theme, move |cx| {
        cx.hstack(move |cx| {
            progress_ring(cx, ring, 96.0, "Weekly goal", theme);
            button(cx, "Advance", ButtonVariant::Secondary, theme)
                .width(Dimension::Auto)
                .flex_grow(1.0)
                .min_width(Dimension::Px(0.0))
                .interactive_press()
                .on_tap(move || ring.update(|r| *r = if *r >= 1.0 { 0.1 } else { (*r + 0.2).min(1.0) }));
        })
        .align_items(Align::Center)
        .gap(theme.l)
        .width(Dimension::Percent(100.0));
    });
    section(cx, "Sheets", theme, move |cx| {
        button(cx, "Open bottom sheet", ButtonVariant::Primary, theme)
            .interactive_press()
            .on_tap(move || h.sheet.set(true));
    });
}

/// One recipe: a tile that plays the named motion when tapped, with the call written under it.
///
/// The node id is read back out of the build (the `Rc<Cell<..>>` idiom every animated component
/// here uses), so a theme rebuild re-registers it instead of animating a view that is gone.
fn recipe_tile(cx: &mut UiContext<'_>, theme: Theme, code: &'static str, symbol: &'static str, play: impl Fn(NodeId) + 'static) {
    let target: Rc<Cell<Option<NodeId>>> = Rc::new(Cell::new(None));
    let for_tap = Rc::clone(&target);
    cx.vstack(move |cx| {
        let id = cx
            .zstack(move |cx| {
                Icon::system(symbol, 24.0, theme.accent_ink).mount(cx);
            })
            .align_items(Align::Center)
            .justify_content(Justify::Center)
            .height(Dimension::Px(64.0))
            .width(Dimension::Percent(100.0))
            .corner_radius(theme.radius_card)
            .background(theme.accent)
            .id();
        target.set(Some(id));
        cx.text(code).text_style(TextStyle::caption(theme).family("monospace")).width(Dimension::Percent(100.0));
    })
    .gap(theme.xs)
    .width(Dimension::Percent(100.0))
    .min_width(Dimension::Px(0.0))
    .on_tap(move || {
        if let Some(id) = for_tap.get() {
            play(id);
        }
    });
}

/// The motions that have a name, each one call and nothing else (P5), and the compositions that
/// build on them: a sequence, a parallel pair, a stagger, and a replay that interrupts itself.
fn recipes_page(cx: &mut UiContext<'_>, theme: Theme) {
    header(cx, "Motion", "Motions by name", theme);
    cx.text("Tap a tile to play it. Each caption is the whole call: no timeline, no ownership, no frame scheduling.")
        .text_style(TextStyle::body(theme))
        .width(Dimension::Percent(100.0));

    section(cx, "Entrances", theme, move |cx| {
        ResponsiveGrid::with_min_width(140.0).gap(theme.s).mount(cx, move |cx| {
            recipe_tile(cx, theme, "fade_in(card)", "sun.max", |node| {
                fade_in(node).play();
            });
            recipe_tile(cx, theme, "scale_in(card)", "arrow.up.left.and.arrow.down.right", |node| {
                scale_in(node).play();
            });
            recipe_tile(cx, theme, "spring_entrance(card)", "sparkles", |node| {
                spring_entrance(node).play();
            });
            recipe_tile(cx, theme, "slide_in(card, Side::Leading, 24.0)", "arrow.right", |node| {
                slide_in(node, Side::Leading, 24.0).play();
            });
        });
    });

    section(cx, "Exits", theme, move |cx| {
        ResponsiveGrid::with_min_width(140.0).gap(theme.s).mount(cx, move |cx| {
            // Each exit is followed by its entrance, so the tile comes back for the next tap.
            recipe_tile(cx, theme, "fade_out(card)", "moon", |node| {
                sequence([fade_out(node), fade_in(node).delay_ms(220)]).play();
            });
            recipe_tile(cx, theme, "scale_out(card)", "arrow.down.right.and.arrow.up.left", |node| {
                sequence([scale_out(node), scale_in(node).delay_ms(220)]).play();
            });
            recipe_tile(cx, theme, "slide_out(card, Side::Trailing, 24.0)", "arrow.left", |node| {
                sequence([slide_out(node, Side::Trailing, 24.0), slide_in(node, Side::Trailing, 24.0).delay_ms(220)]).play();
            });
            recipe_tile(cx, theme, "collapse(card) then expand(card)", "chevron.up.chevron.down", |node| {
                sequence([collapse(node), expand(node).delay_ms(220)]).play();
            });
        });
    });

    section(cx, "Feedback", theme, move |cx| {
        ResponsiveGrid::with_min_width(140.0).gap(theme.s).mount(cx, move |cx| {
            recipe_tile(cx, theme, "press_down then press_up", "hand.tap", |node| {
                sequence([press_down(node), press_up(node)]).play();
            });
            recipe_tile(cx, theme, "bounce(card)", "arrow.up", |node| {
                bounce(node).play();
            });
            recipe_tile(cx, theme, "shake_motion(card)", "exclamationmark.triangle", |node| {
                shake_motion(node).play();
            });
            recipe_tile(cx, theme, "sheet_in(card, 64.0)", "tray.full", |node| {
                sheet_in(node, 64.0).play();
            });
        });
    });

    section(cx, "Compositions", theme, move |cx| {
        ResponsiveGrid::with_min_width(140.0).gap(theme.s).mount(cx, move |cx| {
            recipe_tile(cx, theme, "parallel([bounce, fade_in])", "square.stack", |node| {
                parallel([bounce(node), fade_in(node)]).play();
            });
            recipe_tile(cx, theme, "bounce.repeat_times(3)", "repeat", |node| {
                bounce(node).repeat_times(3).play();
            });
            recipe_tile(cx, theme, "keyframes along the way", "waveform.path", |node| {
                animate(node)
                    .keyframes(Channel::TranslateY, &[(0.0, 0.0), (0.25, -18.0), (0.6, 6.0), (1.0, 0.0)], 700, Curve::ease_in_out())
                    .play();
            });
            recipe_tile(cx, theme, "tap again mid-flight: it reverses", "arrow.triangle.2.circlepath", |node| {
                // The engine owns the property, so a second tap retargets from where the view is
                // instead of starting over or fighting the first play.
                animate(node).translate_y(-28.0).duration_bounce(0.9, 0.3).auto_reverse().play();
            });
        });
    });

    let shown = cx.create_signal(true);
    section(cx, "Stagger", theme, move |cx| {
        let rows: Rc<RefCell<Vec<NodeId>>> = Rc::new(RefCell::new(Vec::new()));
        let for_tap = Rc::clone(&rows);
        button(cx, "Replay stagger_entrance", ButtonVariant::Secondary, theme)
            .interactive_press()
            .on_tap(move || {
                shown.set(!shown.get());
                shown.set(true);
                stagger_entrance(for_tap.borrow().iter().copied(), DEFAULT_STAGGER_MS).play();
            });
        cx.vstack(move |cx| {
            rows.borrow_mut().clear();
            for (symbol, title) in [("figure.run", "Morning run"), ("paintbrush", "Design review"), ("fork.knife", "Lunch"), ("paperplane", "Ship v0.4")] {
                let id = list_row(cx, symbol, title, theme).on_tap(|| {}).id();
                rows.borrow_mut().push(id);
            }
        })
        .gap(theme.s)
        .width(Dimension::Percent(100.0));
    });
}

fn components_page(cx: &mut UiContext<'_>, theme: Theme, h: GalleryHandles) {
    header(cx, "Design system", "Components", theme);

    let tapped = cx.create_signal(String::from("Tap a link"));
    section(cx, "Rich text", theme, move |cx| {
        sale_price(cx, "$89", Some("$129.00"), TextStyle::headline(theme), theme);
        rich_text(
            cx,
            &linkify("Ship faster with #scion, built by @jules. Docs at https://scion.dev", theme.info),
            TextStyle::body(theme),
        )
        .width(Dimension::Percent(100.0))
        .on_link(move |target| tapped.set(format!("Opened {target}")));
        cx.reactive_text(move || tapped.get())
            .tag("rich-link-status")
            .text_style(TextStyle::caption(theme));
    });

    section(cx, "Typography", theme, |cx| {
        for role in TextRole::ALL {
            let name = format!("{role:?}");
            let sample = if role == TextRole::Display { "$12,480.00".to_string() } else { name };
            let style = TextStyle::new(role, theme);
            styled_text(cx, sample, if role == TextRole::Display { style.tabular() } else { style });
        }
    });

    section(cx, "Buttons", theme, |cx| {
        button(cx, "Primary action", ButtonVariant::Primary, theme).on_tap(|| {});
        button(cx, "Secondary", ButtonVariant::Secondary, theme).on_tap(|| {});
        button(cx, "Ghost", ButtonVariant::Ghost, theme).on_tap(|| {});
        button(cx, "Delete account", ButtonVariant::Destructive, theme).on_tap(|| {});
    });

    let segment = cx.create_signal(0usize);
    let chip_sel = cx.create_signal(0usize);
    section(cx, "Selection", theme, move |cx| {
        segmented_control(cx, &["Daily", "Weekly", "Monthly"], segment, theme);
        filter_chip_rail(cx, &["All", "Running", "Lifestyle", "Basketball", "Trail"], chip_sel, theme);
        let notify = cx.create_signal(true);
        let agree = cx.create_signal(false);
        toggle_switch(cx, "Push notifications", notify, theme);
        checkbox(cx, "I agree to the terms", agree, theme);
        let plan = cx.create_signal(1usize);
        radio_group(cx, &["Starter", "Pro", "Enterprise"], plan, theme);
        let size = cx.create_signal(2usize);
        select_picker(cx, "Size", &["US 7", "US 8", "US 9", "US 10", "US 11"], size, theme);
        let qty = cx.create_signal(1u8);
        cx.hstack(move |cx| {
            stepper(cx, qty, 1, 9, theme);
            swatch(cx, "Sail", 0xF5F0_E6FF, true, theme).on_tap(|| {});
            swatch(cx, "Black", 0x1111_11FF, false, theme).on_tap(|| {});
        })
        .align_items(Align::Center)
        .gap(theme.s)
        .flex_wrap(true);
    });

    section(cx, "Forms", theme, |cx| {
        let email = cx.create_signal(String::new());
        let password = cx.create_signal(String::new());
        let bio = cx.create_signal(String::new());
        let query = cx.create_signal(String::new());
        let handle = cx.create_signal("ab".to_string());
        let handle_err = cx.create_signal(Some("Handles need at least 3 characters".to_string()));
        let code = cx.create_signal("42".to_string());
        let date = cx.create_signal(CalendarDate::new(2026, 12, 12));
        search_field(cx, "Search products, people, orders", query, theme);
        text_field(cx, "Email", "you@example.com", email, theme);
        password_field(cx, "Password", "At least 8 characters", password, theme);
        form_field(cx, "Username", handle_err, theme, move |cx| {
            cx.text_input(handle)
                .a11y_label("Username")
                .placeholder("username")
                .font_size(theme.body)
                .text_color(theme.ink)
                .background(theme.surface_elevated)
                .corner_radius(theme.radius_card)
                .min_height(theme.min_hit)
                .padding(Insets::all(theme.m))
                .width(Dimension::Percent(100.0));
        });
        text_area(cx, "Bio", "Tell people about yourself", bio, theme);
        styled_text(cx, "Verification code", TextStyle::label(theme));
        otp_pin_input(cx, code, 6, theme);
        date_picker_row(cx, "Delivery date", date, CalendarDate::new(2026, 12, 10), theme);
    });

    section(cx, "Feedback", theme, |cx| {
        status_banner(cx, StatusKind::Info, "Your order ships in 2 days.", theme);
        status_banner(cx, StatusKind::Success, "Payment received.", theme);
        status_banner(cx, StatusKind::Warning, "Only 2 pairs left in your size.", theme);
        status_banner(cx, StatusKind::Danger, "Card declined. Try another method.", theme);
        progress_bar(cx, 0.62, theme);
        let ring = cx.create_signal(0.72f32);
        cx.hstack(move |cx| {
            progress_ring(cx, ring, 88.0, "Goal", theme);
            cx.vstack(|cx| {
                stat_tile(cx, "Steps today", "8,412", theme);
            })
            .flex_grow(1.0)
            .min_width(Dimension::Px(0.0));
        })
        .align_items(Align::Center)
        .gap(theme.l)
        .width(Dimension::Percent(100.0));
        skeleton(cx, Dimension::Percent(100.0), 64.0, theme);
    });

    section(cx, "Overlays", theme, move |cx| {
        button(cx, "Show bottom sheet", ButtonVariant::Secondary, theme).on_tap(move || h.sheet.set(true));
        button(cx, "Show action sheet", ButtonVariant::Secondary, theme).on_tap(move || h.actions.set(true));
        button(cx, "Show alert", ButtonVariant::Secondary, theme).on_tap(move || h.alert.set(true));
        button(cx, "Show toast", ButtonVariant::Secondary, theme).on_tap(move || h.toast.set(true));
    });

    section(cx, "People & media", theme, |cx| {
        cx.hstack(|cx| {
            avatar(cx, "AR", 48.0, theme);
            avatar_stack(cx, &["JL", "MK", "SO", "PT", "RV", "DN"], 4, 36.0, theme);
            badge(cx, "NEW", theme.accent, theme.accent_ink, theme);
            status_pill(cx, "Verified", Tone::Success, theme);
        })
        .align_items(Align::Center)
        .gap(theme.m)
        .flex_wrap(true);
        list_row(cx, "shippingbox", "Orders & returns", theme).on_tap(|| {});
        list_row(cx, "creditcard", "Payment methods", theme).on_tap(|| {});
        divider_labeled(cx, "or", theme);
        empty_state(cx, "tray", "Nothing here yet", "New activity will show up here.", theme, |cx| {
            button(cx, "Refresh", ButtonVariant::Primary, theme).on_tap(|| {});
        });
    });

    section(cx, "Responsive layout", theme, |cx| {
        MasterDetail::new(theme).mount(
            cx,
            |cx| {
                card(cx, theme, |cx| {
                    styled_text(cx, "Master", TextStyle::title(theme));
                    styled_text(cx, "Stacks on phones; 360pt column beside the detail on wide screens.", TextStyle::body(theme));
                });
            },
            |cx| {
                card(cx, theme, |cx| {
                    styled_text(cx, "Detail", TextStyle::title(theme));
                    styled_text(cx, "Fills the remaining width.", TextStyle::body(theme));
                });
            },
        );
        cx.vstack(|cx| {
            for (label, value) in [("Revenue", "$48.2K"), ("Orders", "1,284"), ("Refunds", "12"), ("NPS", "71")] {
                stat_tile(cx, label, value, theme);
            }
        })
        .tag(GridColumns::new(2, 4, 4).tag())
        .gap(theme.m)
        .width(Dimension::Percent(100.0));
    });
}

// ---------------------------------------------------------------------------------------------
// 2. SocialFeed
// ---------------------------------------------------------------------------------------------

fn tiles(n: usize, theme: Theme) -> Vec<MediaTile> {
    let fills = [0x1E3A_8AFF, 0x9A34_12FF, 0x0F76_6EFF, 0x6D28_D9FF, 0xBE18_5DFF, theme.stage];
    let symbols = ["mountain.2.fill", "sun.max.fill", "leaf.fill", "sparkles", "camera.fill", "photo"];
    (0..n)
        .map(|i| MediaTile::new(fills[i % fills.len()], symbols[i % symbols.len()], format!("Photo {}", i + 1)))
        .collect()
}

/// The Feed's posts (their photos, in order, form the lightbox's media set).
fn feed_posts(theme: Theme) -> Vec<Post> {
    let mut posts = Vec::new();
    let long_body = "Ran the coastal trail at sunrise and the fog finally lifted at mile six. \
        Shoutout to everyone who joined the 6am crew, the coffee after was earned. Next week we \
        go for the full loop, bring layers and a headlamp.";
    for (i, (author, handle, initials, body, media)) in [
        ("Jules Laurent", "jules", "JL", long_body, 1usize),
        ("Mika Kato", "mika.k", "MK", "Studio day. Two of these made the final cut.", 2),
        ("Sol Ortega", "solo", "SO", "Weekend market haul.", 3),
        ("Priya Tan", "priyat", "PT", "Photo dump from the trip, part one.", 6),
    ]
    .into_iter()
    .enumerate()
    {
        let post = Post {
            author: author.into(),
            handle: handle.into(),
            initials: initials.into(),
            time: format!("{}h", i + 1),
            body: body.into(),
            media: tiles(media, theme),
            likes: 1_240 / (i as u64 + 1),
            comments: 48 / (i as u64 + 1),
            shares: 12,
        };
        posts.push(post);
    }
    posts
}

/// Every Feed photo, in lightbox order.
fn feed_media(theme: Theme) -> Vec<MediaTile> {
    feed_posts(theme).into_iter().flat_map(|p| p.media).collect()
}

fn social_page(cx: &mut UiContext<'_>, theme: Theme, lightbox: Lightbox) {
    header(cx, "SocialFeed", "For you", theme);
    composer_bar(cx, "ME", theme, || {});
    story_rail(
        cx,
        &[
            StoryItem::own("ME"),
            StoryItem::new("Jules", "JL"),
            StoryItem::new("Mika", "MK"),
            StoryItem::new("Sol", "SO").seen(),
            StoryItem::new("Priya", "PT").seen(),
            StoryItem::new("Rafa", "RV"),
        ],
        theme,
        |_| {},
    );
    let mut first = 0;
    for (i, post) in feed_posts(theme).into_iter().enumerate() {
        let liked = cx.create_signal(i == 1);
        let saved = cx.create_signal(false);
        post_card_with_lightbox(cx, &post, liked, saved, lightbox, first, theme);
        first += post.media.len();
    }
    let reaction = cx.create_signal(Some(0usize));
    section(cx, "Reactions", theme, move |cx| {
        reaction_pill_bar(
            cx,
            &[
                ("hand.thumbsup.fill", "Like", 1_204),
                ("heart.fill", "Love", 386),
                ("face.smiling", "Haha", 92),
                ("flame.fill", "Fire", 41),
            ],
            reaction,
            theme,
        );
    });
    section(cx, "Comments", theme, |cx| {
        comment_thread(
            cx,
            &[
                Comment::new("Mika Kato", "MK", "That light at the end, unreal.", "12m")
                    .with_likes(24)
                    .with_replies(vec![
                        Comment::new("Jules Laurent", "JL", "Right? Five minutes earlier and it was soup.", "9m")
                            .with_replies(vec![Comment::new("Sol Ortega", "SO", "Count me in next week.", "4m")]),
                        Comment::new("Priya Tan", "PT", "Saving this route.", "8m"),
                    ]),
                Comment::new("Rafa Vidal", "RV", "Which shoes were you in?", "3m"),
            ],
            theme,
        );
    });
    let following = cx.create_signal(false);
    section(cx, "Profile", theme, move |cx| {
        profile_header(
            cx,
            &Profile {
                name: "Jules Laurent".into(),
                handle: "jules".into(),
                initials: "JL".into(),
                bio: "Trail runner, film photographer, coffee person. Lisbon.".into(),
                cover: 0x1E3A_8AFF,
                stats: vec![("Posts".into(), 412), ("Followers".into(), 18_400), ("Following".into(), 311)],
            },
            following,
            true,
            theme,
        );
    });
}

// ---------------------------------------------------------------------------------------------
// 3. Storefront
// ---------------------------------------------------------------------------------------------

fn listings() -> Vec<Listing> {
    let mut out = Vec::new();
    for (title, brand, price, was, rating, symbol, colors) in [
        ("Air Zoom Pegasus 41", "Nike Running", "$139.99", Some("$159.99"), "4.8", "shoe.fill",
            vec![("Volt", 0x84CC_16FF), ("Black", 0x1111_11FF), ("Sail", 0xD6D0_C4FF)]),
        ("Gel-Kayano 31", "ASICS", "$164.95", None, "4.7", "shoe.2.fill",
            vec![("Blue", 0x1D4E_D8FF), ("White", 0xE5E7_EBFF)]),
        ("Trail Shell Jacket", "Arc'teryx", "$299.00", None, "4.9", "tshirt.fill",
            vec![("Forest", 0x166534FF), ("Graphite", 0x3741_51FF)]),
        ("Daypack 22L", "Patagonia", "$89.00", Some("$109.00"), "4.6", "backpack.fill",
            vec![("Sand", 0xA8A2_9EFF)]),
    ] {
        let mut l = Listing::new(title, brand, price, symbol);
        l.compare_at = was.map(str::to_string);
        l.rating = Some(rating.into());
        l.colorways = colors.into_iter().map(|(n, c)| (n.to_string(), c)).collect();
        l.badges = if was.is_some() {
            vec![("SALE".into(), Tone::Danger), ("FREE SHIP".into(), Tone::Neutral)]
        } else {
            vec![("NEW".into(), Tone::Accent)]
        };
        out.push(l);
    }
    out
}

fn storefront(cx: &mut UiContext<'_>, tab: Signal<usize>, theme: Theme, detail: ProductDetail, bag: Signal<u32>) {
    let vp = cx.viewport();
    let g = gutter(vp.width);
    let page_width = (vp.width - 2.0 * g).min(MAX_CONTENT_WIDTH - 64.0);
    cx.vstack(move |cx| {
        parallax_scroll_header(
            cx,
            220.0,
            "Maison Scion",
            theme,
            move |cx| {
                let cover = cx
                    .vstack(move |cx| {
                        styled_text(cx, "AUTUMN / WINTER", TextStyle::caption(theme).weight(800).color(0xFFFF_FFFF));
                        styled_text(cx, "Maison Scion", TextStyle::display(theme).color(0xFFFF_FFFF));
                        styled_text(cx, "Crafted layers, made to move.", TextStyle::body(theme).color(0xFFFF_FFE6));
                    })
                    .a11y_label("Maison Scion autumn winter collection")
                    .justify_content(Justify::End)
                    .gap(theme.xs)
                    .padding(Insets::all(theme.xl))
                    .background(0x0F17_2AFF)
                    .width(Dimension::Percent(100.0))
                    .height(Dimension::Percent(100.0))
                    .id();
                scion_ui::motion::play(
                    cover,
                    MotionKind::GradientFill { start: 0x0F17_2AFF, end: 0x7C2D_12FF, angle_deg: 60.0 },
                );
            },
            move |cx| {
                column(cx, g, theme, move |cx| store_body(cx, theme, page_width, bag, detail));
            },
        );
        sticky_checkout_bar(
            cx,
            "Bag total",
            move || format!("${}.00", 139 * bag.get()),
            "Checkout",
            theme,
            || {},
        );
    })
    .width(Dimension::Percent(100.0))
    .flex_grow(1.0)
    .min_height(Dimension::Px(0.0))
    .reactive(move |patch| patch.set_hidden(tab.get() != 1));
}

fn store_body(cx: &mut UiContext<'_>, theme: Theme, page_width: f32, bag: Signal<u32>, detail: ProductDetail) {
    header(cx, "Luxury storefront", "This week's drops", theme);
    let slide = cx.create_signal(0usize);
    hero_carousel(
        cx,
        &[
            HeroSlide::new("DROP 04 // LIMITED", "Pegasus 41 Volt", "Shop now", 0x0F17_2AFF, "shoe.fill"),
            HeroSlide::new("MEMBERS WEEK", "Up to 40% off trail", "Explore", 0xC241_0CFF, "mountain.2.fill"),
            HeroSlide::new("NEW SEASON", "Layers for the cold", "Browse", 0x0F76_6EFF, "snowflake"),
        ],
        slide,
        page_width,
        theme,
        |_| {},
    );
    let filter = cx.create_signal(0usize);
    filter_chip_rail(cx, &["All", "Running", "Trail", "Outerwear", "Bags", "Sale"], filter, theme);
    ResponsiveGrid::columns(2, 3, 4).gap(theme.m).mount(cx, move |cx| {
        staggered_entrance(cx, &listings(), DEFAULT_STAGGER_MS, move |cx, i, l| {
            let fav = cx.create_signal(false);
            let color = cx.create_signal(0usize);
            listing_card_with_detail(cx, l, fav, color, detail, i, theme, move || bag.update(|b| *b += 1))
        });
    });
    section(cx, "Reviews", theme, |cx| {
        review_summary(
            cx,
            ReviewStats { average_tenths: 46, histogram: [812, 296, 104, 41, 31], verified_pct: 92 },
            theme,
        );
    });
    section(cx, "Order summary", theme, |cx| {
        price_breakdown_card(
            cx,
            &[
                PriceLine::new("Subtotal", "$304.94"),
                PriceLine::new("Members discount", "-$30.49").tone(Tone::Success),
                PriceLine::new("Shipping", "Free"),
                PriceLine::new("Estimated tax", "$24.70"),
            ],
            "Total",
            "$299.15",
            theme,
        );
    });
    section(cx, "Tracking", theme, |cx| {
        order_timeline(
            cx,
            &[
                TimelineStep::new("Order placed", "Confirmation #SC-48211", "Dec 9, 09:12"),
                TimelineStep::new("Packed", "Ready at the Oakland hub", "Dec 9, 16:40"),
                TimelineStep::new("Shipped", "UPS 1Z 999 AA1 01 2345 6784", "Dec 10, 08:05"),
                TimelineStep::new("Delivered", "", ""),
            ],
            2,
            theme,
        );
    });
    let day = cx.create_signal(CalendarDate::new(2026, 12, 11));
    let slot = cx.create_signal(None::<usize>);
    section(cx, "Book a fitting", theme, move |cx| {
        booking_slot_picker(
            cx,
            CalendarDate::new(2026, 12, 10),
            day,
            &[
                Slot::open("9:00 AM"),
                Slot::taken("9:30 AM"),
                Slot::open("10:00 AM"),
                Slot::open("11:30 AM"),
                Slot::taken("1:00 PM"),
                Slot::open("2:30 PM"),
                Slot::open("4:00 PM"),
                Slot::open("5:30 PM"),
                Slot::taken("6:00 PM"),
            ],
            slot,
            theme,
        );
    });
}

// ---------------------------------------------------------------------------------------------
// 4. ChatRoom
// ---------------------------------------------------------------------------------------------

fn chat_page(cx: &mut UiContext<'_>, theme: Theme) {
    header(cx, "Messages & chat", "Messages", theme);
    let draft = cx.create_signal(String::new());
    MasterDetail::new(theme).mount(
        cx,
        |cx| {
            card(cx, theme, |cx| {
                for c in [
                    Conversation { name: "Jules Laurent".into(), initials: "JL".into(), last_message: "See you at 6 by the pier?".into(), time: "9:41".into(), unread: 2, online: true },
                    Conversation { name: "Design crit".into(), initials: "DC".into(), last_message: "Mika: shipped the new tokens".into(), time: "9:12".into(), unread: 14, online: false },
                    Conversation { name: "Sol Ortega".into(), initials: "SO".into(), last_message: "haha yes".into(), time: "Tue".into(), unread: 0, online: true },
                    Conversation { name: "Priya Tan".into(), initials: "PT".into(), last_message: "Sent the invoice".into(), time: "Mon".into(), unread: 0, online: false },
                ] {
                    swipeable_conversation_row(cx, &c, theme, || {}, || {}, || {});
                }
            })
            .padding(Insets::symmetric(theme.xs, 0.0));
        },
        move |cx| {
            cx.vstack(move |cx| {
                cx.vstack(|cx| {
                    use GroupPosition::{First, Last, Middle, Single};
                    use MessageDirection::{Incoming, Outgoing};
                    message_bubble(cx, "Morning! Still on for the trail run?", Incoming, First, None, None, theme);
                    message_media_bubble(
                        cx,
                        MediaTile::new(0x1E3A_8AFF, "mountain.2.fill", "Trail at sunrise"),
                        Some("Look at this view"),
                        Incoming,
                        Last,
                        Some("6:02"),
                        None,
                        theme,
                    );
                    message_bubble(cx, "Absolutely. Bringing the new shoes.", Outgoing, First, None, None, theme);
                    message_bubble(cx, "Coffee after?", Outgoing, Middle, None, None, theme);
                    message_bubble(cx, "My treat this time.", Outgoing, Last, Some("6:04"), Some(Receipt::Read), theme);
                    message_bubble(cx, "Deal. See you at 6 by the pier?", Incoming, Single, Some("9:41"), None, theme);
                    message_bubble(cx, "On my way", Outgoing, Single, Some("9:42"), Some(Receipt::Delivered), theme);
                    typing_indicator(cx, Some("Jules"), theme);
                })
                .gap(2.0)
                .padding(Insets::all(theme.m))
                .width(Dimension::Percent(100.0));
                chat_input_dock(cx, draft, theme, || {}, |_| {});
            })
            .background(theme.surface_elevated)
            .border(theme.hairline_width, theme.hairline)
            .corner_radius(theme.radius_card)
            .width(Dimension::Percent(100.0));
        },
    );
}

// ---------------------------------------------------------------------------------------------
// 5. Dashboard
// ---------------------------------------------------------------------------------------------

fn dashboard_page(cx: &mut UiContext<'_>, theme: Theme) {
    header(cx, "Fintech dashboard", "Good morning", theme);
    let balance = cx.create_signal(12_480.0f64);
    let fmt: fn(f64) -> String = |v| format!("${}", scion_ui::blocks::grouped(v.round() as u64));
    cx.vstack(move |cx| {
        for m in [
            Metric::new("Balance", "$12,480", "+4.2%", Trend::Up, &[8.0, 9.0, 9.5, 10.0, 11.0, 12.5]).live(balance, fmt),
            Metric::new("Revenue", "$48,210", "+12.4%", Trend::Up, &[22.0, 25.0, 24.0, 28.0, 31.0, 30.0, 36.0, 41.0]),
            Metric::new("Active users", "8,942", "+3.1%", Trend::Up, &[80.0, 82.0, 85.0, 84.0, 88.0, 90.0, 89.0, 92.0]),
            Metric::new("Churn", "2.3%", "-0.4%", Trend::Down, &[3.1, 3.0, 2.9, 2.8, 2.6, 2.5, 2.4, 2.3]).lower_is_better(),
            Metric::new("p95 latency", "182 ms", "+9 ms", Trend::Up, &[150.0, 160.0, 158.0, 170.0, 165.0, 175.0, 180.0, 182.0]).lower_is_better(),
        ] {
            metric_card(cx, &m, theme);
        }
    })
    .tag(GridColumns::new(1, 2, 3).tag())
    .gap(theme.m)
    .width(Dimension::Percent(100.0));
    button(cx, "Simulate deposit", ButtonVariant::Secondary, theme)
        .interactive_press()
        .on_tap(move || balance.update(|b| *b += 1_250.0));
    data_list_card(cx, "Recent activity", Some("See all"), theme, || {}, |cx| {
        for item in [
            LedgerItem { symbol: "cup.and.saucer.fill".into(), title: "Blue Bottle Coffee".into(), subtitle: "Food & drink \u{00B7} 9:41".into(), status: ("Pending".into(), Tone::Warning), amount: "-$6.50".into(), incoming: false },
            LedgerItem { symbol: "building.columns.fill".into(), title: "Payroll".into(), subtitle: "Income \u{00B7} Yesterday".into(), status: ("Cleared".into(), Tone::Success), amount: "+$4,820.00".into(), incoming: true },
            LedgerItem { symbol: "cart.fill".into(), title: "Market Hall".into(), subtitle: "Groceries \u{00B7} Mon".into(), status: ("Cleared".into(), Tone::Success), amount: "-$84.12".into(), incoming: false },
            LedgerItem { symbol: "arrow.uturn.left".into(), title: "Refund: Daypack".into(), subtitle: "Returns \u{00B7} Sun".into(), status: ("Failed".into(), Tone::Danger), amount: "+$89.00".into(), incoming: true },
        ] {
            activity_ledger_row(cx, &item, theme).on_tap(|| {});
        }
    });
    let goal = cx.create_signal(0.64f32);
    cx.hstack(move |cx| {
        card(cx, theme, move |cx| {
            styled_text(cx, "Savings goal", TextStyle::title(theme));
            cx.hstack(move |cx| {
                progress_ring(cx, goal, 96.0, "of $10K", theme);
                cx.vstack(|cx| {
                    key_value_row(cx, "Saved", "$6,400", true, theme);
                    key_value_row(cx, "Monthly", "$800", true, theme);
                    key_value_row(cx, "ETA", "May 2027", false, theme);
                })
                .flex_grow(1.0)
                .min_width(Dimension::Px(0.0));
            })
            .align_items(Align::Center)
            .gap(theme.l)
            .width(Dimension::Percent(100.0));
        });
    })
    .width(Dimension::Percent(100.0));
    card(cx, theme, |cx| {
        styled_text(cx, "Account", TextStyle::title(theme));
        key_value_row(cx, "Plan", "Pro (annual)", false, theme);
        key_value_row(cx, "Card", "\u{2022}\u{2022}\u{2022}\u{2022} 4821", true, theme);
        key_value_row(cx, "Next invoice", "Jan 1, 2027", false, theme);
    });
}

// ---------------------------------------------------------------------------------------------
// 6. Themes
// ---------------------------------------------------------------------------------------------

fn theme_preview(cx: &mut UiContext<'_>, preset: Preset, dark: bool) {
    let t = preset.theme(dark);
    let name = format!("{} \u{00B7} {}", preset.name(), if dark { "Dark" } else { "Light" });
    cx.vstack(move |cx| {
        styled_text(cx, name, TextStyle::title(t));
        styled_text(cx, "$1,284.00", TextStyle::headline(t).tabular());
        styled_text(cx, "Body copy stays legible on every surface.", TextStyle::body(t));
        cx.hstack(move |cx| {
            status_pill(cx, "Paid", Tone::Success, t);
            status_pill(cx, "Due", Tone::Warning, t);
            status_pill(cx, "Failed", Tone::Danger, t);
        })
        .gap(t.xs)
        .flex_wrap(true);
        button(cx, "Continue", ButtonVariant::Primary, t).on_tap(|| {});
    })
    .tag(format!("theme-{}-{}", preset.name().to_lowercase(), if dark { "dark" } else { "light" }))
    .gap(t.s)
    .padding(Insets::all(t.l))
    .background(t.surface)
    .border(t.hairline_width, t.hairline)
    .corner_radius(t.radius_card)
    .min_width(Dimension::Px(0.0));
}

fn themes_page(cx: &mut UiContext<'_>, theme: Theme) {
    header(cx, "Presets", "Themes", theme);
    let state = gallery_state();
    section(cx, "Live preset", theme, move |cx| {
        let picked = cx.create_signal(Preset::ALL.iter().position(|p| *p == state.preset).unwrap_or(0));
        filter_chip_rail(cx, &Preset::ALL.map(Preset::name), picked, theme);
        let mode = cx.create_signal(match state.appearance {
            Appearance::System => 0usize,
            Appearance::Light => 1,
            Appearance::Dark => 2,
        });
        segmented_control(cx, &["System", "Light", "Dark"], mode, theme);
        button(cx, "Apply theme", ButtonVariant::Primary, theme)
            .interactive_press()
            .on_tap(move || {
                let appearance = [Appearance::System, Appearance::Light, Appearance::Dark][mode.get_untracked().min(2)];
                switch_theme(Preset::ALL[picked.get_untracked().min(Preset::ALL.len() - 1)], appearance);
            });
    });
    styled_text(
        cx,
        "Seven curated presets, each WCAG-checked in light and dark. Brand any of them with Theme::with_accent.",
        TextStyle::body(theme).color(theme.ink_secondary),
    );
    cx.vstack(|cx| {
        for preset in Preset::ALL {
            theme_preview(cx, preset, false);
            theme_preview(cx, preset, true);
        }
    })
    .tag(GridColumns::new(1, 2, 2).tag())
    .gap(theme.m)
    .width(Dimension::Percent(100.0));
}

// ---------------------------------------------------------------------------------------------
// Overlays
// ---------------------------------------------------------------------------------------------

fn overlays(cx: &mut UiContext<'_>, theme: Theme, h: GalleryHandles) {
    bottom_sheet(cx, "Filters", h.sheet, theme, move |cx| {
        let sort = cx.create_signal(0usize);
        radio_group(cx, &["Featured", "Newest", "Price: low to high", "Price: high to low"], sort, theme);
        button(cx, "Apply", ButtonVariant::Primary, theme).on_tap(move || h.sheet.set(false));
    });
    action_sheet(
        cx,
        h.actions,
        "Share this listing",
        vec![
            SheetAction::new("Copy link", || {}),
            SheetAction::new("Share to Messages", || {}),
            SheetAction::new("Report", || {}).destructive(),
        ],
        theme,
    );
    alert_dialog(cx, "Remove item?", "It will be moved to your saved list.", "Remove", h.alert, theme, || {});
    toast(cx, StatusKind::Success, "Added to bag", h.toast, theme);
}

scion_ui::android_entry!(build_app);
