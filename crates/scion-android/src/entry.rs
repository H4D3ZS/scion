//! What is typed in a text field ([`TextEntry`]), in Android's words: its keyboard, what the system may offer to fill in,
//! capitals and correction. The names are those of `scion_core::component::EntryNames`.
//!
//! It is decided here and not in Java, because only the core knows what is a secret: a field that is masked or has been, one
//! that takes a password, a code or a card, and one in a box that is [private](scion_core::NodeBuilder::private).

use scion_core::{
    Capitals, Keyboard, MutationOp, NodeId, Runtime, TextContent, TextEntry, WidgetKind, native, node_id_to_i32_pair,
};

use crate::pack::{OP_ENTRY, PackedBatch};

/// `android.text.InputType`.
mod input_type {
    pub(super) const TYPE_CLASS_TEXT: i32 = 1;
    pub(super) const TYPE_CLASS_NUMBER: i32 = 2;
    pub(super) const TYPE_CLASS_PHONE: i32 = 3;
    pub(super) const TYPE_NUMBER_VARIATION_PASSWORD: i32 = 0x10;
    pub(super) const TYPE_NUMBER_FLAG_DECIMAL: i32 = 0x2000;
    pub(super) const TYPE_TEXT_VARIATION_URI: i32 = 0x10;
    pub(super) const TYPE_TEXT_VARIATION_EMAIL_ADDRESS: i32 = 0x20;
    pub(super) const TYPE_TEXT_VARIATION_PASSWORD: i32 = 0x80;
    pub(super) const TYPE_TEXT_VARIATION_VISIBLE_PASSWORD: i32 = 0x90;
    pub(super) const TYPE_TEXT_FLAG_CAP_CHARACTERS: i32 = 0x1000;
    pub(super) const TYPE_TEXT_FLAG_CAP_WORDS: i32 = 0x2000;
    pub(super) const TYPE_TEXT_FLAG_CAP_SENTENCES: i32 = 0x4000;
    pub(super) const TYPE_TEXT_FLAG_AUTO_CORRECT: i32 = 0x8000;
    pub(super) const TYPE_TEXT_FLAG_MULTI_LINE: i32 = 0x2_0000;
    pub(super) const TYPE_TEXT_FLAG_NO_SUGGESTIONS: i32 = 0x8_0000;
}
use input_type::*;

/// What Java is told about one field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldEntry {
    /// The field.
    pub id: NodeId,
    /// Its `android.text.InputType`.
    pub input_type: i32,
    /// Whether the keyboard may learn nothing from it.
    pub is_secret: bool,
    /// What the system may fill in. `None` leaves what the field had.
    pub hint: Option<String>,
}

impl FieldEntry {
    /// Reads the field `id`; `None` for anything else, and for a search field that says nothing: the platform's own has
    /// a type for that.
    #[must_use]
    pub fn read(runtime: &Runtime, id: NodeId) -> Option<Self> {
        let node = runtime.get_node(id)?;
        if !matches!(node.kind, WidgetKind::TextInput | WidgetKind::RichTextInput) {
            return None;
        }
        let style = node.resolved_text_style(&runtime.viewport());
        let entry = TextEntry::parse(style.font_family.as_deref());
        let traits = scion_layout::TextTraits::parse(style.font_family.as_deref());
        if !node.is_secret && entry == TextEntry::default() && node.tag.as_deref() == Some(native::SEARCH) {
            return None;
        }
        let has_lines = node.kind == WidgetKind::RichTextInput || traits.multiline;
        Some(Self {
            id,
            input_type: input_type(entry, node.is_secret, traits.secure, has_lines),
            is_secret: node.is_secret,
            hint: entry.content.and_then(autofill_hint).or(traits.secure.then_some("password")).map(str::to_owned),
        })
    }

    fn encode(&self, batch: &mut PackedBatch) {
        let (hi, lo) = node_id_to_i32_pair(self.id);
        let hint = self.hint.as_deref().map_or(-1, |hint| crate::native::slot(batch, hint));
        batch.opcodes.extend_from_slice(&[OP_ENTRY, hi, lo, self.input_type, i32::from(self.is_secret), hint]);
    }
}

/// Appends a record for each field that `ops` made or styled. A new style may mask the field or show it, and Java then
/// starts from another input type, so the record follows each of them.
pub(crate) fn append(batch: &mut PackedBatch, ops: &[MutationOp], runtime: &Runtime) {
    let mut told: Vec<NodeId> = Vec::new();
    for op in ops {
        let (MutationOp::CreateView { id, .. } | MutationOp::SetTextStyle { id, .. }) = op else { continue };
        if !told.contains(id)
            && let Some(entry) = FieldEntry::read(runtime, *id)
        {
            told.push(*id);
            entry.encode(batch);
        }
    }
}

fn input_type(entry: TextEntry, is_secret: bool, is_masked: bool, has_lines: bool) -> i32 {
    let keyboard = match entry.keyboard {
        Keyboard::Text => TYPE_CLASS_TEXT,
        Keyboard::Email => TYPE_CLASS_TEXT | TYPE_TEXT_VARIATION_EMAIL_ADDRESS,
        Keyboard::Url => TYPE_CLASS_TEXT | TYPE_TEXT_VARIATION_URI,
        // These suggest and learn nothing, so a secret needs no more than its mask.
        Keyboard::Number if is_masked => return TYPE_CLASS_NUMBER | TYPE_NUMBER_VARIATION_PASSWORD,
        Keyboard::Number => return TYPE_CLASS_NUMBER,
        Keyboard::Decimal if is_masked => return TYPE_CLASS_NUMBER | TYPE_NUMBER_FLAG_DECIMAL | TYPE_NUMBER_VARIATION_PASSWORD,
        Keyboard::Decimal => return TYPE_CLASS_NUMBER | TYPE_NUMBER_FLAG_DECIMAL,
        Keyboard::Phone => return TYPE_CLASS_PHONE,
    };
    let lines = if has_lines { TYPE_TEXT_FLAG_MULTI_LINE } else { 0 };
    if is_secret {
        // A text has one variation, and that nobody may learn it matters more than where the @ is.
        let variation = if is_masked { TYPE_TEXT_VARIATION_PASSWORD } else { TYPE_TEXT_VARIATION_VISIBLE_PASSWORD };
        let lines = if is_masked { 0 } else { lines };
        return TYPE_CLASS_TEXT | variation | TYPE_TEXT_FLAG_NO_SUGGESTIONS | lines;
    }
    let capitals = match entry.capitals {
        Capitals::Never => 0,
        Capitals::Words => TYPE_TEXT_FLAG_CAP_WORDS,
        Capitals::Sentences => TYPE_TEXT_FLAG_CAP_SENTENCES,
        Capitals::All => TYPE_TEXT_FLAG_CAP_CHARACTERS,
    };
    let corrects = if entry.corrects { TYPE_TEXT_FLAG_AUTO_CORRECT } else { TYPE_TEXT_FLAG_NO_SUGGESTIONS };
    keyboard | capitals | corrects | lines
}

/// The name in `View.AUTOFILL_HINT_*`, or in androidx's `HintConstants` where the platform has none. A service reads the
/// text, and no class of androidx is needed for it.
fn autofill_hint(content: TextContent) -> Option<&'static str> {
    Some(match content {
        TextContent::Name => "name",
        TextContent::GivenName => "personGivenName",
        TextContent::FamilyName => "personFamilyName",
        TextContent::Email => "emailAddress",
        TextContent::Phone => "phone",
        TextContent::Username => "username",
        TextContent::Password => "password",
        TextContent::NewPassword => "newPassword",
        TextContent::OneTimeCode => "smsOTPCode",
        TextContent::StreetAddress => "streetAddress",
        TextContent::PostalCode => "postalCode",
        TextContent::CardNumber => "creditCardNumber",
        TextContent::CardSecurityCode => "creditCardSecurityCode",
        // There is none for a web address: it has its keyboard.
        TextContent::Url => return None,
    })
}
