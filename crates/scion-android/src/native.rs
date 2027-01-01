//! Native components asked for by a `scion:native:*` node: which ones this host mounts, and the
//! [`OP_NATIVE`](crate::pack::OP_NATIVE) record that tells Java what one of them shows.
//!
//! The contract is `docs/evidence/framework-08/contracts/native-request-tags.md`. The request's data
//! is hidden nodes, whose ops the core may defer, so it is read off the arena here and sent whole:
//! Java never looks for the parts.

use scion_core::native::{self, NativeModel};
use scion_core::{HandlerId, NodeId, Runtime, WidgetKind, node_id_from_u64, node_id_to_i32_pair};

use crate::pack::{HOST_TAGS, OP_NATIVE, PackedBatch, handler_id_to_i32_pair};

/// The components mounted here and their numbers on the wire, which are their rows in section 6 of
/// the contract and are never reused. Every class behind them is in `android.jar` at API 24.
pub const COMPONENTS: [(&str, i32); 8] = [
    (native::ALERT, 1),
    (native::ACTION_SHEET, 2),
    (native::MENU, 3),
    (native::CONTEXT_MENU, 4),
    (native::SELECT, 5),
    (native::DATE, 6),
    (native::TIME, 7),
    (native::CALENDAR, 8),
];

/// Request flag: the record has a value.
pub const FLAG_VALUE: i32 = 1;
/// Request flag: a tap outside or Back does not close it.
pub const FLAG_PERSISTENT: i32 = 2;
/// Request flag: the value may be changed.
pub const FLAG_ENABLED: i32 = 4;
/// Request flag: the app is dark, whatever the system is.
pub const FLAG_DARK: i32 = 8;

/// Item flag: closes without choosing.
pub const ITEM_CANCEL: i32 = 1;
/// Item flag: drawn in the error colour.
pub const ITEM_DESTRUCTIVE: i32 = 2;
/// Item flag: starts a new group.
pub const ITEM_SEPARATED: i32 = 4;
/// Item flag: goes back.
pub const ITEM_BACK: i32 = 8;
/// Item flag: may be picked.
pub const ITEM_ENABLED: i32 = 16;
/// Item flag: is the current choice.
pub const ITEM_SELECTED: i32 = 32;

/// Everything this host mounts or acts on, for [`native::declare`].
#[must_use]
pub fn declared() -> Vec<&'static str> {
    // A material is an option of `scion:glass`, and bases are what is declared.
    let modifiers = HOST_TAGS.into_iter().filter(|tag| !tag.starts_with("scion:glass:"));
    COMPONENTS.iter().map(|(base, _)| *base).chain(modifiers).collect()
}

/// The number of the component `tag` asks for.
fn component(tag: &str) -> Option<i32> {
    COMPONENTS.iter().find(|(base, _)| is(tag, base)).map(|(_, number)| *number)
}

/// Whether `tag` is `base`, with or without options.
fn is(tag: &str, base: &str) -> bool {
    tag.strip_prefix(base).is_some_and(|rest| rest.is_empty() || rest.starts_with(':'))
}

/// Whether the node just created is a request to keep reading. A request that cannot be honoured is
/// refused out loud: its view stays the plain container it is without the tag.
pub(crate) fn accepts(tag: &str, kind: WidgetKind) -> bool {
    if tag == "scion:sheet" {
        refuse(tag, "android.jar has no draggable sheet; the content stays where it is in the tree");
        return false;
    }
    if !tag.starts_with("scion:native:") {
        return false;
    }
    if is(tag, native::SEARCH) {
        // Another class for the same field, which Java makes of the tag. There is nothing to keep reading.
        if kind != WidgetKind::TextInput {
            refuse(tag, "a search field must be a text input");
        }
        return false;
    }
    let why = match component(tag) {
        None => "this host does not declare it",
        Some(_) if kind != WidgetKind::View => "a native request must be a plain view",
        Some(3 | 4) if anchor(tag).is_none() => "a menu needs an anchor=<node> option",
        Some(_) => return true,
    };
    refuse(tag, why);
    false
}

fn refuse(tag: &str, why: &'static str) {
    if native::refuse(tag, why) && cfg!(debug_assertions) {
        let line = format!("[scion] {tag} refused: {why}");
        #[cfg(all(target_os = "android", any(debug_assertions, feature = "devtools")))]
        crate::logcat::info(&line);
        #[cfg(not(target_os = "android"))]
        eprintln!("{line}");
        let _ = line;
    }
}

fn anchor(tag: &str) -> Option<NodeId> {
    let id = tag.split(':').find_map(|option| option.strip_prefix("anchor="))?;
    id.parse().ok().map(node_id_from_u64)
}

/// What a request shows now, as Java is told it.
#[derive(Clone, Debug, PartialEq)]
pub struct NativeRequest {
    /// The request's node, whose view holds an embedded control.
    pub id: NodeId,
    /// Its number in [`COMPONENTS`].
    pub component: i32,
    /// `FLAG_*` bits.
    pub flags: i32,
    /// Whether a presented component is showing, and what to tell when the user closes it.
    pub open: Option<(bool, HandlerId)>,
    /// Handler of the value; 0 without one.
    pub value_handler: HandlerId,
    /// Value, minimum, maximum and step; sent with [`FLAG_VALUE`].
    pub value: [f32; 4],
    /// Accent as `0xRRGGBBAA`; 0 is the platform's own.
    pub tint: u32,
    /// The tag, for messages.
    pub tag: String,
    /// Accessible name.
    pub label: Option<String>,
    /// Accessible hint.
    pub hint: Option<String>,
    /// Title of a dialog.
    pub title: Option<String>,
    /// Text of a dialog.
    pub message: Option<String>,
    /// The node a menu opens at.
    pub anchor: Option<NodeId>,
    /// The choices, in order.
    pub items: Vec<NativeChoice>,
}

/// One choice of a [`NativeRequest`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeChoice {
    /// What it reads.
    pub label: String,
    /// What a screen reader says.
    pub spoken: String,
    /// Name of its system symbol.
    pub symbol: Option<String>,
    /// `ITEM_*` bits.
    pub flags: i32,
    /// Handler of a pick; 0 without one.
    pub tap: HandlerId,
}

impl NativeRequest {
    /// Reads the request at `id`; `None` once it is gone.
    #[must_use]
    pub fn read(runtime: &Runtime, id: NodeId) -> Option<Self> {
        let model = native::read(runtime, id)?;
        let component = component(&model.tag)?;
        let mut flags = 0;
        for (bit, on) in [
            (FLAG_VALUE, model.value.is_some()),
            (FLAG_PERSISTENT, model.flag("persistent")),
            (FLAG_ENABLED, model.value.as_ref().is_some_and(|(control, _)| control.enabled)),
            (FLAG_DARK, runtime.viewport().dark_mode),
        ] {
            flags |= if on { bit } else { 0 };
        }
        let NativeModel { tag, label, hint, tint, title, message, items, value, open, .. } = model;
        Some(Self {
            id,
            component,
            flags,
            open: open.map(|(open, handler)| (open, handler.unwrap_or(0))),
            value_handler: value.as_ref().and_then(|(_, handler)| *handler).unwrap_or(0),
            value: value.map_or([0.0; 4], |(control, _)| [control.value, control.min, control.max, control.step]),
            tint: tint.unwrap_or(0),
            anchor: anchor(&tag),
            tag,
            label,
            hint,
            title,
            message,
            items: items
                .into_iter()
                .map(|item| NativeChoice {
                    flags: [
                        (ITEM_CANCEL, item.cancel),
                        (ITEM_DESTRUCTIVE, item.destructive),
                        (ITEM_SEPARATED, item.separated),
                        (ITEM_BACK, item.back),
                        (ITEM_ENABLED, item.enabled),
                        (ITEM_SELECTED, item.selected),
                    ]
                    .into_iter()
                    .fold(0, |bits, (bit, on)| if on { bits | bit } else { bits }),
                    label: item.label,
                    spoken: item.spoken,
                    symbol: item.symbol,
                    tap: item.tap.unwrap_or(0),
                })
                .collect(),
        })
    }

    /// Whether the user acts on this request through `handler`.
    #[must_use]
    pub fn runs(&self, handler: HandlerId) -> bool {
        self.value_handler == handler
            || self.open.is_some_and(|(_, open)| open == handler)
            || self.items.iter().any(|item| item.tap == handler)
    }

    /// Appends the record. Strings go in the frame's own table.
    pub fn encode(&self, batch: &mut PackedBatch) {
        let (hi, lo) = node_id_to_i32_pair(self.id);
        let (open, open_handler) = self.open.map_or((-1, 0), |(open, handler)| (i32::from(open), handler));
        let (open_hi, open_lo) = handler_id_to_i32_pair(open_handler);
        let (value_hi, value_lo) = handler_id_to_i32_pair(self.value_handler);
        let (anchor_hi, anchor_lo) = self.anchor.map_or((0, 0), node_id_to_i32_pair);
        let tag = slot(batch, &self.tag);
        let texts = [&self.label, &self.hint, &self.title, &self.message];
        let [label, hint, title, message] = texts.map(|text| opt_slot(batch, text.as_deref()));
        batch.opcodes.extend_from_slice(&[
            OP_NATIVE,
            hi,
            lo,
            self.component,
            self.flags,
            open,
            open_hi,
            open_lo,
            value_hi,
            value_lo,
            self.tint as i32,
            tag,
            label,
            hint,
            title,
            message,
            anchor_hi,
            anchor_lo,
            self.items.len() as i32,
        ]);
        for item in &self.items {
            let label = slot(batch, &item.label);
            let spoken = slot(batch, &item.spoken);
            let symbol = opt_slot(batch, item.symbol.as_deref());
            let (tap_hi, tap_lo) = handler_id_to_i32_pair(item.tap);
            batch.opcodes.extend_from_slice(&[label, spoken, symbol, item.flags, tap_hi, tap_lo]);
        }
        if self.flags & FLAG_VALUE != 0 {
            batch.floats.extend_from_slice(&self.value);
        }
    }
}

/// The place of `text` in the frame's string table. A frame has at most a few requests in it.
pub(crate) fn slot(batch: &mut PackedBatch, text: &str) -> i32 {
    if let Some(at) = (0..batch.strings.len()).find(|&at| batch.strings[at] == text && batch.picture(at).is_none()) {
        return at as i32;
    }
    batch.strings.push(text.to_owned());
    batch.strings.len() as i32 - 1
}

fn opt_slot(batch: &mut PackedBatch, text: Option<&str>) -> i32 {
    text.map_or(-1, |text| slot(batch, text))
}
