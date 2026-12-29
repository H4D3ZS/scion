//! Validated development operations: a screen described as a plan of named operations, rendered to
//! the Rust that Scion's verified recipes use.
//!
//! A local model (and a person in a hurry) fails at Scion code in a few repeatable ways: it invents
//! names, gets an arity wrong, dereferences a `Signal<T>` value, or borrows `cx` inside a closure.
//! Here the caller chooses operations and literals; the Rust comes from shapes copied from
//! compiled reference screens. The plan is plain JSON; the output is plain Rust that the project
//! owns from then on. No runtime, no second language: expressions inside a plan are Rust.
//!
//! `scion compose --example counter` prints a plan; `scion compose --plan p.json` prints the screen.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::workspace::Workspace;

const USAGE: &str = "usage: scion compose --plan <plan.json | -> [--out <path> [--diff] [--force]] [--root <dir>] [--json]
       scion compose --example <name> [--v2] [--json] a verified plan: counter, signup_form, validated_form, search_filter, responsive_cards, score
       scion compose --schema [--v2]                  the plan format; --json-schema for constrained generation (version 2)
The screen is printed, or written to --out (a .rs file under crates/ of --root). A file this command did
not write, or that was edited since, is kept unless --force; --diff shows what would change and writes nothing.
With --json, defects come back as coded problems (code, at, field, expected, alternatives, fix).";

/// Plan format version this build reads.
pub const SCHEMA_VERSION: u64 = 1;

/// Types a plan may give its state.
pub(crate) const STATE_TYPES: &[&str] = &[
    "i32",
    "i64",
    "u8",
    "u16",
    "u32",
    "u64",
    "usize",
    "f32",
    "f64",
    "bool",
    "String",
    "Option<String>",
    "Option<usize>",
    "Vec<String>",
];

pub(crate) const VARIANTS: &[&str] = &["Primary", "Secondary", "Ghost", "Destructive"];
pub(crate) const STYLES: &[&str] = &["title", "headline", "body", "caption"];
pub(crate) const HAPTICS: &[&str] = &["Light", "Medium", "Heavy", "Rigid", "Soft"];
pub(crate) const GAPS: &[&str] = &["s", "m", "l"];

/// Names a plan may not use for its own things.
const RESERVED: &[&str] = &[
    "cx", "theme", "patch", "n", "i", "item", "no_error", "rows", "as", "break", "const", "continue", "crate", "else", "enum", "extern",
    "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return",
    "self", "Self", "static", "struct", "super", "trait", "true", "type", "unsafe", "use", "where", "while", "async",
    "await", "dyn", "try", "gen", "yield", "abstract", "become", "box", "do", "final", "macro", "override", "priv",
    "typeof", "unsized", "virtual",
];

/// Types a `reactive_text` can show with `{}`: everything `Display`.
const DISPLAY_TYPES: &[&str] = &["i32", "i64", "u8", "u16", "u32", "u64", "usize", "f32", "f64", "bool", "String"];

/// Types a derived may declare.
const DERIVED_TYPES: &[&str] =
    &["i32", "i64", "u8", "u16", "u32", "u64", "usize", "f32", "f64", "bool", "String", "Option<String>", "Option<usize>", "Option<f64>", "Vec<String>", "Vec<&str>"];

/// Most rows `derived_rows` renders; a longer list wants a lazy list.
pub(crate) const MAX_ROWS: usize = 200;

/// A screen as a list of operations.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    /// Always [`SCHEMA_VERSION`].
    pub schema_version: u64,
    /// The screen itself.
    pub screen: Screen,
    /// `const NAME: TYPE = VALUE;` items, for data the screen shows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub constants: Vec<Constant>,
    /// Signals created before the tree, so every closure can capture them by copy.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub state: Vec<State>,
    /// Values computed from state, re-evaluated when what they read changes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub derived: Vec<Derived>,
    /// The nodes of the screen, in order.
    pub children: Vec<Node>,
    /// Space between the children: `s`, `m` (default) or `l`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gap: Option<String>,
}

/// The function the plan renders.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Screen {
    /// Function name without `_screen`; the scaffold's Home tab is `home`.
    #[serde(default = "default_screen_name")]
    pub name: String,
    /// Title of the app bar.
    pub title: String,
    /// Doc comment, one line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
    /// Whether an app bar with the title is the first child (default true).
    #[serde(default = "default_true")]
    pub app_bar: bool,
}

fn default_screen_name() -> String {
    "home".to_string()
}

const fn default_true() -> bool {
    true
}

/// A `const`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Constant {
    /// `SCREAMING_CASE`.
    pub name: String,
    /// Rust type, for example `[&str; 6]`.
    #[serde(rename = "type")]
    pub type_: String,
    /// Rust expression.
    pub value: String,
}

/// A signal.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct State {
    /// `snake_case`.
    pub name: String,
    /// One of the supported types.
    #[serde(rename = "type")]
    pub type_: String,
    /// Rust expression of that type.
    pub initial: String,
}

/// A derived signal.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Derived {
    /// `snake_case`.
    pub name: String,
    /// Rust expression; reads state with `.get()` or `.with(..)`.
    pub expr: String,
    /// The expression's type, when known: one of the state types or `Vec<&str>`. With it, the
    /// derived is checked where it is read like a state is; without it the compiler decides.
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub type_: Option<String>,
}

/// One rule on a [`Node::Field`]. Each carries the message shown when it fails.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "rule", rename_all = "snake_case", deny_unknown_fields)]
pub enum FieldRule {
    /// Not empty once trimmed.
    Required {
        /// Message.
        message: String,
    },
    /// At least `len` characters.
    MinLen {
        /// Length.
        len: usize,
        /// Message.
        message: String,
    },
    /// At most `len` characters.
    MaxLen {
        /// Length.
        len: usize,
        /// Message.
        message: String,
    },
    /// Looks like an email address.
    Email {
        /// Message.
        message: String,
    },
    /// Parses as a number.
    Number {
        /// Message.
        message: String,
    },
    /// Equal to another field on this screen, for a confirmation.
    SameAs {
        /// The other field's `name`.
        field: String,
        /// Message.
        message: String,
    },
}

impl FieldRule {
    /// The `Rule::…` call this becomes.
    fn rust(&self) -> String {
        match self {
            Self::Required { message } => format!("Rule::required({})", quote(message)),
            Self::MinLen { len, message } => format!("Rule::min_len({len}, {})", quote(message)),
            Self::MaxLen { len, message } => format!("Rule::max_len({len}, {})", quote(message)),
            Self::Email { message } => format!("Rule::email({})", quote(message)),
            Self::Number { message } => format!("Rule::number({})", quote(message)),
            Self::SameAs { field, message } => {
                format!("Rule::same_as({field}.value, {})", quote(message))
            }
        }
    }

    /// The message it shows, for the checks that a message is worth reading.
    const fn message(&self) -> &String {
        match self {
            Self::Required { message }
            | Self::MinLen { message, .. }
            | Self::MaxLen { message, .. }
            | Self::Email { message }
            | Self::Number { message }
            | Self::SameAs { message, .. } => message,
        }
    }
}

/// One node. `kind` chooses the operation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Node {
    /// Static text.
    Text {
        /// The text. In a grid item, `$item` and `$n` are substituted.
        text: String,
        /// `title`, `headline`, `body` (default) or `caption`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        style: Option<String>,
        /// Test id.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        test_id: Option<String>,
    },
    /// Text that follows state: `format` with one `{}` per name in `reads`, or a Rust `expr`.
    ReactiveText {
        /// Format string.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        format: Option<String>,
        /// State or derived names, one per `{}`.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        reads: Vec<String>,
        /// Rust expression of type `String` instead of `format`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expr: Option<String>,
        /// Text style.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        style: Option<String>,
        /// Test id.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        test_id: Option<String>,
    },
    /// A native button.
    Button {
        /// Label.
        label: String,
        /// `Primary` (default), `Secondary`, `Ghost` or `Destructive`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        variant: Option<String>,
        /// Test id.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        test_id: Option<String>,
        /// What a tap does.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        on_tap: Vec<Action>,
    },
    /// A single-line input bound two ways to a `String` state.
    TextInput {
        /// The state.
        state: String,
        /// Placeholder.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        placeholder: Option<String>,
        /// Accessibility label (default: the placeholder or the state name).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        /// Test id.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        test_id: Option<String>,
    },
    /// A labelled field with an optional error line, around one control.
    FormField {
        /// Label.
        label: String,
        /// A derived of type `Option<String>`; `None` for a field that never errs.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
        /// The control inside.
        control: Box<Node>,
    },
    /// A text field that checks itself: its value, its rules and its error line are one thing,
    /// and the form it belongs to decides whether a submit may go through.
    Field {
        /// The name the generated `Field` is bound to, and how an action refers to it.
        name: String,
        /// Label above the control.
        label: String,
        /// Placeholder inside it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        placeholder: Option<String>,
        /// Hides what is typed, for a password or a PIN.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        password: bool,
        /// What makes the value wrong, checked in order; the first that fails is shown.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        rules: Vec<FieldRule>,
        /// Test id.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        test_id: Option<String>,
    },
    /// A switch bound to a `bool` state.
    Toggle {
        /// Label.
        label: String,
        /// The state.
        state: String,
        /// Test id.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        test_id: Option<String>,
    },
    /// A stepper bound to a `u8` state.
    Stepper {
        /// The state.
        state: String,
        /// Lowest value.
        min: u8,
        /// Highest value.
        max: u8,
    },
    /// An elevated card.
    Card {
        /// Test id.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        test_id: Option<String>,
        /// Children.
        children: Vec<Node>,
    },
    /// A vertical stack.
    Column {
        /// Gap.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        gap: Option<String>,
        /// Test id.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        test_id: Option<String>,
        /// Children.
        children: Vec<Node>,
    },
    /// A horizontal stack.
    Row {
        /// Gap.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        gap: Option<String>,
        /// Test id.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        test_id: Option<String>,
        /// Children.
        children: Vec<Node>,
    },
    /// Flexible empty space.
    Spacer,
    /// A grid over a constant array: `columns` per breakpoint, or `min_item_width` for auto-fit.
    Grid {
        /// Equal column counts for compact, medium and expanded widths.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        columns: Option<[usize; 3]>,
        /// Auto-fit: as many columns of at least this width as fit.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min_item_width: Option<f32>,
        /// Name of a constant array.
        items: String,
        /// Rendered once per element; `$item` is the element, `$n` its 1-based position.
        item: Box<Node>,
    },
    /// A child shown only while a Rust `bool` expression over state holds.
    ShowWhen {
        /// Expression.
        expr: String,
        /// The child.
        child: Box<Node>,
    },
    /// `count` text rows showing the elements of a list (a derived `Vec<&str>` or `Vec<String>`, or a
    /// `Vec<String>` state), hidden past its length.
    DerivedRows {
        /// The list.
        derived: String,
        /// Rows rendered.
        count: usize,
        /// Text style.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        style: Option<String>,
    },
}

/// What an event does. Reads inside an action use `get_untracked()`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    /// `state.set(value)`.
    Set {
        /// The state.
        state: String,
        /// Rust expression.
        value: String,
    },
    /// `state.update(|n| with)`: `n` is `&mut T`.
    Update {
        /// The state.
        state: String,
        /// Rust statement over `n`, for example `*n += 1`.
        with: String,
    },
    /// Runs `then` when a Rust `bool` expression holds.
    If {
        /// Expression.
        cond: String,
        /// Actions.
        then: Vec<Action>,
        /// Actions when it does not hold.
        #[serde(rename = "else", default, skip_serializing_if = "Vec::is_empty")]
        otherwise: Vec<Action>,
    },
    /// Plays an impact haptic (`scion add haptics`).
    Haptic {
        /// `Light`, `Medium`, `Heavy`, `Rigid` or `Soft`.
        style: String,
    },
    /// Statements the typed operations of version 2 became. Not part of the plan format.
    #[serde(skip)]
    Code {
        /// The statements, one per line, without the last `;`.
        rust: String,
    },
}

/// The rendered screen and what the caller should know.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Composed {
    /// Rust source of the whole file.
    pub rust: String,
    /// Not defects.
    pub warnings: Vec<String>,
    /// Where a version 2 plan holds custom Rust. Scion has not checked what it does: compile and test it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub custom: Vec<String>,
    /// Where it was written, if anywhere.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub written: Option<String>,
    /// What writing did or would do.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub write: Option<WritePlan>,
}

/// One defect of a plan, in a shape a caller can act on without reading documentation.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Problem {
    /// Stable code, `P1xx` structure, `P2xx` names and types, `P3xx` nodes, `P4xx` actions, `P5xx` expressions.
    pub code: &'static str,
    /// Where in the plan, e.g. `children[1].on_tap[0]`; empty for the plan itself.
    pub at: String,
    /// The node kind or action involved, when there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// The field concerned, when there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<&'static str>,
    /// What the field should hold.
    pub expected: String,
    /// Values that would be accepted, when the set is small.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub alternatives: Vec<String>,
    /// The smallest change that removes the defect.
    pub fix: String,
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.code)?;
        if !self.at.is_empty() {
            write!(f, " {}", self.at)?;
        }
        if let Some(field) = self.field {
            write!(f, " `{field}`")?;
        }
        write!(f, ": expected {}; {}", self.expected, self.fix)?;
        if !self.alternatives.is_empty() {
            write!(f, " (one of: {})", self.alternatives.join(", "))?;
        }
        Ok(())
    }
}

/// The problems of one plan.
pub type Problems = Vec<Problem>;

pub(crate) struct Report<'a> {
    pub(crate) problems: Problems,
    pub(crate) at: String,
    pub(crate) kind: Option<&'a str>,
}

impl Report<'_> {
    pub(crate) fn push(&mut self, code: &'static str, field: Option<&'static str>, expected: impl Into<String>, fix: impl Into<String>) -> &mut Problem {
        self.problems.push(Problem {
            code,
            at: self.at.clone(),
            kind: self.kind.map(str::to_string),
            field,
            expected: expected.into(),
            alternatives: Vec::new(),
            fix: fix.into(),
        });
        self.problems.last_mut().unwrap_or_else(|| unreachable!())
    }

    pub(crate) fn one_of(&mut self, code: &'static str, field: &'static str, got: &str, allowed: &[&str]) {
        let p = self.push(code, Some(field), format!("one of the listed values, not `{got}`"), format!("set `{field}` to one of them"));
        p.alternatives = allowed.iter().map(|a| (*a).to_string()).collect();
    }
}

/// Checks a plan. Empty when it can be rendered.
#[must_use]
pub fn validate(plan: &Plan) -> Problems {
    check(plan, false)
}

/// Checks a plan whose expressions Scion generated, so the habits of handwritten ones are not looked for.
pub(crate) fn validate_typed(plan: &Plan) -> Problems {
    check(plan, true)
}

fn check(plan: &Plan, typed: bool) -> Problems {
    let mut r = Report { problems: Vec::new(), at: String::new(), kind: None };
    if plan.schema_version != SCHEMA_VERSION {
        r.push("P100", Some("schema_version"), "1 (Rust expressions) or 2 (typed operations)", format!("set `schema_version` to {SCHEMA_VERSION}"));
    }
    if plan.screen.title.trim().is_empty() {
        r.push("P101", Some("screen.title"), "a non-empty title", "give the screen a title; it is the app bar text");
    }
    if !is_snake(&plan.screen.name) {
        r.push("P102", Some("screen.name"), format!("snake_case, not `{}`", plan.screen.name), "use lower-case letters, digits and `_`; `home` is the scaffold's screen");
    }
    if let Some(gap) = &plan.gap
        && !GAPS.contains(&gap.as_str())
    {
        r.one_of("P103", "gap", gap, GAPS);
    }
    if plan.screen.doc.as_deref().is_some_and(|d| d.contains('\n')) {
        r.push("P105", Some("screen.doc"), "one line; it becomes a `///` comment", "keep the doc on one line");
    }
    // Only a grid binds `item`, and generated code never reuses it elsewhere.
    let item_free = typed && !plan.children.iter().any(has_grid);
    let mut names: BTreeSet<String> = BTreeSet::new();
    let mut name = |r: &mut Report<'_>, what: &'static str, n: &str, ok: bool, want: &str| {
        if !ok {
            r.push("P200", Some(what), format!("{want}, not `{n}`"), format!("rename the {what}"));
        } else if RESERVED.contains(&n) && !(item_free && n == "item") {
            r.push("P201", Some(what), format!("a name that is not reserved; `{n}` is used by the generated code or by Rust"), format!("rename the {what}"));
        } else if prelude_names().contains(n) {
            r.push("P206", Some(what), format!("a name that is not a Scion prelude item; `{n}` would shadow `scion::prelude::{n}` in the generated code"), format!("rename the {what}, e.g. `{n}_value`"));
        }
        if !names.insert(n.to_string()) {
            r.push("P202", Some(what), format!("a name defined once; `{n}` is defined twice"), "rename one of them");
        }
    };
    for c in &plan.constants {
        r.at = format!("constants[{}]", c.name);
        name(&mut r, "constant", &c.name, is_screaming(&c.name), "SCREAMING_CASE");
        if c.type_.trim().is_empty() || c.value.trim().is_empty() {
            r.push("P203", Some("type"), "a Rust type and a Rust value, e.g. `[&str; 3]` and `[\"A\", \"B\", \"C\"]`", "give the constant both");
        } else if !typed && (c.type_.contains(';') && !c.type_.trim_start().starts_with('[') || c.value.contains(';') || c.value.contains('{') && c.type_.trim_start().starts_with('[')) {
            r.push("P207", Some("value"), "one expression; a constant is `const NAME: TYPE = VALUE;` and the value holds no `;` or block", "write the value as one expression");
        }
    }
    for s in &plan.state {
        r.at = format!("state[{}]", s.name);
        name(&mut r, "state", &s.name, is_snake(&s.name), "snake_case");
        if !STATE_TYPES.contains(&s.type_.as_str()) {
            r.one_of("P204", "type", &s.type_, STATE_TYPES);
        }
        if s.initial.trim().is_empty() {
            r.push("P205", Some("initial"), "a Rust expression of the state's type, e.g. `0`, `String::new()`, `false`", "give the state an initial value");
        }
    }
    for d in &plan.derived {
        r.at = format!("derived[{}]", d.name);
        name(&mut r, "derived", &d.name, is_snake(&d.name), "snake_case");
        if let Some(t) = &d.type_
            && !DERIVED_TYPES.contains(&t.as_str())
        {
            r.one_of("P208", "type", t, DERIVED_TYPES);
        }
        if !typed {
            check_expr(&mut r, "expr", &d.expr, false);
        }
    }
    r.at.clear();
    if plan.children.is_empty() {
        r.push("P104", Some("children"), "at least one node", "add the screen's nodes");
    }
    let mut ids = BTreeSet::new();
    let fields: BTreeSet<String> =
        collect_fields(&plan.children).into_iter().map(|(name, _)| name).collect();
    let scope = Scope { plan, in_grid: false, typed, fields };
    for (i, node) in plan.children.iter().enumerate() {
        check_node(&format!("children[{i}]"), node, &scope, &mut ids, &mut r.problems);
    }
    r.problems
}

struct Scope<'a> {
    plan: &'a Plan,
    in_grid: bool,
    /// The expressions are generated.
    typed: bool,
    /// Every validated field on the screen, so a `same_as` rule can be checked against them.
    fields: BTreeSet<String>,
}

/// Whether `name` is a plain snake_case Rust identifier, which is what a field is bound to.
fn is_ident(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

impl Scope<'_> {
    fn expr(&self, r: &mut Report<'_>, field: &'static str, expr: &str, in_action: bool) {
        if !self.typed {
            check_expr(r, field, expr, in_action);
        }
    }

    fn state(&self, name: &str) -> Option<&State> {
        self.plan.state.iter().find(|s| s.name == name)
    }

    fn signal(&self, name: &str) -> bool {
        self.state(name).is_some() || self.plan.derived.iter().any(|d| d.name == name)
    }

    fn derived(&self, name: &str) -> Option<&Derived> {
        self.plan.derived.iter().find(|d| d.name == name)
    }

    /// The type of a state, or of a derived that declares one.
    fn type_of(&self, name: &str) -> Option<&str> {
        self.state(name).map(|s| s.type_.as_str()).or_else(|| self.derived(name).and_then(|d| d.type_.as_deref()))
    }

    fn state_names(&self) -> Vec<String> {
        self.plan.state.iter().map(|s| format!("{} ({})", s.name, s.type_)).collect()
    }

    fn derived_names(&self) -> Vec<String> {
        self.plan.derived.iter().map(|d| d.name.clone()).collect()
    }
}

/// The node kinds a plan may use.
pub const KINDS: &[&str] = &[
    "text", "reactive_text", "button", "text_input", "form_field", "field", "toggle", "stepper", "card", "column", "row", "spacer",
    "grid", "show_when", "derived_rows",
];

fn kind_of(node: &Node) -> &'static str {
    match node {
        Node::Text { .. } => "text",
        Node::ReactiveText { .. } => "reactive_text",
        Node::Button { .. } => "button",
        Node::TextInput { .. } => "text_input",
        Node::FormField { .. } => "form_field",
        Node::Field { .. } => "field",
        Node::Toggle { .. } => "toggle",
        Node::Stepper { .. } => "stepper",
        Node::Card { .. } => "card",
        Node::Column { .. } => "column",
        Node::Row { .. } => "row",
        Node::Spacer => "spacer",
        Node::Grid { .. } => "grid",
        Node::ShowWhen { .. } => "show_when",
        Node::DerivedRows { .. } => "derived_rows",
    }
}

fn check_node(at: &str, node: &Node, scope: &Scope<'_>, ids: &mut BTreeSet<String>, problems: &mut Problems) {
    let mut r = Report { problems: std::mem::take(problems), at: at.to_string(), kind: Some(kind_of(node)) };
    let state_of = |r: &mut Report<'_>, state: &str, want: &str, scope: &Scope<'_>| match scope.state(state) {
        None => {
            let p = r.push("P300", Some("state"), format!("the name of a state; `{state}` is not defined"), "add it to `state`, or name an existing one");
            p.alternatives = scope.state_names();
        }
        Some(s) if s.type_ != want => {
            let p = r.push("P301", Some("state"), format!("a `{want}` state; `{state}` is `{}`", s.type_), format!("change the state's type to `{want}`, or bind another state"));
            p.alternatives = scope.plan.state.iter().filter(|s| s.type_ == want).map(|s| s.name.clone()).collect();
        }
        Some(_) => {}
    };
    let mut id = |r: &mut Report<'_>, test_id: &Option<String>| {
        if let Some(id) = test_id {
            if id.trim().is_empty() {
                r.push("P302", Some("test_id"), "a non-empty id", "remove `test_id` or give it the id the requirements name");
                return;
            }
            // In a grid the id is rendered once per element, so it must vary with the element.
            if scope.in_grid && placeholders(id).is_empty() {
                r.push("P322", Some("test_id"), format!("an id with `$n` or `$item`; `{id}` would repeat on every element"), "write e.g. `card-$n`");
            }
            if !scope.in_grid {
                text_ok(r, "test_id", id, false);
            }
            if !ids.insert(id.clone()) {
                r.push("P303", Some("test_id"), format!("an id used once; `{id}` is used twice"), "keep the id on one node");
            }
        }
    };
    let style_ok = |r: &mut Report<'_>, style: &Option<String>| {
        if let Some(s) = style
            && !STYLES.contains(&s.as_str())
        {
            r.one_of("P304", "style", s, STYLES);
        }
    };
    match node {
        Node::Text { text, style, test_id } => {
            id(&mut r, test_id);
            style_ok(&mut r, style);
            text_ok(&mut r, "text", text, scope.in_grid);
        }
        Node::ReactiveText { format, reads, expr, style, test_id } => {
            id(&mut r, test_id);
            style_ok(&mut r, style);
            match (format, expr) {
                (Some(f), None) => {
                    if !placeholders(f).is_empty() {
                        r.push("P305", Some("format"), "a format string; `$item` and `$n` are not substituted in `format`", "use a `text` node for the element, or `expr`");
                    }
                    match format_holes(f) {
                        Err(bad) => {
                            r.push("P320", Some("format"), format!("only `{{}}` holes; `{bad}` is not one (write `{{{{` and `}}}}` for literal braces)"), "replace it with `{}` and add the name to `reads`, or escape it");
                        }
                        Ok(holes) if holes != reads.len() => {
                            r.push("P306", Some("reads"), format!("one name per `{{}}`: `format` has {holes}, `reads` has {}", reads.len()), "list the state or derived name for each `{}`");
                        }
                        Ok(_) => {}
                    }
                    for name in reads {
                        if !scope.signal(name) {
                            let p = r.push("P307", Some("reads"), format!("a state or derived name; `{name}` is not defined"), "add it to `state` or `derived`, or use an existing name");
                            p.alternatives = scope.state_names().into_iter().chain(scope.derived_names()).collect();
                        } else if let Some(t) = scope.type_of(name)
                            && !DISPLAY_TYPES.contains(&t)
                        {
                            let p = r.push("P321", Some("reads"), format!("a name of a displayable type ({}); `{name}` is `{t}`", DISPLAY_TYPES.join(", ")), "use `expr` and convert it, e.g. `name.with(|v| v.clone().unwrap_or_default())`");
                            p.alternatives = scope.plan.state.iter().filter(|s| DISPLAY_TYPES.contains(&s.type_.as_str())).map(|s| s.name.clone()).collect();
                        }
                    }
                }
                (None, Some(e)) => scope.expr(&mut r, "expr", e, false),
                _ => {
                    r.push("P308", Some("format"), "exactly one of `format` (with `reads`) or `expr`", "keep one of them");
                }
            }
        }
        Node::Button { label, variant, test_id, on_tap } => {
            id(&mut r, test_id);
            if label.trim().is_empty() {
                r.push("P309", Some("label"), "a non-empty label", "give the button its visible text");
            }
            text_ok(&mut r, "label", label, scope.in_grid);
            if let Some(v) = variant
                && !VARIANTS.contains(&v.as_str())
            {
                r.one_of("P310", "variant", v, VARIANTS);
            }
            for (i, action) in on_tap.iter().enumerate() {
                check_action(&format!("{at}.on_tap[{i}]"), action, scope, &mut r.problems);
            }
        }
        Node::TextInput { state, placeholder, label, test_id } => {
            id(&mut r, test_id);
            state_of(&mut r, state, "String", scope);
            for (field, value) in [("placeholder", placeholder), ("label", label)] {
                if let Some(v) = value {
                    text_ok(&mut r, field, v, scope.in_grid);
                }
            }
        }
        Node::FormField { label, error, control } => {
            if label.trim().is_empty() {
                r.push("P309", Some("label"), "a non-empty label", "give the field its label");
            }
            text_ok(&mut r, "label", label, scope.in_grid);
            if let Some(e) = error {
                match scope.derived(e) {
                    None => {
                        let p = r.push("P311", Some("error"), format!("the name of a derived of type `Option<String>`; `{e}` is not a derived"), "add a derived whose `expr` gives `Option<String>`, or omit `error`");
                        p.alternatives = scope.derived_names();
                    }
                    Some(d) if d.type_.as_deref().is_some_and(|t| t != "Option<String>") => {
                        r.push("P311", Some("error"), format!("a derived of type `Option<String>`; `{e}` is `{}`", d.type_.as_deref().unwrap_or_default()), "make the derived give `Option<String>` (`Some(message)` while the field is wrong)");
                    }
                    Some(_) => {}
                }
            }
            check_node(&format!("{at}.control"), control, scope, ids, &mut r.problems);
        }
        Node::Field { name, label, placeholder, rules, test_id, .. } => {
            id(&mut r, test_id);
            if !is_ident(name) {
                r.push("P312", Some("name"), "a Rust identifier, which is what the field is bound to", "name it in snake_case, like `email`");
            }
            if scope.state(name).is_some() || scope.derived(name).is_some() {
                r.push("P313", Some("name"), format!("a name of its own; `{name}` is already a state or a derived"), "rename the field, or drop the state it shadows");
            }
            if label.trim().is_empty() {
                r.push("P309", Some("label"), "a non-empty label", "give the field its label");
            }
            text_ok(&mut r, "label", label, scope.in_grid);
            if let Some(p) = placeholder {
                text_ok(&mut r, "placeholder", p, scope.in_grid);
            }
            if rules.is_empty() {
                r.push("P314", Some("rules"), "at least one rule; a field with none cannot fail and does not need checking", "add a rule, or use a `text_input` inside a `form_field`");
            }
            for (i, rule) in rules.iter().enumerate() {
                if rule.message().trim().is_empty() {
                    r.push("P315", Some("rules"), format!("a message on rule {i}; it is what the person reads when the value is wrong"), "say what is wrong and what would be right");
                }
                if let FieldRule::SameAs { field, .. } = rule
                    && !scope.fields.contains(field)
                {
                    let p = r.push("P316", Some("rules"), format!("the name of another field; `{field}` is not one"), "name a field declared on this screen");
                    p.alternatives = scope.fields.iter().cloned().collect();
                }
            }
        }
        Node::Toggle { label, state, test_id } => {
            id(&mut r, test_id);
            if label.trim().is_empty() {
                r.push("P309", Some("label"), "a non-empty label", "give the switch its visible text");
            }
            text_ok(&mut r, "label", label, scope.in_grid);
            state_of(&mut r, state, "bool", scope);
        }
        Node::Stepper { state, min, max } => {
            state_of(&mut r, state, "u8", scope);
            if min >= max {
                r.push("P312", Some("min"), format!("`min` below `max`; got {min} and {max}"), "swap or widen them");
            }
        }
        Node::Card { test_id, children } | Node::Column { test_id, children, .. } | Node::Row { test_id, children, .. } => {
            id(&mut r, test_id);
            if let Node::Column { gap: Some(g), .. } | Node::Row { gap: Some(g), .. } = node
                && !GAPS.contains(&g.as_str())
            {
                r.one_of("P103", "gap", g, GAPS);
            }
            if children.is_empty() {
                r.push("P313", Some("children"), "at least one child node", "add the container's children, or remove the container");
            }
            for (i, child) in children.iter().enumerate() {
                check_node(&format!("{at}.children[{i}]"), child, scope, ids, &mut r.problems);
            }
        }
        Node::Spacer => {}
        Node::Grid { columns, min_item_width, items, item } => {
            match (columns, min_item_width) {
                (Some(c), None) if c.contains(&0) => {
                    r.push("P314", Some("columns"), "three column counts of at least 1, for compact, medium and expanded widths", "use e.g. [1, 2, 3]");
                }
                (None, Some(w)) if *w <= 0.0 => {
                    r.push("P315", Some("min_item_width"), "a positive width in points", "use e.g. 180");
                }
                (Some(_), None) | (None, Some(_)) => {}
                _ => {
                    r.push("P316", Some("columns"), "exactly one of `columns` or `min_item_width`", "keep one of them");
                }
            }
            let arrays: Vec<String> = scope.plan.constants.iter().filter(|c| is_str_array(&c.type_)).map(|c| c.name.clone()).collect();
            if !arrays.contains(items) {
                let p = r.push("P317", Some("items"), format!("the name of a constant `[&str; N]` array; `{items}` is not one"), "add a constant with type `[&str; N]`, e.g. `[&str; 6]`");
                p.alternatives = arrays;
            }
            let inner = Scope {
                plan: scope.plan,
                in_grid: true,
                typed: scope.typed,
                fields: scope.fields.clone(),
            };
            check_node(&format!("{at}.item"), item, &inner, ids, &mut r.problems);
        }
        Node::ShowWhen { expr, child } => {
            scope.expr(&mut r, "expr", expr, false);
            if matches!(**child, Node::DerivedRows { .. }) {
                r.push("P323", Some("child"), "a node that is one view; `derived_rows` is a loop of rows", "put the rows in a `column` and show that column");
            }
            check_node(&format!("{at}.child"), child, scope, ids, &mut r.problems);
        }
        Node::DerivedRows { derived, count, style } => {
            style_ok(&mut r, style);
            let list = match (scope.derived(derived), scope.state(derived)) {
                (Some(d), _) => d.type_.as_deref().is_none_or(|t| t == "Vec<&str>" || t == "Vec<String>"),
                (None, Some(s)) => s.type_ == "Vec<String>",
                (None, None) => false,
            };
            if !list {
                let p = r.push("P318", Some("derived"), format!("a derived (`Vec<&str>` or `Vec<String>`) or a `Vec<String>` state; `{derived}` is neither"), "name the list to show");
                p.alternatives = scope.derived_names().into_iter().chain(scope.plan.state.iter().filter(|s| s.type_ == "Vec<String>").map(|s| s.name.clone())).collect();
            }
            if *count == 0 || *count > MAX_ROWS {
                r.push("P319", Some("count"), format!("the number of rows to render, 1 to {MAX_ROWS}"), "set `count` to the most rows the list can have; for more, a lazy list");
            }
        }
    }
    *problems = r.problems;
}

fn check_action(at: &str, action: &Action, scope: &Scope<'_>, problems: &mut Problems) {
    let kind = match action {
        Action::Set { .. } => "set",
        Action::Update { .. } => "update",
        Action::If { .. } => "if",
        Action::Haptic { .. } => "haptic",
        Action::Code { .. } => "code",
    };
    let mut r = Report { problems: std::mem::take(problems), at: at.to_string(), kind: Some(kind) };
    let state = |r: &mut Report<'_>, name: &str| {
        if scope.state(name).is_none() {
            let why = if scope.signal(name) { "; a derived is computed and cannot be set" } else { "" };
            let p = r.push("P400", Some("state"), format!("the name of a state; `{name}` is not one{why}"), "name a state, or add one");
            p.alternatives = scope.state_names();
        }
    };
    match action {
        Action::Set { state: s, value } => {
            state(&mut r, s);
            scope.expr(&mut r, "value", value, true);
        }
        Action::Update { state: s, with } => {
            state(&mut r, s);
            scope.expr(&mut r, "with", with, true);
        }
        Action::If { cond, then, otherwise } => {
            scope.expr(&mut r, "cond", cond, true);
            if then.is_empty() {
                r.push("P401", Some("then"), "at least one action", "add the actions to run when `cond` holds");
            }
            for (i, a) in then.iter().enumerate() {
                check_action(&format!("{at}.then[{i}]"), a, scope, &mut r.problems);
            }
            for (i, a) in otherwise.iter().enumerate() {
                check_action(&format!("{at}.else[{i}]"), a, scope, &mut r.problems);
            }
        }
        Action::Haptic { style } => {
            if !HAPTICS.contains(&style.as_str()) {
                r.one_of("P402", "style", style, HAPTICS);
            }
        }
        Action::Code { .. } => {}
    }
    *problems = r.problems;
}

/// The mistakes an expression can carry that the compiler reports late or confusingly.
pub(crate) fn check_expr(r: &mut Report<'_>, field: &'static str, expr: &str, in_action: bool) {
    if expr.trim().is_empty() {
        r.push("P500", Some(field), "a Rust expression", "write the expression");
        return;
    }
    if has_word(expr, "cx") {
        r.push("P501", Some(field), "an expression over signals; it runs in a closure, where `cx` does not exist", "put what it needs in `state` or `derived` and read the signal (`name.get()`, `name.with(|v| ..)`)");
    }
    if expr.contains("use_state") || expr.contains("use_derived") {
        r.push("P502", Some(field), "no state creation; state is declared in `state` and `derived`", "move the `use_state`/`use_derived` into the plan's `state` or `derived` list");
    }
    if in_action && expr.contains(".get()") {
        r.push("P503", Some(field), "`.get_untracked()` inside an action; `.get()` would subscribe the handler", "replace `.get()` with `.get_untracked()`");
    }
    // A one-line expression has no `;`; a multi-line one is rendered as a block whose last line
    // is its value.
    let last = expr.trim().lines().last().unwrap_or_default().trim();
    if (expr.contains(';') && !expr.contains('{') && !expr.contains('\n')) || (expr.contains('\n') && last.ends_with(';') && !in_action) {
        r.push("P504", Some(field), "an expression whose last line is its value, with no `;`", "drop the `;`, or write a block `{ ..; value }`");
    }
    if !in_action && (expr.contains("_untracked(")) {
        r.push("P505", Some(field), "tracked reads (`.get()`, `.with(..)`); an untracked read never re-evaluates this", "replace `.get_untracked()`/`.with_untracked(..)` with `.get()`/`.with(..)`");
    }
}

/// `$item` and `$n` in `text`, as whole words. Other `$` are literal.
pub(crate) fn placeholders(text: &str) -> Vec<&'static str> {
    let mut found = Vec::new();
    for (at, _) in text.match_indices('$') {
        let after = &text[at + 1..];
        for (word, name) in [("item", "$item"), ("n", "$n")] {
            if let Some(tail) = after.strip_prefix(word)
                && !tail.starts_with(|c: char| c.is_alphanumeric() || c == '_')
            {
                found.push(name);
                break;
            }
        }
    }
    found
}

/// Outside a grid, text may not carry a placeholder.
fn text_ok(r: &mut Report<'_>, field: &'static str, text: &str, in_grid: bool) {
    if !in_grid && !placeholders(text).is_empty() {
        r.push("P305", Some(field), "a literal; `$item` and `$n` are substituted only inside a grid `item`", "write the text, or put the node in a grid item");
    }
}

/// The number of `{}` holes in a `format!` string, or the first brace sequence that is not one.
fn format_holes(f: &str) -> Result<usize, String> {
    let mut holes = 0;
    let mut chars = f.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        match c {
            '{' => match chars.peek().map(|(_, c)| *c) {
                Some('{') => {
                    chars.next();
                }
                Some('}') => {
                    chars.next();
                    holes += 1;
                }
                _ => {
                    let end = f[at..].find('}').map_or(f.len(), |e| at + e + 1);
                    return Err(f[at..end].to_string());
                }
            },
            '}' => match chars.peek().map(|(_, c)| *c) {
                Some('}') => {
                    chars.next();
                }
                _ => return Err("}".to_string()),
            },
            _ => {}
        }
    }
    Ok(holes)
}

fn is_str_array(type_: &str) -> bool {
    let t = type_.trim();
    t.starts_with("[&str;") || t.starts_with("[&str ;") || t.starts_with("[&'static str;")
}

/// Items of `scion::prelude` a `let` would shadow: free functions, types and constants at the top level.
fn prelude_names() -> &'static BTreeSet<String> {
    static NAMES: std::sync::OnceLock<BTreeSet<String>> = std::sync::OnceLock::new();
    NAMES.get_or_init(|| {
        crate::api::index()
            .items
            .iter()
            .filter(|i| matches!(i.kind.as_str(), "fn" | "struct" | "enum" | "const" | "type" | "trait"))
            .filter_map(|i| i.path.strip_prefix("scion::prelude::"))
            .filter(|rest| !rest.contains("::"))
            .map(str::to_string)
            .collect()
    })
}

pub(crate) fn has_word(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(at, _)| {
        let before = text[..at].chars().next_back().is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
        let after = text[at + word.len()..].chars().next().is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
        before && after
    })
}

fn is_snake(name: &str) -> bool {
    !name.is_empty()
        && name.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn is_screaming(name: &str) -> bool {
    !name.is_empty()
        && name.chars().next().is_some_and(|c| c.is_ascii_uppercase())
        && name.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

fn has_grid(node: &Node) -> bool {
    match node {
        Node::Grid { .. } => true,
        Node::Card { children, .. } | Node::Column { children, .. } | Node::Row { children, .. } => children.iter().any(has_grid),
        Node::FormField { control: child, .. } | Node::ShowWhen { child, .. } => has_grid(child),
        _ => false,
    }
}

/// Renders a plan to the source of its screen file.
///
/// # Errors
/// The list from [`validate`] when the plan has defects.
pub fn render(plan: &Plan) -> Result<Composed, Problems> {
    let problems = validate(plan);
    if problems.is_empty() { Ok(source(plan)) } else { Err(problems) }
}

/// Renders a version 2 plan.
fn render_typed(plan: &Value) -> Result<Composed, Problems> {
    let lowered = crate::semantic::lower(plan)?;
    let problems = validate_typed(&lowered.plan);
    if !problems.is_empty() {
        return Err(problems);
    }
    let mut composed = source(&lowered.plan);
    composed.warnings.extend(lowered.warnings);
    composed.custom = lowered.custom;
    Ok(composed)
}

/// Every [`Node::Field`] in a tree, in the order it is written.
fn collect_fields(nodes: &[Node]) -> Vec<(String, Vec<FieldRule>)> {
    let mut out = Vec::new();
    fn walk(node: &Node, out: &mut Vec<(String, Vec<FieldRule>)>) {
        match node {
            Node::Field { name, rules, .. } => out.push((name.clone(), rules.clone())),
            Node::FormField { control, .. } | Node::ShowWhen { child: control, .. } => {
                walk(control, out);
            }
            Node::Card { children, .. } | Node::Column { children, .. } | Node::Row { children, .. } => {
                for child in children {
                    walk(child, out);
                }
            }
            _ => {}
        }
    }
    for node in nodes {
        walk(node, &mut out);
    }
    out
}

/// The source of a plan without defects.
fn source(plan: &Plan) -> Composed {
    let mut out = String::from("use scion::prelude::*;\n\n");
    for c in &plan.constants {
        let _ = writeln!(out, "const {}: {} = {};", c.name, c.type_.trim(), c.value.trim());
    }
    if !plan.constants.is_empty() {
        out.push('\n');
    }
    let doc = plan.screen.doc.clone().unwrap_or_else(|| format!("{}.", plan.screen.title));
    let _ = writeln!(out, "/// {}", doc.trim());
    let _ = writeln!(
        out,
        "pub fn {}_screen<'a>(cx: &'a mut UiContext<'_>, theme: Theme) -> NodeBuilder<'a> {{",
        plan.screen.name
    );
    for s in &plan.state {
        let _ = writeln!(out, "    let {} = cx.use_state::<{}>({});", s.name, s.type_, s.initial.trim());
    }
    for d in &plan.derived {
        let _ = writeln!(out, "    let {} = cx.use_derived(move || {});", d.name, block(&d.expr, 1));
    }
    // A field without an error line still takes an error signal; one shared signal is created
    // before the tree, never inside it (that would borrow `cx` twice).
    if plan.children.iter().any(needs_no_error) {
        out.push_str("    let no_error = cx.use_state(None::<String>);\n");
    }
    // Validated fields are made before the tree, for the same reason, and in plan order so that a
    // `same_as` rule can name a field declared above it.
    let fields = collect_fields(&plan.children);
    for (name, rules) in &fields {
        let rules = rules.iter().map(FieldRule::rust).collect::<Vec<_>>().join(", ");
        let _ = writeln!(out, "    let {name} = Field::new(cx, String::new(), vec![{rules}]);");
    }
    if !fields.is_empty() {
        let names = fields.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>().join(", ");
        let _ = writeln!(out, "    let form = Form::new(cx, vec![{names}]);");
    }
    out.push_str("    cx.vstack(move |cx| {\n");
    let mut warnings = Vec::new();
    if plan.screen.app_bar {
        let _ = writeln!(out, "        app_bar(cx, {}, theme);", quote(&plan.screen.title));
    }
    let types = plan
        .state
        .iter()
        .map(|s| (s.name.clone(), s.type_.clone()))
        .chain(plan.derived.iter().filter_map(|d| Some((d.name.clone(), d.type_.clone()?))))
        .collect();
    let mut ctx = Render { warnings: &mut warnings, in_grid: false, types };
    for node in &plan.children {
        ctx.statement(&mut out, node, 2);
    }
    out.push_str("    })\n");
    let _ = writeln!(out, "    .gap(theme.{})", plan.gap.as_deref().unwrap_or("m"));
    out.push_str("    .width(Dimension::Percent(100.0))\n}\n");
    Composed { rust: out, warnings, ..Composed::default() }
}

fn needs_no_error(node: &Node) -> bool {
    match node {
        Node::FormField { error, control, .. } => error.is_none() || needs_no_error(control),
        Node::Card { children, .. } | Node::Column { children, .. } | Node::Row { children, .. } => {
            children.iter().any(needs_no_error)
        }
        Node::Grid { item, .. } | Node::ShowWhen { child: item, .. } => needs_no_error(item),
        _ => false,
    }
}

struct Render<'a> {
    warnings: &'a mut Vec<String>,
    in_grid: bool,
    /// Types of the plan's states and typed deriveds.
    types: std::collections::BTreeMap<String, String>,
}

impl Render<'_> {
    fn statement(&mut self, out: &mut String, node: &Node, depth: usize) {
        let pad = "    ".repeat(depth);
        let expr = self.node(node, depth);
        // A `for` loop is a statement already.
        let end = if expr.starts_with("for ") { "" } else { ";" };
        let _ = writeln!(out, "{pad}{expr}{end}");
    }

    /// The expression for one node; multi-line nodes come back with their inner indentation.
    fn node(&mut self, node: &Node, depth: usize) -> String {
        let pad = "    ".repeat(depth);
        let inner = "    ".repeat(depth + 1);
        let chain = |mut head: String, parts: &[Option<String>]| {
            for part in parts.iter().flatten() {
                let _ = write!(head, "\n{inner}.{part}");
            }
            head
        };
        match node {
            Node::Text { text, style, test_id } => {
                let head = format!("cx.text({})", self.text(text));
                chain(head, &[Some(style_call(style.as_deref().unwrap_or("body"))), self.test_id(test_id)])
            }
            Node::ReactiveText { format, reads, expr, style, test_id } => {
                let body = match (format, expr) {
                    (Some(f), _) if reads.is_empty() && !f.contains(['{', '}']) => format!("{}.to_string()", quote(f)),
                    (Some(f), _) if reads.is_empty() => format!("format!({})", quote(f)),
                    (Some(f), _) if f == "{}" && reads.len() == 1 && self.string_typed(&reads[0]) => format!("{}.get()", reads[0]),
                    (Some(f), _) => {
                        let args: Vec<String> = reads.iter().map(|r| format!("{r}.get()")).collect();
                        format!("format!({}, {})", quote(f), args.join(", "))
                    }
                    (None, Some(e)) => block(e, depth),
                    (None, None) => String::new(),
                };
                let head = format!("cx.reactive_text(move || {body})");
                chain(head, &[Some(style_call(style.as_deref().unwrap_or("body"))), self.test_id(test_id)])
            }
            Node::Button { label, variant, test_id, on_tap } => {
                let head = format!(
                    "button(cx, {}, ButtonVariant::{}, theme)",
                    self.text(label),
                    variant.as_deref().unwrap_or("Primary")
                );
                let tap = (!on_tap.is_empty()).then(|| format!("on_tap(move || {})", self.actions(on_tap, depth + 1)));
                chain(head, &[self.test_id(test_id), tap])
            }
            Node::TextInput { state, placeholder, label, test_id } => {
                let given = |v: &Option<String>| v.clone().filter(|v| !v.trim().is_empty());
                let a11y = given(label).or_else(|| given(placeholder)).unwrap_or_else(|| title_case(state));
                let head = format!("cx.text_input({state})");
                chain(
                    head,
                    &[
                        given(placeholder).map(|p| format!("placeholder({})", self.text(&p))),
                        Some(format!("a11y_label({})", self.text(&a11y))),
                        self.test_id(test_id),
                        Some("min_height(theme.min_hit)".to_string()),
                        Some("width(Dimension::Percent(100.0))".to_string()),
                    ],
                )
            }
            Node::FormField { label, error, control } => {
                let error_arg = error.clone().unwrap_or_else(|| "no_error".to_string());
                let mut body = String::new();
                self.statement(&mut body, control, depth + 1);
                format!("form_field(cx, {}, {error_arg}, theme, move |cx| {{\n{body}{pad}}})", self.text(label))
            }
            Node::Field { name, label, placeholder, password, test_id, .. } => {
                let mount = if *password { "mount_password" } else { "mount" };
                let head = format!(
                    "{name}.{mount}(cx, {}, {}, theme)",
                    self.text(label),
                    self.text(placeholder.as_deref().unwrap_or(""))
                );
                chain(head, &[self.test_id(test_id)])
            }
            Node::Toggle { label, state, test_id } => {
                let head = format!("toggle_switch(cx, {}, {state}, theme)", self.text(label));
                chain(head, &[self.test_id(test_id)])
            }
            Node::Stepper { state, min, max } => format!("stepper(cx, {state}, {min}, {max}, theme)"),
            Node::Card { test_id, children } => {
                let mut body = String::new();
                for child in children {
                    self.statement(&mut body, child, depth + 1);
                }
                let head = format!("card(cx, theme, move |cx| {{\n{body}{pad}}})");
                chain(head, &[self.test_id(test_id)])
            }
            Node::Column { gap, test_id, children } | Node::Row { gap, test_id, children } => {
                let mut body = String::new();
                for child in children {
                    self.statement(&mut body, child, depth + 1);
                }
                let stack = if matches!(node, Node::Column { .. }) { "vstack" } else { "hstack" };
                let head = format!("cx.{stack}(move |cx| {{\n{body}{pad}}})");
                chain(
                    head,
                    &[
                        Some(format!("gap(theme.{})", gap.as_deref().unwrap_or("s"))),
                        Some("width(Dimension::Percent(100.0))".to_string()),
                        self.test_id(test_id),
                    ],
                )
            }
            Node::Spacer => "Spacer::new(cx)".to_string(),
            Node::Grid { columns, min_item_width, items, item } => {
                let grid = match (columns, min_item_width) {
                    (Some([c, m, e]), _) => format!("ResponsiveGrid::columns({c}, {m}, {e})"),
                    (None, Some(w)) => format!("ResponsiveGrid::with_min_width({})", float(*w)),
                    (None, None) => String::new(),
                };
                let was = std::mem::replace(&mut self.in_grid, true);
                let mut body = String::new();
                self.statement(&mut body, item, depth + 1);
                self.in_grid = was;
                format!("{grid}.gap(theme.m).mount_items(cx, &{items}, |cx, i, item| {{\n{inner}let item = *item;\n{body}{pad}}})")
            }
            Node::ShowWhen { expr, child } => {
                let head = self.node(child, depth);
                chain(head, &[Some(format!("reactive(move |patch| patch.set_hidden(!({})))", block(expr, depth + 1)))])
            }
            Node::DerivedRows { derived, count, style } => {
                let style = style_call(style.as_deref().unwrap_or("body"));
                format!(
                    "for i in 0..{count} {{\n{inner}cx.reactive_text(move || {derived}.with(|rows| rows.get(i).map(ToString::to_string).unwrap_or_default()))\n{inner}    .{style}\n{inner}    .reactive(move |patch| patch.set_hidden({derived}.with(Vec::len) <= i));\n{pad}}}"
                )
            }
        }
    }

    /// The closure body of a handler whose `.on_tap` line is indented `depth` levels: one action
    /// inline, several (or a branch) as a block.
    fn actions(&mut self, actions: &[Action], depth: usize) -> String {
        if let [one] = actions
            && !matches!(one, Action::If { .. })
            && !matches!(one, Action::Code { rust } if rust.contains('\n'))
        {
            return self.action(one, depth);
        }
        let pad = "    ".repeat(depth + 1);
        let mut body = String::new();
        for a in actions {
            let end = if matches!(a, Action::If { .. }) { "" } else { ";" };
            let _ = writeln!(body, "{pad}{}{end}", self.action(a, depth + 1));
        }
        format!("{{\n{body}{}}}", "    ".repeat(depth))
    }

    /// One action on a line indented `depth` levels.
    fn action(&mut self, action: &Action, depth: usize) -> String {
        match action {
            Action::Set { state, value } => format!("{state}.set({})", block(value, depth)),
            Action::Update { state, with } => format!("{state}.update(|n| {})", block(with, depth)),
            Action::If { cond, then, otherwise } => {
                let pad = "    ".repeat(depth);
                let mut branch = |actions: &[Action]| {
                    let mut body = String::new();
                    for a in actions {
                        let end = if matches!(a, Action::If { .. }) { "" } else { ";" };
                        let _ = writeln!(body, "{pad}    {}{end}", self.action(a, depth + 1));
                    }
                    format!("{{\n{body}{pad}}}")
                };
                let then = branch(then);
                let otherwise = if otherwise.is_empty() { String::new() } else { format!(" else {}", branch(otherwise)) };
                format!("if {} {then}{otherwise}", block(cond, depth))
            }
            Action::Code { rust } => rust.lines().collect::<Vec<_>>().join(&format!("\n{}", "    ".repeat(depth))),
            Action::Haptic { style } => {
                let note = "a haptic needs the module: run `scion add haptics` in the app".to_string();
                if !self.warnings.contains(&note) {
                    self.warnings.push(note);
                }
                format!("scion::sdk::haptics::impact(scion::sdk::haptics::ImpactStyle::{style})")
            }
        }
    }

    fn test_id(&self, test_id: &Option<String>) -> Option<String> {
        test_id.as_ref().map(|id| format!("test_id({})", self.text(id)))
    }

    /// A string literal, or inside a grid item a `format!` over `$item` and `$n` (whole words;
    /// other `$` and braces in the text stay literal).
    fn text(&self, text: &str) -> String {
        if !self.in_grid || placeholders(text).is_empty() {
            return quote(text);
        }
        if text == "$item" {
            return "item".to_string();
        }
        let escape = |s: &str| s.replace('{', "{{").replace('}', "}}");
        let mut args = Vec::new();
        let mut fmt = String::new();
        let mut rest = text;
        while let Some(at) = rest.find('$') {
            fmt.push_str(&escape(&rest[..at]));
            let after = &rest[at + 1..];
            let word = [("item", "item"), ("n", "i + 1")].into_iter().find(|(w, _)| {
                after.strip_prefix(w).is_some_and(|tail| !tail.starts_with(|c: char| c.is_alphanumeric() || c == '_'))
            });
            match word {
                Some((w, arg)) => {
                    args.push(arg.to_string());
                    fmt.push_str("{}");
                    rest = &after[w.len()..];
                }
                None => {
                    fmt.push('$');
                    rest = after;
                }
            }
        }
        fmt.push_str(&escape(rest));
        format!("format!({}, {})", quote(&fmt), args.join(", "))
    }

    /// Whether `name` is a `String` state or a derived declared `String`.
    fn string_typed(&self, name: &str) -> bool {
        self.types.get(name).is_some_and(|t| t == "String")
    }
}

fn style_call(style: &str) -> String {
    format!("text_style(TextStyle::{style}(theme))")
}

pub(crate) fn quote(text: &str) -> String {
    format!("{text:?}")
}

fn float(v: f32) -> String {
    if v.fract() == 0.0 { format!("{v:.1}") } else { format!("{v}") }
}

/// Multi-line expressions are indented as a block.
fn block(expr: &str, depth: usize) -> String {
    let expr = expr.trim();
    if !expr.contains('\n') {
        return expr.to_string();
    }
    let pad = "    ".repeat(depth + 1);
    let lines: Vec<String> = expr.lines().map(|l| format!("{pad}{}", l.trim())).collect();
    format!("{{\n{}\n{}}}", lines.join("\n"), "    ".repeat(depth))
}

fn title_case(name: &str) -> String {
    let mut chars = name.replace('_', " ").chars().collect::<Vec<_>>();
    if let Some(first) = chars.first_mut() {
        *first = first.to_ascii_uppercase();
    }
    chars.into_iter().collect()
}

/// An example plan as JSON, in version 1 or 2.
///
/// # Errors
/// When there is no example of that name.
pub fn example_value(name: &str, v2: bool) -> Result<Value, String> {
    let plan = if v2 { crate::semantic::example(name) } else { example(name).and_then(|p| serde_json::to_value(p).ok()) };
    plan.ok_or_else(|| format!("no example `{name}`; one of: {}", EXAMPLES.join(", ")))
}

/// A plan the repository has compiled and accepted: `counter`, `signup_form`, `search_filter`,
/// `responsive_cards` or `score`.
#[must_use]
pub fn example(name: &str) -> Option<Plan> {
    let value = match name {
        "counter" => json!({
            "schema_version": 1,
            "screen": { "title": "Counter" },
            "state": [{ "name": "count", "type": "i32", "initial": "0" }],
            "children": [
                { "kind": "reactive_text", "format": "Count: {}", "reads": ["count"], "style": "title", "test_id": "count" },
                { "kind": "button", "label": "Add one", "test_id": "inc", "on_tap": [{ "update": { "state": "count", "with": "*n += 1" } }] },
                { "kind": "button", "label": "Remove one", "variant": "Secondary", "test_id": "dec",
                  "on_tap": [{ "update": { "state": "count", "with": "*n = (*n - 1).max(0)" } }] }
            ]
        }),
        "signup_form" => json!({
            "schema_version": 1,
            "screen": { "title": "Sign up" },
            "state": [
                { "name": "name", "type": "String", "initial": "String::new()" },
                { "name": "email", "type": "String", "initial": "String::new()" },
                { "name": "welcome", "type": "String", "initial": "String::new()" }
            ],
            "derived": [
                { "name": "email_error", "expr": "email.with(|e| (!e.is_empty() && !e.contains('@')).then(|| \"Enter a valid email\".to_string()))" }
            ],
            "children": [
                { "kind": "form_field", "label": "Name", "control": { "kind": "text_input", "state": "name", "label": "Name", "test_id": "name" } },
                { "kind": "form_field", "label": "Email", "error": "email_error",
                  "control": { "kind": "text_input", "state": "email", "label": "Email", "test_id": "email" } },
                { "kind": "button", "label": "Create account", "test_id": "submit", "on_tap": [
                    { "if": { "cond": "!name.get_untracked().trim().is_empty() && email.get_untracked().contains('@')",
                              "then": [{ "set": { "state": "welcome", "value": "format!(\"Welcome, {}!\", name.get_untracked().trim())" } }] } }
                ] },
                { "kind": "reactive_text", "format": "{}", "reads": ["welcome"], "test_id": "welcome" }
            ]
        }),
        "validated_form" => json!({
            "schema_version": 1,
            "screen": { "title": "Create an account" },
            "state": [
                { "name": "welcome", "type": "String", "initial": "String::new()" }
            ],
            "children": [
                { "kind": "field", "name": "email", "label": "Email", "placeholder": "you@example.com",
                  "test_id": "email",
                  "rules": [
                      { "rule": "required", "message": "An address, so a receipt has somewhere to go" },
                      { "rule": "email", "message": "That is not an email address" }
                  ] },
                { "kind": "field", "name": "password", "label": "Password", "password": true,
                  "test_id": "password",
                  "rules": [
                      { "rule": "required", "message": "A password is needed" },
                      { "rule": "min_len", "len": 8, "message": "Eight characters or more" }
                  ] },
                { "kind": "field", "name": "again", "label": "Password again", "password": true,
                  "test_id": "again",
                  "rules": [
                      { "rule": "same_as", "field": "password", "message": "The two do not match" }
                  ] },
                { "kind": "button", "label": "Create account", "test_id": "submit", "on_tap": [
                    { "if": { "cond": "form.submit()",
                              "then": [{ "set": { "state": "welcome", "value": "format!(\"Welcome, {}!\", email.value.get_untracked())" } }] } }
                ] },
                { "kind": "reactive_text", "format": "{}", "reads": ["welcome"], "test_id": "welcome" }
            ]
        }),
        "search_filter" => json!({
            "schema_version": 1,
            "screen": { "title": "Fruit" },
            "gap": "s",
            "constants": [{ "name": "FRUIT", "type": "[&str; 8]",
                             "value": "[\"Mango\", \"Banana\", \"Calamansi\", \"Durian\", \"Guava\", \"Papaya\", \"Pomelo\", \"Rambutan\"]" }],
            "state": [{ "name": "query", "type": "String", "initial": "String::new()" }],
            "derived": [{ "name": "found",
                          "expr": "let needle = query.get().trim().to_lowercase();\nFRUIT.iter().copied().filter(|name| name.to_lowercase().contains(&needle)).collect::<Vec<_>>()" }],
            "children": [
                { "kind": "text_input", "state": "query", "placeholder": "Search", "label": "Search fruit", "test_id": "query" },
                { "kind": "reactive_text", "expr": "format!(\"{} results\", found.with(Vec::len))", "style": "caption", "test_id": "count" },
                { "kind": "show_when", "expr": "found.with(Vec::is_empty)", "child": { "kind": "text", "text": "No matches" } },
                { "kind": "derived_rows", "derived": "found", "count": 8 }
            ]
        }),
        "responsive_cards" => json!({
            "schema_version": 1,
            "screen": { "title": "Plans" },
            "constants": [{ "name": "PLANS", "type": "[&str; 6]", "value": "[\"Free\", \"Solo\", \"Team\", \"Studio\", \"Company\", \"Campus\"]" }],
            "children": [
                { "kind": "grid", "columns": [1, 2, 3], "items": "PLANS",
                  "item": { "kind": "card", "test_id": "card-$n", "children": [{ "kind": "text", "text": "$item", "style": "title" }] } }
            ]
        }),
        "score" => json!({
            "schema_version": 1,
            "screen": { "title": "Score" },
            "state": [
                { "name": "score", "type": "i32", "initial": "0" },
                { "name": "best", "type": "i32", "initial": "0" }
            ],
            "children": [
                { "kind": "reactive_text", "format": "Score {}", "reads": ["score"], "style": "title", "test_id": "score" },
                { "kind": "reactive_text", "format": "Best {}", "reads": ["best"], "test_id": "best" },
                { "kind": "button", "label": "Win", "test_id": "win", "on_tap": [
                    { "update": { "state": "score", "with": "*n += 10" } },
                    { "set": { "state": "best", "value": "best.get_untracked().max(score.get_untracked())" } }
                ] },
                { "kind": "button", "label": "Lose", "variant": "Secondary", "test_id": "lose", "on_tap": [{ "set": { "state": "score", "value": "0" } }] }
            ]
        }),
        _ => return None,
    };
    serde_json::from_value(value).ok()
}

/// Names of the examples.
pub const EXAMPLES: &[&str] =
    &["counter", "signup_form", "validated_form", "search_filter", "responsive_cards", "score"];

/// The plan format, as a value for `--schema` and the MCP tool description.
#[must_use]
pub fn schema() -> Value {
    json!({
        "schema_version": SCHEMA_VERSION,
        "screen": { "name": "home (default)", "title": "app bar title", "doc": "one line (optional)", "app_bar": true },
        "constants": [{ "name": "SCREAMING_CASE", "type": "Rust type, e.g. [&str; 3]", "value": "Rust expression" }],
        "state": [{ "name": "snake_case", "type": STATE_TYPES, "initial": "Rust expression" }],
        "derived": [{ "name": "snake_case", "expr": "Rust expression reading state with .get() or .with(..)", "type": "optional; one of the state types or Vec<&str>; lets the plan be checked where the derived is read" }],
        "gap": GAPS,
        "children": {
            "text": { "text": "literal ($item, $n inside a grid item)", "style": STYLES, "test_id": "optional" },
            "reactive_text": { "format": "one {} per name in reads", "reads": ["state or derived"], "expr": "or a Rust String expression", "style": STYLES, "test_id": "optional" },
            "button": { "label": "", "variant": VARIANTS, "test_id": "optional", "on_tap": "actions" },
            "text_input": { "state": "a String state", "placeholder": "optional", "label": "accessibility label", "test_id": "optional" },
            "form_field": { "label": "", "error": "a derived Option<String> (optional)", "control": "a node" },
            "field": { "name": "a snake_case name; the screen's `form` submits it", "label": "", "placeholder": "optional",
                       "password": "true hides what is typed (optional)", "test_id": "optional",
                       "rules": [{ "rule": "required|min_len|max_len|email|number|same_as", "len": "for min_len / max_len",
                                   "field": "for same_as: another field's name", "message": "what is read when it fails" }] },
            "toggle": { "label": "", "state": "a bool state", "test_id": "optional" },
            "stepper": { "state": "a u8 state", "min": 0, "max": 9 },
            "card": { "test_id": "optional", "children": [] },
            "column": { "gap": GAPS, "test_id": "optional", "children": [] },
            "row": { "gap": GAPS, "test_id": "optional", "children": [] },
            "spacer": {},
            "grid": { "columns": [1, 2, 3], "min_item_width": "or a width in points", "items": "a constant array", "item": "a node; $item is the element, $n its 1-based position" },
            "show_when": { "expr": "Rust bool expression over state", "child": "a node" },
            "derived_rows": { "derived": "a derived Vec<&str> or Vec<String>, or a Vec<String> state", "count": "rows rendered", "style": STYLES }
        },
        "actions": {
            "set": { "state": "", "value": "Rust expression" },
            "update": { "state": "", "with": "Rust statement over `n: &mut T`, e.g. *n += 1" },
            "if": { "cond": "Rust bool expression; read with .get_untracked()", "then": "actions" },
            "haptic": { "style": HAPTICS }
        },
        "rules": [
            "Expressions are Rust and run inside closures: they never use `cx` or create state.",
            "Inside actions read signals with `.get_untracked()`; in derived and reactive text with `.get()` or `.with(..)`.",
            "Every test_id is unique; inside a grid item it carries `$n` or `$item`. Text is matched exactly by acceptance tests.",
            "`format` holds only `{}` holes (one name in `reads` each, of a displayable type); write `{{` for a literal brace.",
            "Unknown fields and kinds are refused: the names are exactly those listed here."
        ]
    })
}

/// The first line of a file this command wrote. The hash is of everything after this line, so a
/// hand edit is detected before the file is overwritten.
const MARKER: &str = "// Generated by scion compose (body sha256 ";

fn with_marker(rust: &str) -> String {
    format!("{MARKER}{}). Edit the plan and run compose again; remove this line to take the file over.\n{rust}", crate::go::sha256_hex(rust.as_bytes()))
}

/// Whether `existing` is a file this command wrote and nobody edited since.
fn owned_and_unchanged(existing: &str) -> Option<bool> {
    let (first, body) = existing.split_once('\n')?;
    let hash = first.strip_prefix(MARKER)?.split(')').next()?;
    Some(hash == crate::go::sha256_hex(body.as_bytes()))
}

/// What writing would do.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WritePlan {
    /// The path.
    pub path: String,
    /// `create`, `unchanged`, `update` (a file this command wrote), `replace-starter` (the untouched home
    /// screen from `scion new`), `replace` (another file; needs `force`).
    pub action: &'static str,
    /// A unified diff against the existing file, when there is one and it differs. Credentials in either
    /// are masked before they are compared.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diff: Option<String>,
}

/// Decides what writing `rust` to `rel` would do, without writing.
///
/// # Errors
/// On a path outside the project or not a `.rs` under `crates/`.
pub fn plan_write(root: &Path, rel: &str, rust: &str) -> Result<(PathBuf, WritePlan), String> {
    let ws = Workspace::open(root, false)?;
    let path = ws.resolve(rel)?;
    let clean = rel.trim().trim_start_matches("./");
    if !clean.starts_with("crates/") || !clean.ends_with(".rs") {
        return Err(format!("`{rel}` must be a .rs file under crates/"));
    }
    let full = with_marker(rust);
    let existing = fs::read_to_string(&path).ok();
    let (action, diff) = match existing.as_deref() {
        None => ("create", None),
        Some(old) if old == full => ("unchanged", None),
        Some(old) => {
            let action = if owned_and_unchanged(old) == Some(true) {
                "update"
            } else if crate::scaffold::is_starter_home(old) {
                "replace-starter"
            } else {
                "replace"
            };
            (action, Some(unified_diff(clean, &ws.masked(clean, old), &ws.masked(clean, &full))))
        }
    };
    let plan = WritePlan { path: path.display().to_string(), action, diff };
    Ok((path, plan))
}

/// Writes a rendered screen to `rel` under `root`: a `.rs` file under `crates/`, with the marker
/// line, through a temporary file and a rename so a failure leaves the old file whole.
///
/// # Errors
/// On a path outside the project, a file this command did not write or that was edited since
/// (unless `force`), or an unwritable file.
pub fn write_screen(root: &Path, rel: &str, rust: &str, force: bool) -> Result<WritePlan, String> {
    let (path, plan) = plan_write(root, rel, rust)?;
    if plan.action == "replace" && !force {
        return Err(format!(
            "P600 {}: the file is not one this command wrote, or it was edited since; it is kept. Pass --force to replace it (the diff is shown with --diff)",
            plan.path
        ));
    }
    if plan.action == "unchanged" {
        return Ok(plan);
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
    }
    let temp = path.with_extension(format!("rs.compose-{}", std::process::id()));
    fs::write(&temp, with_marker(rust)).map_err(|e| format!("write {}: {e}", temp.display()))?;
    fs::rename(&temp, &path).map_err(|e| {
        let _ = fs::remove_file(&temp);
        format!("replace {}: {e}", path.display())
    })?;
    Ok(plan)
}

/// A unified diff of two texts (a plain longest-common-subsequence over lines; files are small).
#[must_use]
pub fn unified_diff(name: &str, old: &str, new: &str) -> String {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    let (n, m) = (a.len(), b.len());
    let mut lcs = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            lcs[i][j] = if a[i] == b[j] { lcs[i + 1][j + 1] + 1 } else { lcs[i + 1][j].max(lcs[i][j + 1]) };
        }
    }
    let mut out = format!("--- a/{name}\n+++ b/{name}\n@@ -1,{n} +1,{m} @@\n");
    let (mut i, mut j) = (0, 0);
    while i < n || j < m {
        if i < n && j < m && a[i] == b[j] {
            let _ = writeln!(out, " {}", a[i]);
            i += 1;
            j += 1;
        } else if i < n && (j >= m || lcs[i + 1][j] >= lcs[i][j + 1]) {
            let _ = writeln!(out, "-{}", a[i]);
            i += 1;
        } else {
            let _ = writeln!(out, "+{}", b[j]);
            j += 1;
        }
    }
    out
}

/// Why a plan could not be turned into a file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum ComposeError {
    /// Not a plan at all: the JSON does not fit the format.
    Shape {
        /// serde's message.
        message: String,
    },
    /// A plan with defects.
    Invalid {
        /// The defects.
        problems: Problems,
    },
    /// The plan rendered, the file could not be written.
    Write {
        /// The reason.
        message: String,
    },
}

/// The knowledge entries behind a set of problems: the expression habits (P501–P505) are the
/// measured failure classes of entry 0034. Each line carries the entry's own status.
#[must_use]
pub fn knowledge_for(problems: &[Problem]) -> Vec<String> {
    let habits = problems.iter().any(|p| matches!(p.code, "P501" | "P502" | "P503" | "P505"));
    if !habits {
        return Vec::new();
    }
    let kb = crate::knowledge::KnowledgeBase::load(None);
    kb.cards_for(&["0034-local-model-failure-mechanisms".to_string()])
        .into_iter()
        .map(|c| format!("{} [{}]: {}", c.id, c.status, c.show))
        .collect()
}

impl std::fmt::Display for ComposeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Shape { message } => write!(f, "P000 plan: {message}"),
            Self::Invalid { problems } => {
                for (i, p) in problems.iter().enumerate() {
                    if i > 0 {
                        writeln!(f)?;
                    }
                    write!(f, "{p}")?;
                }
                for line in knowledge_for(problems) {
                    write!(f, "\nknowledge: {line}")?;
                }
                Ok(())
            }
            Self::Write { message } => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for ComposeError {}

/// Options of [`compose`].
#[derive(Clone, Debug, Default)]
pub struct Options<'a> {
    /// Project root, needed to write.
    pub root: Option<&'a Path>,
    /// Where to write, relative to the root.
    pub write_to: Option<&'a str>,
    /// Replace a file this command did not write.
    pub force: bool,
    /// Decide and diff, write nothing.
    pub dry_run: bool,
}

/// Runs a plan from a JSON value: validate, render, and write (or plan the write) when `write_to`
/// is given.
///
/// # Errors
/// [`ComposeError`].
pub fn compose(plan: &Value, options: &Options<'_>) -> Result<Composed, ComposeError> {
    let rendered = if plan["schema_version"].as_u64() == Some(crate::semantic::SCHEMA_VERSION) {
        render_typed(plan)
    } else {
        let plan: Plan = serde_json::from_value(plan.clone()).map_err(|e| ComposeError::Shape { message: e.to_string() })?;
        render(&plan)
    };
    let mut composed = rendered.map_err(|problems| ComposeError::Invalid { problems })?;
    if let Some(rel) = options.write_to {
        let root = options.root.ok_or_else(|| ComposeError::Write { message: "writing needs a project root".to_string() })?;
        let write = if options.dry_run {
            plan_write(root, rel, &composed.rust).map(|(_, plan)| plan)
        } else {
            write_screen(root, rel, &composed.rust, options.force)
        };
        let write = write.map_err(|message| ComposeError::Write { message })?;
        if !options.dry_run && write.action != "unchanged" {
            composed.written = Some(write.path.clone());
        }
        if write.action == "replace-starter" && fs::read_to_string(root.join("tests/app.rs")).is_ok_and(|t| t.contains("fn the_home_counter_counts")) {
            composed.warnings.push("tests/app.rs still tests the starter screen's counter (`the_home_counter_counts`); replace that test with one for this screen".to_string());
        }
        composed.write = Some(write);
    }
    Ok(composed)
}

/// Runs `scion compose`.
///
/// # Errors
/// On bad usage, an invalid plan, or a write failure.
pub fn run(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let (mut plan, mut out, mut example_name, mut root) = (None, None, None, PathBuf::from("."));
    let (mut json, mut show_schema, mut force, mut dry_run) = (false, false, false, false);
    let (mut v2, mut json_schema) = (false, false);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--plan" => plan = Some(it.next().ok_or_else(|| format!("--plan needs a file or `-`\n{USAGE}"))?.clone()),
            "--out" => out = Some(it.next().ok_or_else(|| format!("--out needs a path\n{USAGE}"))?.clone()),
            "--example" => example_name = Some(it.next().ok_or_else(|| format!("--example needs a name\n{USAGE}"))?.clone()),
            "--root" => root = PathBuf::from(it.next().ok_or_else(|| format!("--root needs a directory\n{USAGE}"))?),
            "--json" => json = true,
            "--schema" => show_schema = true,
            "--v2" => v2 = true,
            "--json-schema" => json_schema = true,
            "--force" => force = true,
            "--diff" | "--dry-run" => dry_run = true,
            "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(());
            }
            other => return Err(format!("unexpected argument `{other}`\n{USAGE}").into()),
        }
    }
    if json_schema {
        println!("{}", serde_json::to_string(&crate::semantic::json_schema())?);
        return Ok(());
    }
    if show_schema {
        println!("{}", serde_json::to_string_pretty(&if v2 { crate::semantic::guide() } else { schema() })?);
        return Ok(());
    }
    if let Some(name) = example_name {
        let plan = example_value(&name, v2)?;
        if json {
            println!("{}", serde_json::to_string_pretty(&plan)?);
        } else {
            let composed = compose(&plan, &Options::default())?;
            print!("{}", composed.rust);
        }
        return Ok(());
    }
    let Some(plan) = plan else { return Err(USAGE.into()) };
    let text = if plan == "-" {
        let mut text = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut text)?;
        text
    } else {
        fs::read_to_string(&plan).map_err(|e| format!("read {plan}: {e}"))?
    };
    let value: Value = serde_json::from_str(&text).map_err(|e| format!("{plan}: {e}"))?;
    let options = Options { root: Some(&root), write_to: out.as_deref(), force, dry_run };
    let composed = match compose(&value, &options) {
        Ok(composed) => composed,
        Err(e) if json => {
            println!("{}", serde_json::to_string_pretty(&e)?);
            return Err("the plan was not composed".into());
        }
        Err(e) => return Err(e.into()),
    };
    if json {
        println!("{}", serde_json::to_string_pretty(&composed)?);
    } else {
        for w in &composed.warnings {
            eprintln!("note: {w}");
        }
        for at in &composed.custom {
            eprintln!("custom Rust, not checked by Scion: {at}");
        }
        match (&composed.write, &composed.written) {
            (Some(write), _) if dry_run => {
                eprintln!("would {} {}", write.action, write.path);
                if let Some(diff) = &write.diff {
                    print!("{diff}");
                }
            }
            (Some(write), None) => eprintln!("{} is unchanged", write.path),
            (_, Some(path)) => eprintln!("wrote {path}"),
            (None, None) => print!("{}", composed.rust),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The `validated_form` example is kept, rendered, as a test of the Finance Lab, where the
    /// workspace compiles it. `scion-cli` cannot compile Scion code — it does not depend on the
    /// framework — so "this recipe builds" is only true while the two agree.
    #[test]
    fn the_validated_form_example_is_the_file_that_is_compiled() {
        let kept = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/scion-finance/tests/composed_form.rs"
        ))
        .expect("the compiled copy");
        let rendered = render(&example("validated_form").expect("the example")).expect("renders").rust;
        assert!(
            kept.contains(&rendered),
            "`scion compose --example validated_form` no longer matches the copy the workspace \
             compiles. Regenerate examples/scion-finance/tests/composed_form.rs, keeping its \
             header and the mount test at the end."
        );
    }

    #[test]
    fn every_example_validates_and_renders_its_reference_shape() {
        for name in EXAMPLES {
            let plan = example(name).unwrap_or_else(|| panic!("{name}"));
            let composed = render(&plan).unwrap_or_else(|e| panic!("{name}: {e:?}"));
            let rust = &composed.rust;
            assert!(rust.starts_with("use scion::prelude::*;\n"), "{name}");
            assert!(rust.contains("pub fn home_screen<'a>(cx: &'a mut UiContext<'_>, theme: Theme) -> NodeBuilder<'a> {"));
            assert!(rust.contains("    cx.vstack(move |cx| {\n") && rust.ends_with("    .width(Dimension::Percent(100.0))\n}\n"), "{name}");
            // State is created before the tree; closures never see `cx`.
            let tree = rust.split("cx.vstack(move |cx| {").nth(1).unwrap();
            assert!(!tree.contains("use_state"), "{name}:\n{rust}");
            assert!(composed.warnings.is_empty(), "{name}: {:?}", composed.warnings);
        }
        let counter = render(&example("counter").unwrap()).unwrap().rust;
        assert!(counter.contains("let count = cx.use_state::<i32>(0);"));
        assert!(counter.contains(".on_tap(move || count.update(|n| *n += 1))"));
        let cards = render(&example("responsive_cards").unwrap()).unwrap().rust;
        assert!(cards.contains("ResponsiveGrid::columns(1, 2, 3).gap(theme.m).mount_items(cx, &PLANS, |cx, i, item| {"));
        assert!(cards.contains(".test_id(format!(\"card-{}\", i + 1))") && cards.contains("cx.text(item)"), "{cards}");
        let score = render(&example("score").unwrap()).unwrap().rust;
        assert!(score.contains("best.set(best.get_untracked().max(score.get_untracked()));"), "{score}");
    }

    #[test]
    fn the_known_model_mistakes_are_refused_before_the_compiler() {
        let mut plan = example("counter").unwrap();
        // `cx` inside a closure, `.get()` inside an action, a name that is not state, a duplicate id.
        if let Node::Button { on_tap, .. } = &mut plan.children[1] {
            *on_tap = vec![Action::Update { state: "count".into(), with: "*n += cx.use_state(1).get()".into() }];
        }
        if let Node::Button { on_tap, test_id, .. } = &mut plan.children[2] {
            *on_tap = vec![Action::Set { state: "total".into(), value: "count.get() - 1".into() }];
            *test_id = Some("count".into());
        }
        let problems = validate(&plan);
        let codes: Vec<&str> = problems.iter().map(|p| p.code).collect();
        for code in ["P501", "P502", "P503", "P400", "P303"] {
            assert!(codes.contains(&code), "{code}: {problems:?}");
        }
        // Every problem says where, what was expected and what to do; a state problem lists the states.
        for p in &problems {
            assert!(!p.at.is_empty() && !p.expected.is_empty() && !p.fix.is_empty(), "{p:?}");
        }
        let unknown = problems.iter().find(|p| p.code == "P400").unwrap();
        assert_eq!((unknown.at.as_str(), unknown.field, unknown.kind.as_deref()), ("children[2].on_tap[0]", Some("state"), Some("set")));
        assert_eq!(unknown.alternatives, ["count (i32)"]);
        assert!(render(&plan).is_err());
        let mut shadow = example("counter").unwrap();
        shadow.state[0].name = "button".into();
        assert!(validate(&shadow).iter().any(|p| p.code == "P206"), "a prelude name is refused before rustc sees the shadowing");
        let mut typed = example("signup_form").unwrap();
        typed.state[0].type_ = "i32".into();
        let p = validate(&typed).into_iter().find(|p| p.code == "P301").unwrap();
        assert!(p.expected.contains("`String` state") && p.alternatives.contains(&"email".to_string()), "{p:?}");
        let json = serde_json::to_value(example("score").unwrap()).unwrap();
        assert!(compose(&json, &Options::default()).is_ok());
        match compose(&json!({ "schema_version": 3, "screen": { "title": "x" }, "children": [] }), &Options::default()) {
            Err(ComposeError::Invalid { problems }) => assert!(problems.iter().any(|p| p.code == "P100") && problems.iter().any(|p| p.code == "P104")),
            other => panic!("{other:?}"),
        }
        assert!(matches!(compose(&json!({ "schema_version": 1 }), &Options::default()), Err(ComposeError::Shape { .. })));
        // The text form carries the code, the place and the fix on one line.
        let line = problems[0].to_string();
        assert!(line.starts_with('P') && line.contains(": expected ") && line.contains("; "), "{line}");
    }

    /// The audit's findings (agentic-05/lanes/laneA): each was a plan that passed validation and
    /// rendered Rust that could not compile, or silently dropped intent.
    #[test]
    fn audited_gaps_are_coded_problems_now() {
        let codes = |v: Value| -> Vec<&'static str> {
            match compose(&v, &Options::default()) {
                Err(ComposeError::Invalid { problems }) => problems.iter().map(|p| p.code).collect(),
                Err(ComposeError::Shape { .. }) => vec!["shape"],
                Err(other) => panic!("{other:?}"),
                Ok(_) => Vec::new(),
            }
        };
        let base = |children: Value| json!({ "schema_version": 1, "screen": { "title": "T" },
            "state": [{ "name": "count", "type": "i32", "initial": "0" }, { "name": "maybe", "type": "Option<String>", "initial": "None" }],
            "derived": [{ "name": "words", "type": "Vec<String>", "expr": "vec![]" }, { "name": "fruit", "expr": "vec![\"a\"]" }],
            "constants": [{ "name": "PLANS", "type": "[&str; 2]", "value": "[\"A\", \"B\"]" }, { "name": "NUMS", "type": "[u32; 2]", "value": "[1, 2]" }],
            "children": children });
        // A08: a misspelled field is refused, not dropped.
        assert_eq!(codes(base(json!([{ "kind": "button", "label": "Add", "ontap": [] }]))), ["shape"]);
        assert_eq!(codes(base(json!([{ "kind": "text", "text": "x", "styl": "title" }]))), ["shape"]);
        assert_eq!(codes(base(json!([{ "kind": "button", "label": "Add", "on_tap": [{ "set": { "state": "count", "value": "1", "extra": 2 } }] }]))), ["shape"]);
        // A03: only `{}` holes; escaped braces are literal.
        assert!(codes(base(json!([{ "kind": "reactive_text", "format": "Count: {} {items}", "reads": ["count"] }]))).contains(&"P320"));
        assert!(codes(base(json!([{ "kind": "reactive_text", "format": "Count: {count}", "reads": [] }]))).contains(&"P320"));
        assert_eq!(codes(base(json!([{ "kind": "reactive_text", "format": "{{}} {}", "reads": ["count"] }]))), Vec::<&str>::new());
        // A01/A02/A15: reads must be displayable; a typed derived is checked like a state.
        assert!(codes(base(json!([{ "kind": "reactive_text", "format": "{}", "reads": ["maybe"] }]))).contains(&"P321"));
        assert!(codes(base(json!([{ "kind": "reactive_text", "format": "{}", "reads": ["words"] }]))).contains(&"P321"));
        assert!(codes(base(json!([{ "kind": "form_field", "label": "Q", "error": "words", "control": { "kind": "text", "text": "x" } }]))).contains(&"P311"));
        let rust = compose(&base(json!([{ "kind": "reactive_text", "format": "{}", "reads": ["count"] }])), &Options::default()).unwrap().rust;
        assert!(rust.contains("format!(\"{}\", count.get())"), "an i32 read goes through format!:\n{rust}");
        assert!(codes(base(json!([{ "kind": "derived_rows", "derived": "words", "count": 3 }]))).is_empty());
        assert!(codes(base(json!([{ "kind": "derived_rows", "derived": "fruit", "count": 1000 }]))).contains(&"P319"));
        // A06/A16: multi-line expressions are blocks everywhere, with a value on the last line.
        let multi = compose(&base(json!([{ "kind": "button", "label": "Go", "on_tap": [{ "set": { "state": "count", "value": "let a = count.get_untracked();\na + 1" } }] },
            { "kind": "show_when", "expr": "let n = count.get();\nn > 0", "child": { "kind": "text", "text": "x" } }])), &Options::default()).unwrap().rust;
        assert!(multi.contains("count.set({\n") && multi.contains("set_hidden(!({\n"), "{multi}");
        assert!(codes(base(json!([{ "kind": "reactive_text", "expr": "let a = count.get();\na.to_string();" }]))).contains(&"P504"));
        // A07, A09, A17, A19, A20, A12, A14.
        assert!(codes(base(json!([{ "kind": "show_when", "expr": "count.get() > 0", "child": { "kind": "derived_rows", "derived": "fruit", "count": 2 } }]))).contains(&"P323"));
        assert!(codes(json!({ "schema_version": 1, "screen": { "title": "T", "doc": "a\nfn evil() {}" }, "children": [{ "kind": "spacer" }] })).contains(&"P105"));
        assert!(codes(base(json!([{ "kind": "reactive_text", "expr": "count.get_untracked().to_string()" }]))).contains(&"P505"));
        assert!(codes(json!({ "schema_version": 1, "screen": { "title": "T" }, "constants": [{ "name": "C", "type": "i32", "value": "1; fn evil() {}" }], "children": [{ "kind": "spacer" }] })).contains(&"P207"));
        assert!(codes(json!({ "schema_version": 1, "screen": { "title": "T" }, "state": [{ "name": "try", "type": "i32", "initial": "0" }], "children": [{ "kind": "spacer" }] })).contains(&"P201"));
        assert!(codes(json!({ "schema_version": 1, "screen": { "title": "T" }, "state": [{ "name": "on", "type": "bool", "initial": "false" }], "children": [{ "kind": "toggle", "label": " ", "state": "on" }] })).contains(&"P309"));
        // A04/A05/A10/A11/A13/A18: one `$` rule.
        let grid = |item: Value| base(json!([{ "kind": "grid", "columns": [1, 2, 3], "items": "PLANS", "item": item }]));
        let rust = compose(&grid(json!({ "kind": "card", "test_id": "card-$n", "children": [{ "kind": "text", "text": "Price {USD} $item costs $5" }] })), &Options::default()).unwrap().rust;
        assert!(rust.contains("format!(\"Price {{USD}} {} costs $5\", item)"), "{rust}");
        let rust = compose(&grid(json!({ "kind": "text", "text": "$number $items", "test_id": "t-$n" })), &Options::default()).unwrap().rust;
        assert!(rust.contains("\"$number $items\""), "no substitution without a word boundary:\n{rust}");
        assert!(codes(grid(json!({ "kind": "card", "test_id": "card", "children": [{ "kind": "text", "text": "$item" }] }))).contains(&"P322"));
        assert!(codes(base(json!([{ "kind": "grid", "columns": [1, 2, 3], "items": "NUMS", "item": { "kind": "text", "text": "$item" } }]))).contains(&"P317"));
        assert!(codes(base(json!([{ "kind": "text", "text": "Costs $5" }]))).is_empty(), "a literal dollar is text");
        assert!(codes(base(json!([{ "kind": "button", "label": "$item", "test_id": "b-$n" }]))).contains(&"P305"));
        let rust = compose(&grid(json!({ "kind": "form_field", "label": "Plan $n", "control": { "kind": "text", "text": "$item" } })), &Options::default()).unwrap().rust;
        assert!(rust.contains("form_field(cx, format!(\"Plan {}\", i + 1)"), "{rust}");
        // The frozen holdout references and the shipped examples still render.
        for name in EXAMPLES {
            assert!(render(&example(name).unwrap()).is_ok(), "{name}");
        }
    }

    /// A small deterministic generator (xorshift, fixed seed) builds plans from every node kind and
    /// action, then mutates them. Every generated plan must validate and render the same twice with
    /// every test id present; every mutation must be refused with a code, never rendered.
    #[test]
    fn generated_plans_validate_render_deterministically_and_mutations_are_refused() {
        struct Rng(u64);
        impl Rng {
            fn next(&mut self) -> u64 {
                self.0 ^= self.0 << 13;
                self.0 ^= self.0 >> 7;
                self.0 ^= self.0 << 17;
                self.0
            }
            fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
                &items[(self.next() % items.len() as u64) as usize]
            }
        }
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        let mut accepted = 0;
        let mut refused: BTreeSet<&'static str> = BTreeSet::new();
        for round in 0..60 {
            let n_state = 1 + (rng.next() % 3) as usize;
            let states: Vec<Value> = (0..n_state)
                .map(|i| {
                    let (ty, init) = *rng.pick(&[("i32", "0"), ("String", "String::new()"), ("bool", "false"), ("u8", "1"), ("Vec<String>", "Vec::new()")]);
                    json!({ "name": format!("s{i}"), "type": ty, "initial": init })
                })
                .collect();
            let of = |ty: &str, states: &[Value]| -> Option<String> {
                states.iter().find(|s| s["type"] == ty).map(|s| s["name"].as_str().unwrap().to_string())
            };
            let mut children = vec![json!({ "kind": "text", "text": format!("Round {round}"), "style": rng.pick(STYLES).to_string(), "test_id": "title" })];
            let mut id = 0;
            let mut fresh = || {
                id += 1;
                format!("n{id}")
            };
            if let Some(s) = of("i32", &states) {
                children.push(json!({ "kind": "reactive_text", "format": "Count: {} {{literal}}", "reads": [s], "test_id": fresh() }));
                children.push(json!({ "kind": "button", "label": "Add", "variant": rng.pick(VARIANTS).to_string(), "test_id": fresh(),
                    "on_tap": [{ "update": { "state": s, "with": "*n += 1" } }, { "if": { "cond": format!("{s}.get_untracked() > 9"), "then": [{ "set": { "state": s, "value": "0" } }] } }] }));
                children.push(json!({ "kind": "show_when", "expr": format!("{s}.get() > 0"), "child": { "kind": "text", "text": "Positive", "test_id": fresh() } }));
            }
            if let Some(s) = of("String", &states) {
                children.push(json!({ "kind": "form_field", "label": "Name", "control": { "kind": "text_input", "state": s, "placeholder": "Jane", "test_id": fresh() } }));
            }
            if let Some(s) = of("bool", &states) {
                children.push(json!({ "kind": "toggle", "label": "Alerts", "state": s, "test_id": fresh() }));
            }
            if let Some(s) = of("u8", &states) {
                children.push(json!({ "kind": "stepper", "state": s, "min": 0, "max": 9 }));
            }
            if let Some(s) = of("Vec<String>", &states) {
                children.push(json!({ "kind": "column", "gap": rng.pick(GAPS).to_string(), "children": [{ "kind": "derived_rows", "derived": s, "count": 5 }] }));
            }
            children.push(json!({ "kind": "grid", "columns": [1, 2, 3], "items": "NAMES", "item": { "kind": "card", "test_id": "card-$n", "children": [{ "kind": "text", "text": "$item ({$n})" }] } }));
            children.push(json!({ "kind": "row", "children": [{ "kind": "spacer" }, { "kind": "button", "label": "Go", "test_id": fresh() }] }));
            let plan = json!({ "schema_version": 1, "screen": { "title": format!("Screen {round}") }, "gap": rng.pick(GAPS).to_string(),
                "constants": [{ "name": "NAMES", "type": "[&str; 2]", "value": "[\"A\", \"B\"]" }], "state": states, "children": children });
            let once = compose(&plan, &Options::default()).unwrap_or_else(|e| panic!("round {round}: {e:?}\n{plan}"));
            let twice = compose(&plan, &Options::default()).unwrap();
            assert_eq!(once.rust, twice.rust, "round {round}: not deterministic");
            for t in ["\"title\"", "format!(\"card-{}\", i + 1)", "format!(\"{} ({{{}}})\", item, i + 1)"] {
                assert!(once.rust.contains(t), "round {round}: {t} missing\n{}", once.rust);
            }
            assert!(!once.rust.contains("{literal}") || once.rust.contains("{{literal}}"), "round {round}: braces unescaped");
            accepted += 1;
            // Mutations: each must be refused with a code (a shape error counts as a refusal).
            let mutations: Vec<(&'static str, Value)> = vec![
                ("unknown field", { let mut p = plan.clone(); p["children"][0]["styl"] = json!("title"); p }),
                ("unknown kind", { let mut p = plan.clone(); p["children"][0]["kind"] = json!("label"); p }),
                ("duplicate id", { let mut p = plan.clone(); p["children"].as_array_mut().unwrap().push(json!({ "kind": "text", "text": "x", "test_id": "title" })); p }),
                ("cx in expr", { let mut p = plan.clone(); p["children"].as_array_mut().unwrap().push(json!({ "kind": "reactive_text", "expr": "cx.text(\"x\")" })); p }),
                ("unknown state", { let mut p = plan.clone(); p["children"].as_array_mut().unwrap().push(json!({ "kind": "toggle", "label": "x", "state": "nope" })); p }),
                ("bad format", { let mut p = plan.clone(); p["children"].as_array_mut().unwrap().push(json!({ "kind": "reactive_text", "format": "{name}", "reads": [] })); p }),
                ("reserved name", { let mut p = plan.clone(); p["state"].as_array_mut().unwrap().push(json!({ "name": "item", "type": "i32", "initial": "0" })); p }),
                ("grid id fixed", { let mut p = plan.clone(); p["children"].as_array_mut().unwrap().push(json!({ "kind": "grid", "columns": [1,1,1], "items": "NAMES", "item": { "kind": "text", "text": "$item", "test_id": "same" } })); p }),
            ];
            for (what, bad) in mutations {
                match compose(&bad, &Options::default()) {
                    Err(ComposeError::Invalid { problems }) => {
                        assert!(!problems.is_empty());
                        refused.insert(what);
                    }
                    Err(ComposeError::Shape { .. }) => {
                        refused.insert(what);
                    }
                    other => panic!("round {round}: mutation `{what}` was not refused: {other:?}"),
                }
            }
        }
        assert_eq!(accepted, 60);
        assert_eq!(refused.len(), 8, "{refused:?}");
    }

    #[test]
    fn a_refused_habit_names_the_knowledge_behind_it_with_its_status() {
        let mut plan = example("counter").unwrap();
        plan.children.push(Node::ReactiveText { format: None, reads: Vec::new(), expr: Some("cx.text(\"x\")".into()), style: None, test_id: None });
        let text = ComposeError::Invalid { problems: validate(&plan) }.to_string();
        assert!(text.contains("knowledge: 0034-local-model-failure-mechanisms [resolved-with-known-limitations]: scion knowledge show 0034-"), "{text}");
        let mut typed = example("signup_form").unwrap();
        typed.state[0].type_ = "i32".into();
        assert!(!ComposeError::Invalid { problems: validate(&typed) }.to_string().contains("knowledge:"));
    }

    #[test]
    fn writing_stays_inside_crates_and_keeps_files_it_did_not_write() {
        let root = std::env::temp_dir().join(format!("scion-compose-{}", std::process::id()));
        let rel = "crates/features/home/src/screens/home.rs";
        fs::create_dir_all(root.join("crates/features/home/src/screens")).unwrap();
        let rust = render(&example("counter").unwrap()).unwrap().rust;
        // A new file: created, with the marker, atomically (no temporary file left behind).
        assert_eq!(write_screen(&root, rel, &rust, false).unwrap().action, "create");
        let written = fs::read_to_string(root.join(rel)).unwrap();
        assert!(written.starts_with(MARKER) && written.ends_with(&rust));
        assert_eq!(fs::read_dir(root.join("crates/features/home/src/screens")).unwrap().count(), 1);
        // The same plan again: nothing to do.
        assert_eq!(write_screen(&root, rel, &rust, false).unwrap().action, "unchanged");
        // Another plan over a file this command wrote: updated, and the diff names the change.
        let score = render(&example("score").unwrap()).unwrap().rust;
        let (_, plan) = plan_write(&root, rel, &score).unwrap();
        assert_eq!(plan.action, "update");
        assert!(plan.diff.as_deref().unwrap().contains("+        app_bar(cx, \"Score\", theme);"), "{:?}", plan.diff);
        assert_eq!(write_screen(&root, rel, &score, false).unwrap().action, "update");
        // A hand edit after that: kept, unless forced.
        let mut edited = fs::read_to_string(root.join(rel)).unwrap();
        edited.push_str("// a developer's note\n");
        fs::write(root.join(rel), &edited).unwrap();
        let refused = write_screen(&root, rel, &rust, false).unwrap_err();
        assert!(refused.starts_with("P600"), "{refused}");
        assert_eq!(fs::read_to_string(root.join(rel)).unwrap(), edited, "the edited file is untouched");
        assert_eq!(write_screen(&root, rel, &rust, true).unwrap().action, "replace");
        // The home screen `scion new` wrote is replaced while nobody has edited it.
        let starter = include_str!("../templates/workspace/home_screen.rs").replace(crate::templates::APP_NAME_PLACEHOLDER, "my-app");
        fs::write(root.join(rel), &starter).unwrap();
        assert_eq!(plan_write(&root, rel, &rust).unwrap().1.action, "replace-starter");
        fs::write(root.join(rel), starter.replace("Reset", "Restart")).unwrap();
        assert!(write_screen(&root, rel, &rust, false).unwrap_err().starts_with("P600"));
        fs::write(root.join(rel), &starter).unwrap();
        assert_eq!(write_screen(&root, rel, &rust, false).unwrap().action, "replace-starter");
        // Any other file without the marker is a developer's.
        fs::write(root.join(rel), "use scion::prelude::*;\n").unwrap();
        assert!(write_screen(&root, rel, &rust, false).unwrap_err().starts_with("P600"));
        for bad in ["../x.rs", "/tmp/x.rs", "src/main.rs", "crates/features/home/Cargo.toml"] {
            assert!(write_screen(&root, bad, &rust, false).is_err(), "{bad}");
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_diff_is_a_unified_diff_of_the_lines() {
        let diff = unified_diff("x.rs", "a\nb\nc\n", "a\nB\nc\nd\n");
        assert_eq!(diff, "--- a/x.rs\n+++ b/x.rs\n@@ -1,3 +1,4 @@\n a\n-b\n+B\n c\n+d\n");
    }

    #[test]
    fn grid_items_substitute_the_element_and_its_position() {
        let mut r = Render { warnings: &mut Vec::new(), in_grid: true, types: Default::default() };
        assert_eq!(r.text("$item"), "item");
        assert_eq!(r.text("card-$n"), "format!(\"card-{}\", i + 1)");
        assert_eq!(r.text("$item ($n)"), "format!(\"{} ({})\", item, i + 1)");
        assert_eq!(r.text("plain"), "\"plain\"");
        r.in_grid = false;
        assert_eq!(r.text("card-$n"), "\"card-$n\"");
        let mut plan = example("counter").unwrap();
        plan.children.push(Node::Text { text: "$n".into(), style: None, test_id: None });
        assert!(validate(&plan).iter().any(|p| p.code == "P305"));
    }
}
