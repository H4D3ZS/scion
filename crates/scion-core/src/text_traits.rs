//! The `scion:` text-traits list carried in `ResolvedTextStyle::font_family`.
//!
//! The list (`scion:font=Inter,lh=1.4,align=center`) is decoded by `scion_layout::TextTraits` for
//! measurement and by every mounter for drawing. The core only combines lists: a style set by a
//! theme must not drop the typeface, spacing, alignment or line limit set on the node itself.

/// `font_family` prefix marking a text-traits list instead of a font family name.
pub const TEXT_TRAITS_PREFIX: &str = "scion:";

/// Settings that stay on the node until something names them again.
const KEPT: [&str; 9] = ["font", "lh", "ls", "align", "lines", KEYBOARD, CONTENT, CAPITALS, CORRECTS];

/// The item that names a [`Keyboard`].
const KEYBOARD: &str = "kb";
/// The item that names a [`TextContent`].
const CONTENT: &str = "fill";
/// The item that names [`Capitals`].
const CAPITALS: &str = "caps";
/// The item that says whether what is typed is corrected: `on` or `off`.
const CORRECTS: &str = "fix";

/// Horizontal alignment of text inside its frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum TextAlign {
    /// The side reading starts from (left in English, right in Arabic).
    #[default]
    Start,
    /// Centered.
    Center,
    /// The side reading ends at.
    End,
}

impl TextAlign {
    /// The value written after `align=`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Center => "center",
            Self::End => "end",
        }
    }

    /// Decodes [`Self::name`].
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Start, Self::Center, Self::End].into_iter().find(|a| a.name() == name)
    }
}

/// The keys a text field opens with ([`NodeBuilder::keyboard`](crate::NodeBuilder::keyboard)).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Keyboard {
    /// The user's own keyboard.
    #[default]
    Text,
    /// Letters, with `@` and `.` at hand.
    Email,
    /// The digits 0 to 9, which Rust can parse whatever the user's language.
    Number,
    /// Digits and the user's decimal separator, which is a comma in much of the world: `str::parse` takes
    /// only a point.
    Decimal,
    /// A telephone keypad, with `+`, `*` and `#`.
    Phone,
    /// Letters, with `/` and `.` at hand and no space.
    Url,
}

impl Keyboard {
    /// Every keyboard.
    pub const ALL: [Self; 6] = [Self::Text, Self::Email, Self::Number, Self::Decimal, Self::Phone, Self::Url];

    /// The value written after `kb=`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Email => "email",
            Self::Number => "number",
            Self::Decimal => "decimal",
            Self::Phone => "phone",
            Self::Url => "url",
        }
    }

    /// Decodes [`Self::name`].
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|keyboard| keyboard.name() == name)
    }
}

/// What a text field asks for, so that the system can offer to fill it in: a saved password, the code
/// that has just come by message, the user's own address
/// ([`NodeBuilder::content_type`](crate::NodeBuilder::content_type)).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum TextContent {
    /// A full name.
    Name,
    /// A first name.
    GivenName,
    /// A last name.
    FamilyName,
    /// An email address.
    Email,
    /// A telephone number.
    Phone,
    /// A web address.
    Url,
    /// What an account is known by. Beside a [`Self::Password`] field, the system offers both at once.
    /// Where that is an email address, add [`Keyboard::Email`].
    Username,
    /// The password of an account the user has.
    Password,
    /// The password of an account being made, or a changed one. The system offers a strong one, and to
    /// save it.
    NewPassword,
    /// A code sent for one sign-in.
    OneTimeCode,
    /// A street and house number.
    StreetAddress,
    /// A postal code.
    PostalCode,
    /// The number of a payment card. A secret, though it is not masked: it is never saved with the screen.
    CardNumber,
    /// The few digits on the back of a payment card. A secret, as [`Self::CardNumber`] is.
    CardSecurityCode,
}

impl TextContent {
    /// Every kind of content.
    pub const ALL: [Self; 14] = [
        Self::Name,
        Self::GivenName,
        Self::FamilyName,
        Self::Email,
        Self::Phone,
        Self::Url,
        Self::Username,
        Self::Password,
        Self::NewPassword,
        Self::OneTimeCode,
        Self::StreetAddress,
        Self::PostalCode,
        Self::CardNumber,
        Self::CardSecurityCode,
    ];

    /// The value written after `fill=`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::GivenName => "given-name",
            Self::FamilyName => "family-name",
            Self::Email => "email",
            Self::Phone => "phone",
            Self::Url => "url",
            Self::Username => "username",
            Self::Password => "password",
            Self::NewPassword => "new-password",
            Self::OneTimeCode => "one-time-code",
            Self::StreetAddress => "street-address",
            Self::PostalCode => "postal-code",
            Self::CardNumber => "card-number",
            Self::CardSecurityCode => "card-security-code",
        }
    }

    /// Decodes [`Self::name`].
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|content| content.name() == name)
    }

    /// The keyboard a field for this opens with, unless it names another.
    #[must_use]
    pub const fn keyboard(self) -> Keyboard {
        match self {
            Self::Email => Keyboard::Email,
            Self::Phone => Keyboard::Phone,
            Self::Url => Keyboard::Url,
            Self::OneTimeCode | Self::CardNumber | Self::CardSecurityCode => Keyboard::Number,
            // A postal code has letters in much of the world.
            _ => Keyboard::Text,
        }
    }
}

/// Which letters the keyboard makes capital by itself
/// ([`NodeBuilder::capitals`](crate::NodeBuilder::capitals)).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Capitals {
    /// None.
    Never,
    /// The first of each word.
    Words,
    /// The first of each sentence.
    Sentences,
    /// Every one.
    All,
}

impl Capitals {
    /// Every choice.
    pub const ALL: [Self; 4] = [Self::Never, Self::Words, Self::Sentences, Self::All];

    /// The value written after `caps=`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Never => "never",
            Self::Words => "words",
            Self::Sentences => "sentences",
            Self::All => "all",
        }
    }

    /// Decodes [`Self::name`].
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|capitals| capitals.name() == name)
    }
}

/// What a text field is for, as a host reads it off the node's `font_family`. What the field does not
/// say follows from what it does, here and not in each host.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TextEntry {
    /// The keyboard it opens with.
    pub keyboard: Keyboard,
    /// What the system may offer to fill in.
    pub content: Option<TextContent>,
    /// Which letters the keyboard makes capital.
    pub capitals: Capitals,
    /// Whether the keyboard corrects words, marks unknown ones and curls quotes. In anything but prose
    /// that changes what the user meant, and what a keyboard corrects it also remembers.
    pub corrects: bool,
}

impl Default for TextEntry {
    /// Prose.
    fn default() -> Self {
        Self { keyboard: Keyboard::Text, content: None, capitals: Capitals::Sentences, corrects: true }
    }
}

impl TextEntry {
    /// Decodes a traits list. A plain family name, and a name no host knows, ask for nothing.
    #[must_use]
    pub fn parse(font_family: Option<&str>) -> Self {
        let list = font_family.and_then(|family| family.strip_prefix(TEXT_TRAITS_PREFIX)).unwrap_or_default();
        let value = |name: &str| {
            list.split(',').filter_map(|item| item.trim().split_once('=')).find(|(key, _)| *key == name).map(|(_, value)| value)
        };
        let content = value(CONTENT).and_then(TextContent::from_name);
        let keyboard = value(KEYBOARD).and_then(Keyboard::from_name);
        let implied = Self::implied(keyboard, content);
        Self {
            capitals: value(CAPITALS).and_then(Capitals::from_name).unwrap_or(implied.capitals),
            corrects: match value(CORRECTS) {
                Some("on") => true,
                Some("off") => false,
                _ => implied.corrects,
            },
            ..implied
        }
    }

    fn implied(keyboard: Option<Keyboard>, content: Option<TextContent>) -> Self {
        let keyboard = keyboard.or(content.map(TextContent::keyboard)).unwrap_or_default();
        let capitals = match content {
            Some(TextContent::Name | TextContent::GivenName | TextContent::FamilyName | TextContent::StreetAddress) => {
                Capitals::Words
            }
            Some(TextContent::PostalCode) => Capitals::All,
            None if keyboard == Keyboard::Text => Capitals::Sentences,
            _ => Capitals::Never,
        };
        Self { keyboard, content, capitals, corrects: content.is_none() && keyboard == Keyboard::Text }
    }

    /// This, for a field whose text is masked or has been. A password that is shown is a password all the
    /// same, and a keyboard would put it among its suggestions.
    #[must_use]
    pub const fn secret(self) -> Self {
        Self { capitals: Capitals::Never, corrects: false, ..self }
    }
}

/// `existing` for a field with this keyboard.
pub(crate) fn set_keyboard(existing: Option<&str>, keyboard: Keyboard) -> Option<String> {
    set(existing, KEYBOARD, keyboard.name())
}

/// `existing` for a field with this content.
pub(crate) fn set_content(existing: Option<&str>, content: TextContent) -> Option<String> {
    set(existing, CONTENT, content.name())
}

/// `existing` for a field that makes these letters capital.
pub(crate) fn set_capitals(existing: Option<&str>, capitals: Capitals) -> Option<String> {
    set(existing, CAPITALS, capitals.name())
}

/// `existing` for a field that is corrected, or not.
pub(crate) fn set_corrects(existing: Option<&str>, corrects: bool) -> Option<String> {
    set(existing, CORRECTS, if corrects { "on" } else { "off" })
}

fn key(item: &str) -> &str {
    item.split('=').next().unwrap_or(item)
}

/// A family as list items: a plain name is one `font=` item.
fn items(family: &str) -> Vec<String> {
    match family.strip_prefix(TEXT_TRAITS_PREFIX) {
        Some(list) => list.split(',').map(str::trim).filter(|i| !i.is_empty()).map(str::to_string).collect(),
        // A comma would end the item.
        None if family.is_empty() => Vec::new(),
        None => vec![format!("font={}", family.replace(',', " "))],
    }
}

fn join(items: &[String]) -> Option<String> {
    match items {
        [] => None,
        [only] if only.starts_with("font=") => Some(only["font=".len()..].to_string()),
        _ => Some(format!("{TEXT_TRAITS_PREFIX}{}", items.join(","))),
    }
}

/// The family of a node that had `existing` and is given the style family `incoming`.
///
/// Typeface, line height, letter spacing, alignment, line limit and what a field is for survive unless
/// `incoming` names them; everything else (tabular digits, scale cap, masking) is what `incoming` says.
pub(crate) fn restyle(existing: Option<&str>, incoming: Option<String>) -> Option<String> {
    let Some(existing) = existing.filter(|e| Some(*e) != incoming.as_deref()) else {
        return incoming;
    };
    let mut next = incoming.as_deref().map(items).unwrap_or_default();
    for item in items(existing) {
        if KEPT.contains(&key(&item)) && !next.iter().any(|n| key(n) == key(&item)) {
            next.push(item);
        }
    }
    join(&next)
}

/// Whether a field of this family shows dots for what is typed.
pub(crate) fn is_masked(family: Option<&str>) -> bool {
    family.and_then(|f| f.strip_prefix(TEXT_TRAITS_PREFIX)).is_some_and(|list| list.split(',').any(|item| item.trim() == "secure"))
}

/// Whether what is typed into a field of this family is a secret: it is masked, or the field asks for a password, a
/// code or a card. A field of boxes for a passcode shows its digits and masks nothing.
pub(crate) fn takes_a_secret(family: Option<&str>) -> bool {
    use TextContent::{CardNumber, CardSecurityCode, NewPassword, OneTimeCode, Password};
    let secrets = [Password, NewPassword, OneTimeCode, CardNumber, CardSecurityCode];
    is_masked(family) || TextEntry::parse(family).content.is_some_and(|content| secrets.contains(&content))
}

/// `existing` with one item set, everything else kept.
pub(crate) fn set(existing: Option<&str>, name: &str, value: &str) -> Option<String> {
    let mut next = existing.map(items).unwrap_or_default();
    next.retain(|item| key(item) != name);
    next.push(format!("{name}={}", value.replace(',', " ")));
    join(&next)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_theme_style_keeps_what_the_node_set() {
        let node = set(set(None, "font", "Inter").as_deref(), "lines", "2");
        assert_eq!(node.as_deref(), Some("scion:font=Inter,lines=2"));
        assert_eq!(
            restyle(node.as_deref(), Some("scion:tnum,cap=1.35".into())).as_deref(),
            Some("scion:tnum,cap=1.35,font=Inter,lines=2")
        );
        assert_eq!(restyle(node.as_deref(), None), node);
        assert_eq!(restyle(node.as_deref(), Some("Lora".into())).as_deref(), Some("scion:font=Lora,lines=2"));
    }

    #[test]
    fn modes_follow_the_incoming_style() {
        assert_eq!(restyle(Some("scion:secure"), None), None);
        assert_eq!(restyle(Some("scion:tnum"), Some("scion:rich".into())).as_deref(), Some("scion:rich"));
        assert_eq!(restyle(None, Some("Inter".into())).as_deref(), Some("Inter"));
    }

    /// A password field is restyled each time its text is shown or masked.
    #[test]
    fn a_style_does_not_change_what_a_field_is_for() {
        let field = set_content(Some("scion:secure"), TextContent::Password);
        assert_eq!(field.as_deref(), Some("scion:secure,fill=password"));
        assert_eq!(restyle(field.as_deref(), None).as_deref(), Some("scion:fill=password"));
        let shown = restyle(set_keyboard(None, Keyboard::Email).as_deref(), Some("Inter".into()));
        assert_eq!(TextEntry::parse(shown.as_deref()).keyboard, Keyboard::Email);
    }

    #[test]
    fn every_keyboard_and_content_is_read_back() {
        for keyboard in Keyboard::ALL {
            let entry = TextEntry::parse(set_keyboard(None, keyboard).as_deref());
            assert_eq!((entry.keyboard, entry.content), (keyboard, None));
        }
        for content in TextContent::ALL {
            let entry = TextEntry::parse(set_content(Some("Inter"), content).as_deref());
            assert_eq!((entry.keyboard, entry.content), (content.keyboard(), Some(content)));
        }
        // The field's own choice wins, also when it is the plain one.
        let code = set_keyboard(set_content(None, TextContent::OneTimeCode).as_deref(), Keyboard::Text);
        assert_eq!(TextEntry::parse(code.as_deref()).keyboard, Keyboard::Text);
        for nothing in [None, Some("Inter"), Some("scion:secure,lh=2"), Some("scion:kb=morse,fill=shoe-size,caps=x,fix=y")] {
            assert_eq!(TextEntry::parse(nothing), TextEntry::default(), "{nothing:?}");
        }
    }

    #[test]
    fn only_prose_is_corrected() {
        let entry = |content| TextEntry::parse(set_content(None, content).as_deref());
        assert!(TextEntry::default().corrects);
        for content in TextContent::ALL {
            assert!(!entry(content).corrects, "{content:?} would be changed, and remembered");
        }
        for keyboard in Keyboard::ALL.into_iter().filter(|keyboard| *keyboard != Keyboard::Text) {
            let entry = TextEntry::parse(set_keyboard(None, keyboard).as_deref());
            assert_eq!((entry.capitals, entry.corrects), (Capitals::Never, false), "{keyboard:?}");
        }
        for exact in [TextContent::Username, TextContent::Password, TextContent::NewPassword, TextContent::Email] {
            assert_eq!(entry(exact).capitals, Capitals::Never, "{exact:?}");
        }
        assert_eq!(entry(TextContent::FamilyName).capitals, Capitals::Words);
        assert_eq!(entry(TextContent::PostalCode).capitals, Capitals::All);
    }

    #[test]
    fn a_field_can_say_otherwise_and_a_secret_cannot() {
        for capitals in Capitals::ALL {
            let entry = TextEntry::parse(set_capitals(None, capitals).as_deref());
            assert_eq!(entry, TextEntry { capitals, ..TextEntry::default() });
        }
        let voucher = set_corrects(set_capitals(None, Capitals::All).as_deref(), false);
        assert_eq!(voucher.as_deref(), Some("scion:caps=all,fix=off"));
        let voucher = TextEntry::parse(voucher.as_deref());
        assert_eq!((voucher.capitals, voucher.corrects, voucher.keyboard), (Capitals::All, false, Keyboard::Text));
        let nickname = set_corrects(set_content(None, TextContent::Name).as_deref(), true);
        assert!(TextEntry::parse(nickname.as_deref()).corrects);

        let shown = TextEntry::default().secret();
        assert_eq!((shown.capitals, shown.corrects), (Capitals::Never, false));
    }

    #[test]
    fn a_plain_family_stays_plain() {
        assert_eq!(set(None, "font", "Inter").as_deref(), Some("Inter"));
        assert_eq!(set(Some("Inter"), "font", "Lora").as_deref(), Some("Lora"));
        assert_eq!(set(Some("scion:tnum"), "font", "A,B").as_deref(), Some("scion:tnum,font=A B"));
    }
}
