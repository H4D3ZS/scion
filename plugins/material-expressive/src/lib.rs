//! Google's own Material 3 Expressive controls on Android, for an app that asks for them.
//!
//! They are not in the platform. They come from `com.google.android.material`, which brings androidx, so they are a plugin: an
//! app that does not name this crate has no class, no byte and no step of its build from it, and Scion's runner knows
//! nothing of it either.
//!
//! ```
//! use scion_core::{Runtime, Signal};
//! use scion_plugin_material_expressive::Expressive;
//!
//! # let mut rt = Runtime::new();
//! # rt.build(|cx| {
//! let size: Signal<usize> = cx.use_state(1);
//! cx.view(|cx| {
//!     let material = Expressive::new(0x6750_A4FF);
//!     if material.segmented(cx, "Size", &["S", "M", "L"], size).is_err() {
//!         // iOS, the web, a test: what the app shows there.
//!         cx.text("S M L");
//!     }
//! });
//! # });
//! ```
//!
//! Each control shows what the app's signal says, and goes back to it when the app refuses a change.
//!
//! **What it is not.** The app calls these functions itself: `mount_native` of `scion_ui` goes on drawing its own. A sheet
//! here ([`Expressive::choose`]) has a title and choices. One that holds a tree of Scion's is *unsupported*: only the runner's
//! mounter can move a view of Scion's into another window, and a hook for that would be paid for by every app.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::collections::HashMap;
use std::io::Read;
use std::ops::RangeInclusive;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};

use scion_core::{LayoutDirection, NodeBuilder, Signal, UiContext};
pub use scion_plugin::{NativeFailure, Outcome, Reply, ScriptedNative, Support};
use scion_plugin::{Contract, Method, Plugin, wire};
use serde_json::{Value, json};

/// The name the native half answers to.
pub const SLUG: &str = "material-expressive";

/// What this crate and its native half agree on.
pub static CONTRACT: Contract = Contract {
    plugin: SLUG,
    platforms: &["android"],
    methods: &[
        Method::new("changes stream view:int -> value:float").on_main(),
        Method::new("choose call title:text labels:text[] look:json -> index:int").on_main().for_a_person(),
    ],
    permissions: &[],
    hooks: &[],
    views: &["segmented", "switch", "slider", "tabs", "progress", "loading"],
};

/// The adapter, `native/android/MaterialExpressivePlugin.java`.
pub const ADAPTER: &str = include_str!("../native/android/MaterialExpressivePlugin.java");

/// The library the adapter is written for.
pub const LIBRARY: &str = "com.google.android.material:material:1.14.0";

/// The controls, in the colours that Material makes of one accent.
#[derive(Clone)]
pub struct Expressive {
    plugin: Plugin,
    accent: u32,
}

/// [`Expressive`] by the name that every plugin of the catalogue has.
pub type MaterialExpressivePlugin = Expressive;

impl Expressive {
    /// The controls in Material's own colours, or why there are none here.
    ///
    /// # Errors
    /// Where the app has no native half: on iOS, on the web and in a test.
    ///
    /// ```
    /// use scion_plugin_material_expressive::MaterialExpressivePlugin;
    /// assert!(MaterialExpressivePlugin::linked().is_err(), "a computer has no Android controls");
    /// ```
    pub fn linked() -> Result<Self, NativeFailure> {
        let material = Self::new(0);
        material.support().adapter()?;
        Ok(material)
    }

    /// Controls whose palette is made of `accent` (`0xRRGGBBAA`) from Android 12 on, and is Material's own before. 0 is
    /// Material's own everywhere.
    #[must_use]
    pub const fn new(accent: u32) -> Self {
        Self { plugin: Plugin::connect(&CONTRACT), accent }
    }

    /// The same over a native half that a test writes, and what was asked of it.
    #[must_use]
    pub fn scripted(accent: u32, native: ScriptedNative) -> (Self, Arc<ScriptedNative>) {
        let (plugin, native) = native.connect(&CONTRACT);
        (Self { plugin, accent }, native)
    }

    /// Whether there is a native half in this build.
    #[must_use]
    pub fn support(&self) -> Arc<Support> {
        self.plugin.support()
    }

    /// A connected group of buttons, of which one is chosen. `label` names it for a screen reader.
    ///
    /// # Errors
    /// Where there is no such control, and then nothing is mounted. So it is with each of these.
    pub fn segmented<'a>(
        &self,
        cx: &'a mut UiContext<'_>,
        label: &str,
        options: &[&str],
        selected: Signal<usize>,
    ) -> Result<NodeBuilder<'a>, NativeFailure> {
        let (label, labels) = (label.to_owned(), json!(options));
        let count = options.len();
        let show = move || json!({ "label": label, "labels": labels, "selected": selected.get() });
        let mounted = self.mount(cx, "segmented", show, move |index| choose_one(selected, index, count))?;
        Ok(mounted.height(48.0))
    }

    /// A switch. `label` is spoken and not shown.
    ///
    /// # Errors
    /// As [`Self::segmented`].
    pub fn switch<'a>(&self, cx: &'a mut UiContext<'_>, label: &str, on: Signal<bool>) -> Result<NodeBuilder<'a>, NativeFailure> {
        let label = label.to_owned();
        let show = move || json!({ "label": label, "on": on.get() });
        let mounted = self.mount(cx, "switch", show, move |value| on.set(value >= 0.5))?;
        // Android's 52 points, and a finger's height.
        Ok(mounted.width(52.0).height(48.0))
    }

    /// A slider over `range`, in steps of `step`, or without any for 0. `label` is spoken and not shown.
    ///
    /// # Errors
    /// As [`Self::segmented`], and when the range has no length or is not made of whole steps, which the library would end
    /// the app for.
    pub fn slider<'a>(
        &self,
        cx: &'a mut UiContext<'_>,
        label: &str,
        value: Signal<f32>,
        range: RangeInclusive<f32>,
        step: f32,
    ) -> Result<NodeBuilder<'a>, NativeFailure> {
        let (min, max) = range.into_inner();
        let steps = (max - min) / step;
        let is_whole = step == 0.0 || (step > 0.0 && (steps - steps.round()).abs() < 1e-3);
        if !(min < max && is_whole) {
            let why = format!("a slider from {min} to {max} in steps of {step}");
            return Err(NativeFailure::new(Outcome::Failed, "bad_range", why));
        }
        let on_step = move |at: f32| {
            let at = if at.is_finite() { at.clamp(min, max) } else { min };
            if step == 0.0 { at } else { min + ((at - min) / step).round() * step }
        };
        let label = label.to_owned();
        let show = move || json!({ "label": label, "value": on_step(value.get()), "min": min, "max": max, "step": step });
        let mounted = self.mount(cx, "slider", show, move |new| value.set(on_step(new)))?;
        Ok(mounted.height(48.0))
    }

    /// A bar of two to five tabs of `(symbol, label)`, each with a symbol as `Icon::system` names it. A tap reports also the
    /// tab that is current. The inset under it is the app's to leave.
    ///
    /// # Errors
    /// As [`Self::segmented`], and for another number of tabs.
    pub fn tab_bar<'a>(
        &self,
        cx: &'a mut UiContext<'_>,
        tabs: &[(&str, &str)],
        selected: impl Fn() -> usize + 'static,
        on_select: impl Fn(usize) + 'static,
    ) -> Result<NodeBuilder<'a>, NativeFailure> {
        let count = tabs.len();
        if !(2..=5).contains(&count) {
            return Err(NativeFailure::new(Outcome::Failed, "tab_count", format!("a bar has two to five tabs, and not {count}")));
        }
        let items: Vec<Value> = tabs.iter().map(|(symbol, label)| json!({ "label": label, "icon": drawing(symbol) })).collect();
        let show = move || json!({ "tabs": items, "selected": selected() });
        let mounted = self.mount(cx, "tabs", show, move |index| {
            if let Some(index) = index_of(index, count) {
                on_select(index);
            }
        })?;
        Ok(mounted.height(64.0))
    }

    /// A progress bar with a wave in it. `None` is a length nobody knows. `label` is spoken and not shown.
    ///
    /// # Errors
    /// As [`Self::segmented`].
    pub fn progress<'a>(
        &self,
        cx: &'a mut UiContext<'_>,
        label: &str,
        fraction: impl Fn() -> Option<f32> + 'static,
    ) -> Result<NodeBuilder<'a>, NativeFailure> {
        let label = label.to_owned();
        let show = move || json!({ "label": label, "fraction": fraction().map(|done| done.clamp(0.0, 1.0)) });
        Ok(self.place(cx, "progress", next_view(), show)?.height(10.0))
    }

    /// The shape that changes while something loads for a short time. `label` is spoken.
    ///
    /// # Errors
    /// As [`Self::segmented`].
    pub fn loading<'a>(&self, cx: &'a mut UiContext<'_>, label: &str) -> Result<NodeBuilder<'a>, NativeFailure> {
        let label = label.to_owned();
        Ok(self.place(cx, "loading", next_view(), move || json!({ "label": label }))?.width(48.0).height(48.0))
    }

    /// Shows a sheet with `title` and `labels`, and waits for the one that is chosen. Closed without a choice it is
    /// [`Outcome::NotExecuted`]. `cx` is asked for the appearance of the app.
    pub fn choose(&self, cx: &UiContext<'_>, title: &str, labels: &[&str]) -> Reply<i64> {
        let look = self.look(cx);
        self.plugin.ask("choose", &json!({ "title": title, "labels": labels, "look": look }), |reply| wire::field(&reply, "index"))
    }

    fn look(&self, cx: &UiContext<'_>) -> Value {
        let viewport = cx.viewport();
        json!({
            // Android's order, with the alpha first. 0 stays 0.
            "accent": if self.accent == 0 { 0 } else { self.accent >> 8 | 0xFF00_0000 },
            "dark": viewport.dark_mode,
            "rtl": viewport.direction == LayoutDirection::Rtl,
        })
    }

    /// Mounts `view` and gives `change` what the user does to it.
    fn mount<'a>(
        &self,
        cx: &'a mut UiContext<'_>,
        view: &str,
        show: impl Fn() -> Value + 'static,
        change: impl Fn(f32) + 'static,
    ) -> Result<NodeBuilder<'a>, NativeFailure> {
        self.plugin.view(view)?;
        let id = next_view();
        // The control has already moved when it reports. When the app refuses that, nothing else changed to say so.
        let heard = cx.create_signal(0u32);
        let mut changes = self.plugin.listen("changes", &json!({ "view": id }), |event| wire::field::<f64>(&event, "value"));
        cx.spawn(async move {
            while let Some(Ok(value)) = changes.next().await {
                change(value as f32);
                heard.update(|count| *count = count.wrapping_add(1));
            }
        });
        self.place(cx, view, id, move || {
            let mut shown = show();
            shown["heard"] = json!(heard.get());
            shown
        })
    }

    fn place<'a>(
        &self,
        cx: &'a mut UiContext<'_>,
        view: &str,
        id: u32,
        show: impl Fn() -> Value + 'static,
    ) -> Result<NodeBuilder<'a>, NativeFailure> {
        let slot = self.plugin.view(view)?;
        let look = self.look(cx);
        let params = move || {
            let mut shown = show();
            shown["view"] = json!(id);
            shown["look"] = look.clone();
            shown.to_string()
        };
        let first = params();
        Ok(cx.platform_view_with(slot, first).reactive(move |patch| patch.set_platform_params(params())))
    }
}

/// A number of its own for each control, by which its changes are told apart.
fn next_view() -> u32 {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn index_of(value: f32, count: usize) -> Option<usize> {
    (value >= 0.0 && value < count as f32).then_some(value as usize)
}

fn choose_one(selected: Signal<usize>, index: f32, count: usize) {
    if let Some(index) = index_of(index, count) {
        selected.set(index);
    }
}

/// The path data of a system symbol, in a box of `0 -960 960 960`; empty for one that Scion cannot draw. The library has no
/// symbols, and the runner keeps its own to itself.
fn drawing(symbol: &str) -> &'static str {
    static DRAWINGS: OnceLock<String> = OnceLock::new();
    static BY_NAME: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    let text = DRAWINGS.get_or_init(|| {
        let mut text = String::new();
        match flate2::read::ZlibDecoder::new(scion_core::SYMBOL_DRAWINGS).read_to_string(&mut text) {
            Ok(_) => text,
            Err(_) => String::new(),
        }
    });
    let by_name = BY_NAME.get_or_init(|| {
        let lines = text.lines().filter_map(|line| line.split_once('\t'));
        lines.flat_map(|(names, path)| names.split(' ').map(move |name| (name, path))).collect()
    });
    by_name.get(symbol).copied().unwrap_or_default()
}
