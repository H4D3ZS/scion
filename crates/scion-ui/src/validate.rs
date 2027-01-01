//! Form validation: a field that knows its own error, and a form that knows whether it may be
//! submitted.
//!
//! [`FormField`](crate::FormField) already draws an error against a control. What was missing is
//! everything before that: deciding what the error is, when to show it, and whether the whole form
//! is good. Writing that by hand once per form is how a twenty-screen application ends up with
//! twenty subtly different ideas of "required".
//!
//! ```no_run
//! # use scion_ui::prelude::*;
//! # fn demo(cx: &mut UiContext<'_>, theme: Theme) {
//! let email = Field::new(cx, "", vec![Rule::required("Enter your email"), Rule::email("That is not an email")]);
//! let name = Field::new(cx, "", vec![Rule::required("Enter your name"), Rule::max_len(40, "40 characters at most")]);
//! let form = Form::new(cx, vec![name, email]);
//!
//! name.mount(cx, "Name", "Ada Lovelace", theme);
//! email.mount(cx, "Email", "ada@example.com", theme);
//! button(cx, "Save", ButtonVariant::Primary, theme).on_tap(move || {
//!     if form.submit() {
//!         // every field passed; `name.value.get()` is safe to use
//!     }
//! });
//! # }
//! ```
//!
//! Errors stay hidden until the user leaves a field or submits, so a form does not turn red while
//! it is being filled in for the first time.

use std::rc::Rc;

use scion_core::{Dimension, Signal, TextContent, UiContext};

use crate::components::{FormField, secure_input_control, text_input_control};
use crate::theme::Theme;
use scion_core::NodeBuilder;

/// One condition a field's text has to meet.
///
/// Every rule except [`Rule::required`] passes on empty text, so an optional field with a format
/// rule is valid while it is empty — a field that must be filled in says so with `required`.
#[derive(Clone, Debug)]
pub enum Rule {
    /// Text that is not empty once trimmed.
    Required(String),
    /// At least `n` characters.
    MinLen(usize, String),
    /// At most `n` characters.
    MaxLen(usize, String),
    /// Something shaped like an address: one `@`, a dot after it, no spaces.
    Email(String),
    /// A number, as one writes it where the phone is ([`scion_core::region`]).
    Number(String),
    /// A number no smaller than this.
    Min(f64, String),
    /// A number no larger than this.
    Max(f64, String),
    /// The same text as another field, for a confirmation box.
    SameAs(Signal<String>, String),
    /// Anything else. A function pointer, not a closure, so a rule stays `Clone` and cheap.
    Custom(fn(&str) -> bool, String),
}

impl Rule {
    /// Text that is not empty once trimmed.
    #[must_use]
    pub fn required(message: impl Into<String>) -> Self {
        Self::Required(message.into())
    }

    /// At least `n` characters.
    #[must_use]
    pub fn min_len(n: usize, message: impl Into<String>) -> Self {
        Self::MinLen(n, message.into())
    }

    /// At most `n` characters.
    #[must_use]
    pub fn max_len(n: usize, message: impl Into<String>) -> Self {
        Self::MaxLen(n, message.into())
    }

    /// Something shaped like an email address.
    #[must_use]
    pub fn email(message: impl Into<String>) -> Self {
        Self::Email(message.into())
    }

    /// A number, as one writes it where the phone is: `1.234,5` or `1,234.5`.
    #[must_use]
    pub fn number(message: impl Into<String>) -> Self {
        Self::Number(message.into())
    }

    /// A number no smaller than `value`.
    #[must_use]
    pub fn min(value: f64, message: impl Into<String>) -> Self {
        Self::Min(value, message.into())
    }

    /// A number no larger than `value`.
    #[must_use]
    pub fn max(value: f64, message: impl Into<String>) -> Self {
        Self::Max(value, message.into())
    }

    /// The same text as `other`.
    #[must_use]
    pub fn same_as(other: Signal<String>, message: impl Into<String>) -> Self {
        Self::SameAs(other, message.into())
    }

    /// Passes when `test` returns `true`.
    #[must_use]
    pub fn custom(test: fn(&str) -> bool, message: impl Into<String>) -> Self {
        Self::Custom(test, message.into())
    }

    /// The message when `value` breaks this rule, `None` when it does not.
    #[must_use]
    pub fn check(&self, value: &str) -> Option<&str> {
        let trimmed = value.trim();
        let number = || scion_core::region::region().read_number(trimmed);
        let broken = match self {
            Self::Required(_) => trimmed.is_empty(),
            // An empty optional field is not a format mistake; `required` is what forbids empty.
            _ if trimmed.is_empty() => false,
            Self::MinLen(n, _) => trimmed.chars().count() < *n,
            Self::MaxLen(n, _) => trimmed.chars().count() > *n,
            Self::Email(_) => !is_email(trimmed),
            Self::Number(_) => number().is_none(),
            Self::Min(low, _) => number().is_none_or(|v| v < *low),
            Self::Max(high, _) => number().is_none_or(|v| v > *high),
            Self::SameAs(other, _) => other.with(|o| o.trim() != trimmed),
            Self::Custom(test, _) => !test(trimmed),
        };
        broken.then(|| self.message())
    }

    /// The message this rule shows when it is broken.
    #[must_use]
    pub fn message(&self) -> &str {
        match self {
            Self::Required(m)
            | Self::MinLen(_, m)
            | Self::MaxLen(_, m)
            | Self::Email(m)
            | Self::Number(m)
            | Self::Min(_, m)
            | Self::Max(_, m)
            | Self::SameAs(_, m)
            | Self::Custom(_, m) => m,
        }
    }
}

/// One `@`, something before it, and a dotted host after it, with no spaces anywhere. Deliberately
/// not RFC 5322: an address a person typed wrong is caught by sending to it, not by a regex.
fn is_email(value: &str) -> bool {
    let Some((user, host)) = value.split_once('@') else {
        return false;
    };
    !user.is_empty()
        && !host.starts_with('.')
        && !host.ends_with('.')
        && host.split_once('.').is_some_and(|(_, tld)| !tld.is_empty())
        && !value.contains(' ')
        && !host.contains('@')
}

/// A text value, the rules it has to meet, and whether its error is being shown yet.
///
/// A `Copy` handle, like every other Scion handle: pass it to a callback, keep it in a screen
/// struct, hand it to another function. The error is derived from the value, so there is no second
/// copy of the truth to keep in step.
#[derive(Clone, Copy, Debug)]
pub struct Field {
    /// The text itself, bound two-way to whatever control the field is mounted on.
    pub value: Signal<String>,
    /// Whether errors are shown yet: `false` until the user leaves the field or submits.
    showing: Signal<bool>,
    /// An error the application set itself, which outranks the rules.
    external: Signal<Option<String>>,
    rules: Signal<Rc<Vec<Rule>>>,
    is_private: bool,
}

impl Field {
    /// A field starting at `initial` that has to meet `rules`. One with a rule for numbers is a [`Self::for_number`].
    #[must_use]
    #[track_caller]
    pub fn new(cx: &UiContext<'_>, initial: impl Into<String>, rules: Vec<Rule>) -> Self {
        let is_number = rules.iter().any(|rule| matches!(rule, Rule::Number(_) | Rule::Min(..) | Rule::Max(..)));
        Self::made(cx, initial.into(), rules, is_number)
    }

    /// A field for a number or an amount that the app reads by itself, with
    /// [`read_amount`](scion_core::region::Region::read_amount) or in a rule of its own. When the region changes, what is typed
    /// gets the signs of the new one and stays the same number ([`UiContext::restores_number`]).
    ///
    /// ```
    /// use scion_core::region::region;
    /// use scion_ui::prelude::*;
    /// let is_amount = |typed: &str| region().read_amount(typed, 2).is_some();
    /// Runtime::new().build(|cx| {
    ///     let price = Field::for_number(cx, region().plain_amount(1_250, 2), vec![Rule::custom(is_amount, "An amount, please")]);
    ///     assert!(price.is_valid());
    /// });
    /// ```
    #[must_use]
    #[track_caller]
    pub fn for_number(cx: &UiContext<'_>, initial: impl Into<String>, rules: Vec<Rule>) -> Self {
        Self::made(cx, initial.into(), rules, true)
    }

    #[track_caller]
    fn made(cx: &UiContext<'_>, initial: String, rules: Vec<Rule>, is_number: bool) -> Self {
        let field = Self {
            value: cx.create_signal(initial),
            showing: cx.create_signal(false),
            external: cx.create_signal(None),
            rules: cx.create_signal(Rc::new(rules)),
            is_private: false,
        };
        // Also for a field that chips fill in, and with its error, if one was shown.
        if is_number {
            cx.restores_number(field.value);
        } else {
            cx.restores(field.value);
        }
        cx.restores(field.showing);
        field
    }

    /// A field with no rules, for a value that only needs storing.
    #[must_use]
    #[track_caller]
    pub fn plain(cx: &UiContext<'_>, initial: impl Into<String>) -> Self {
        Self::new(cx, initial, Vec::new())
    }

    /// A field that starts empty, for a secret the user may see, such as a tax number. It is never saved with the
    /// screen, and no tool repeats it. A password, a code and the number of a card are secrets already:
    /// [`Self::mount_password`], [`Self::mount_for`].
    ///
    /// ```
    /// use scion_ui::prelude::*;
    /// let mut rt = Runtime::new();
    /// rt.build(|cx| {
    ///     let tax = Field::private(cx, vec![Rule::required("Your tax number")]);
    ///     cx.screen(|cx| {
    ///         tax.mount(cx, "Tax number", "", Theme::light());
    ///     });
    ///     tax.value.set("12/345/67890".into());
    /// });
    /// let saved = rt.snapshot_state(|_| None).to_bytes();
    /// assert!(!String::from_utf8_lossy(&saved).contains("12/345/67890"));
    /// ```
    #[must_use]
    #[track_caller]
    pub fn private(cx: &UiContext<'_>, rules: Vec<Rule>) -> Self {
        let field = Self::new(cx, "", rules);
        cx.never_restores(field.value);
        Self { is_private: true, ..field }
    }

    /// The first rule this field breaks, whether or not errors are being shown.
    #[must_use]
    pub fn problem(self) -> Option<String> {
        self.value.with(|value| {
            self.rules
                .with(|rules| rules.iter().find_map(|rule| rule.check(value)).map(str::to_string))
        })
    }

    /// Whether every rule passes. Does not show anything.
    #[must_use]
    pub fn is_valid(self) -> bool {
        self.external.with(Option::is_none) && self.problem().is_none()
    }

    /// The error to draw right now: nothing until the field has been left or the form submitted.
    #[must_use]
    pub fn error(self) -> Option<String> {
        self.external.get().or_else(|| self.showing.get().then(|| self.problem()).flatten())
    }

    /// Starts showing this field's error, if it has one. Called for you on blur and on submit.
    pub fn show_error(self) {
        self.showing.set_if_changed(true);
    }

    /// Puts an error on the field that no rule could know about, and shows it.
    pub fn set_error(self, message: impl Into<String>) {
        self.external.set(Some(message.into()));
        self.show_error();
    }

    /// Clears an error set by [`Self::set_error`].
    pub fn clear_error(self) {
        self.external.set(None);
    }

    /// The value as a number, read the way one writes it here ([`scion_core::region`]): `1.234,5` where the comma is the decimal
    /// sign.
    #[must_use]
    pub fn number(self) -> Option<f64> {
        self.value.with(|typed| scion_core::region::region().read_number(typed))
    }

    /// Puts the field back to `value` with its error hidden again.
    pub fn reset(self, value: impl Into<String>) {
        self.value.set(value.into());
        self.showing.set(false);
        self.external.set(None);
    }

    /// Mounts a labelled text input bound to this field, which shows its error once the user
    /// leaves it. Everything a plain field needs is in this one call.
    pub fn mount<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        label: impl Into<String>,
        placeholder: impl Into<String>,
        theme: Theme,
    ) -> NodeBuilder<'a> {
        let email = self.rules.with(|rules| rules.iter().any(|rule| matches!(rule, Rule::Email(_))));
        self.mount_with(cx, label, placeholder, theme, email.then_some(TextContent::Email))
    }

    /// [`Self::mount`] for a field that asks for `content`, so that the system can offer to fill it in.
    /// The characters of a password are hidden.
    pub fn mount_for<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        content: TextContent,
        label: impl Into<String>,
        placeholder: impl Into<String>,
        theme: Theme,
    ) -> NodeBuilder<'a> {
        self.mount_with(cx, label, placeholder, theme, Some(content))
    }

    /// [`Self::mount`] with the characters hidden, for a password or a PIN.
    pub fn mount_password<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        label: impl Into<String>,
        placeholder: impl Into<String>,
        theme: Theme,
    ) -> NodeBuilder<'a> {
        self.mount_with(cx, label, placeholder, theme, Some(TextContent::Password))
    }

    fn mount_with<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        label: impl Into<String>,
        placeholder: impl Into<String>,
        theme: Theme,
        content: Option<TextContent>,
    ) -> NodeBuilder<'a> {
        let label = label.into();
        let placeholder = placeholder.into();
        let name = label.clone();
        FormField::new(label, theme).mount(
            cx,
            move || self.error(),
            move |cx| {
                // The field itself carries the name and the focus callback: the label above it is
                // a separate node, and a stack around a control is never focused, so neither
                // belongs on a wrapper. Checked when the user leaves the field, not on every
                // keystroke: a half-typed address is not yet a mistake.
                let blur = Box::new(move || self.show_error());
                let input = match content {
                    Some(content @ (TextContent::Password | TextContent::NewPassword)) => {
                        secure_input_control(cx, name, placeholder, self.value, theme, content, Some(blur))
                    }
                    _ => text_input_control(cx, name, placeholder, self.value, theme, content, Some(blur)),
                }
                .width(Dimension::Percent(100.0));
                if self.is_private {
                    input.private();
                }
            },
        )
    }
}

/// The fields of one form, so a screen can ask one question: may this be submitted?
#[derive(Clone, Copy, Debug)]
pub struct Form {
    fields: Signal<Rc<Vec<Field>>>,
}

impl Form {
    /// A form over `fields`, in the order their errors should be reported.
    #[must_use]
    pub fn new(cx: &UiContext<'_>, fields: Vec<Field>) -> Self {
        Self {
            fields: cx.create_signal(Rc::new(fields)),
        }
    }

    /// Whether every field passes. Reading this in a `reactive` closure is what greys out a submit
    /// button while the form is incomplete.
    #[must_use]
    pub fn is_valid(self) -> bool {
        self.fields.with(|fields| fields.iter().all(|field| field.is_valid()))
    }

    /// Shows every field's error and says whether the form may be submitted. The one call a submit
    /// button makes.
    pub fn submit(self) -> bool {
        self.fields.with(|fields| {
            for field in fields.iter() {
                field.show_error();
            }
            fields.iter().all(|field| field.is_valid())
        })
    }

    /// The first field with a problem, to scroll to or focus.
    #[must_use]
    pub fn first_problem(self) -> Option<(Field, String)> {
        self.fields
            .with(|fields| fields.iter().find_map(|f| f.error().or_else(|| f.problem()).map(|e| (*f, e))))
    }

    /// Hides every error again, for a form being reopened.
    pub fn reset_errors(self) {
        self.fields.with(|fields| {
            for field in fields.iter() {
                field.showing.set(false);
                field.external.set(None);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scion_core::{Runtime, Viewport};

    fn runtime() -> Runtime {
        Runtime::with_viewport(Viewport::default())
    }

    #[test]
    fn a_rule_passes_an_empty_optional_field_and_catches_a_filled_wrong_one() {
        let email = Rule::email("not an email");
        assert_eq!(email.check(""), None, "an optional field is not wrong for being empty");
        assert_eq!(email.check("  "), None);
        assert_eq!(email.check("ada@example.com"), None);
        assert_eq!(email.check("ada@example"), Some("not an email"));
        assert_eq!(email.check("ada example.com"), Some("not an email"));
        assert_eq!(email.check("@example.com"), Some("not an email"));
        assert_eq!(Rule::required("needed").check("   "), Some("needed"));
        assert_eq!(Rule::min(0.01, "too small").check("0"), Some("too small"));
        assert_eq!(Rule::min(0.01, "too small").check("1.5"), None);
        assert_eq!(Rule::number("nan").check("12,30"), Some("nan"));
        scion_core::region::set_region(scion_core::region::Region { decimal: ',', grouping: Some('.'), ..Default::default() });
        assert_eq!(Rule::number("nan").check("1.012,30"), None, "where the comma is the decimal sign");
        assert_eq!(Rule::max(13.0, "too much").check("12,30"), None);
        assert_eq!(Rule::max(13.0, "too much").check("1.230"), Some("too much"));
        scion_core::region::set_region(scion_core::region::Region::default());
        assert_eq!(Rule::max_len(3, "long").check("abcd"), Some("long"));
        assert_eq!(Rule::max_len(3, "long").check("ábc"), None, "characters, not bytes");
        assert_eq!(Rule::custom(|v| v.starts_with('x'), "no x").check("yes"), Some("no x"));
    }

    #[test]
    fn a_field_stays_quiet_until_it_is_left_and_then_says_what_is_wrong() {
        let mut rt = runtime();
        rt.build(|cx| {
            let field = Field::new(cx, "", vec![Rule::required("Enter a name")]);
            assert_eq!(field.error(), None, "a form does not open red");
            assert!(!field.is_valid());
            field.show_error();
            assert_eq!(field.error().as_deref(), Some("Enter a name"));
            field.value.set("Ada".to_string());
            assert_eq!(field.error(), None, "the error goes as soon as it is fixed");
            assert!(field.is_valid());
            field.reset("");
            assert_eq!(field.error(), None, "a reopened form is quiet again");
        });
    }

    #[test]
    fn an_error_the_rules_could_not_know_outranks_them_until_it_is_cleared() {
        let mut rt = runtime();
        rt.build(|cx| {
            let field = Field::new(cx, "Groceries", vec![Rule::required("Needed")]);
            assert!(field.is_valid());
            field.set_error("A budget for Groceries already exists");
            assert!(!field.is_valid());
            assert_eq!(field.error().as_deref(), Some("A budget for Groceries already exists"));
            field.clear_error();
            assert!(field.is_valid());
        });
    }

    #[test]
    fn a_form_blocks_submission_shows_every_error_and_names_the_first() {
        let mut rt = runtime();
        rt.build(|cx| {
            let name = Field::new(cx, "", vec![Rule::required("Enter a name")]);
            let amount = Field::new(cx, "abc", vec![Rule::number("Enter a number")]);
            let note = Field::plain(cx, "");
            let form = Form::new(cx, vec![name, amount, note]);

            assert!(!form.is_valid());
            assert!(!form.submit(), "a broken form does not submit");
            assert_eq!(name.error().as_deref(), Some("Enter a name"), "submit shows every error at once");
            assert_eq!(amount.error().as_deref(), Some("Enter a number"));
            assert_eq!(form.first_problem().map(|(_, e)| e).as_deref(), Some("Enter a name"));

            name.value.set("Rent".to_string());
            amount.value.set("1200".to_string());
            assert!(form.submit());
            assert_eq!(amount.number(), Some(1200.0));
            form.reset_errors();
            assert_eq!(name.error(), None);
        });
    }

    #[test]
    fn a_confirmation_field_follows_the_one_it_confirms() {
        let mut rt = runtime();
        rt.build(|cx| {
            let pin = Field::new(cx, "1234", vec![Rule::min_len(4, "Four digits")]);
            let again = Field::new(cx, "12", vec![Rule::same_as(pin.value, "The two do not match")]);
            again.show_error();
            assert_eq!(again.error().as_deref(), Some("The two do not match"));
            again.value.set("1234".to_string());
            assert!(again.is_valid());
            pin.value.set("9999".to_string());
            assert!(!again.is_valid(), "changing the first field invalidates the confirmation");
        });
    }

    /// The system can only fill in a field that says what it is, and a password field says so also
    /// while its text is shown.
    #[test]
    fn the_fields_of_a_sign_in_say_what_they_are_for() {
        use scion_core::{Capitals, EventKind, EventPayload, Keyboard, TextEntry, WidgetKind};
        let theme = Theme::default();
        let mut rt = runtime();
        rt.build(|cx| {
            cx.screen(|cx| {
                Field::new(cx, "", vec![Rule::email("Not an email")]).mount(cx, "Email", "", theme);
                Field::plain(cx, "").mount(cx, "Note", "", theme);
                Field::plain(cx, "").mount_password(cx, "Password", "", theme);
                Field::plain(cx, "").mount_for(cx, TextContent::NewPassword, "New", "", theme);
                let code = cx.create_signal(String::new());
                crate::controls::otp_pin_input(cx, code, 6, theme);
            });
        });
        let read = |rt: &Runtime| -> Vec<(TextEntry, bool)> {
            let mut fields: Vec<_> = rt.nodes().filter(|(_, node)| node.kind == WidgetKind::TextInput).collect();
            fields.sort_by_key(|(id, _)| *id);
            fields
                .into_iter()
                .map(|(_, node)| {
                    let family = node.text_style.font_family.as_deref();
                    (TextEntry::parse(family), family.is_some_and(|family| family.contains("secure")))
                })
                .collect()
        };
        rt.flush_mutations();
        let entry = |keyboard, content| TextEntry {
            keyboard,
            content: Some(content),
            capitals: Capitals::Never,
            corrects: false,
        };
        let mut expected = vec![
            (entry(Keyboard::Email, TextContent::Email), false),
            (TextEntry::default(), false),
            (entry(Keyboard::Text, TextContent::Password), true),
            (entry(Keyboard::Text, TextContent::NewPassword), true),
            (entry(Keyboard::Number, TextContent::OneTimeCode), false),
        ];
        assert_eq!(read(&rt), expected);

        let eyes: Vec<_> = rt
            .nodes()
            .filter(|(_, node)| node.a11y_label.as_deref() == Some("Toggle password visibility"))
            .map(|(_, node)| node.event_handlers[&EventKind::Tap])
            .collect();
        assert_eq!(eyes.len(), 2);
        for eye in eyes {
            rt.dispatch_event(eye, EventPayload::Click);
        }
        rt.flush_mutations();
        (expected[2].1, expected[3].1) = (false, false);
        assert_eq!(read(&rt), expected, "shown, and still a password");
    }
}
