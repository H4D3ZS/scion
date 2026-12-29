//! Value types, operation tables and the pieces of generated Rust.

/// The type of a value in a plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ty {
    /// An integer type, by its Rust name.
    Int(&'static str),
    /// `f32` or `f64`.
    Float(&'static str),
    Bool,
    Text,
    OptText,
    OptIndex,
    /// `Option<f64>`: what parsing and dividing give. A derived may have it, a state may not.
    OptNum,
    List,
    /// A constant `[&str; N]`.
    Array(usize),
}

impl Ty {
    pub(super) fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "i32" => Self::Int("i32"),
            "i64" => Self::Int("i64"),
            "u8" => Self::Int("u8"),
            "u16" => Self::Int("u16"),
            "u32" => Self::Int("u32"),
            "u64" => Self::Int("u64"),
            "usize" => Self::Int("usize"),
            "f32" => Self::Float("f32"),
            "f64" => Self::Float("f64"),
            "bool" => Self::Bool,
            "String" => Self::Text,
            "Option<String>" => Self::OptText,
            "Option<usize>" => Self::OptIndex,
            "Option<f64>" => Self::OptNum,
            "Vec<String>" => Self::List,
            _ => return None,
        })
    }

    pub(super) fn name(self) -> String {
        match self {
            Self::Int(t) | Self::Float(t) => t.to_string(),
            Self::Bool => "bool".into(),
            Self::Text => "String".into(),
            Self::OptText => "Option<String>".into(),
            Self::OptIndex => "Option<usize>".into(),
            Self::OptNum => "Option<f64>".into(),
            Self::List => "Vec<String>".into(),
            Self::Array(n) => format!("[&str; {n}]"),
        }
    }

    pub(super) const fn number(self) -> bool {
        matches!(self, Self::Int(_) | Self::Float(_))
    }

    pub(super) const fn option(self) -> bool {
        matches!(self, Self::OptText | Self::OptIndex | Self::OptNum)
    }

    pub(super) const fn list(self) -> bool {
        matches!(self, Self::List | Self::Array(_))
    }
}

/// A typed Rust expression.
#[derive(Clone, Debug)]
pub(super) struct Val {
    pub(super) ty: Ty,
    /// An owned expression of that type. For a derived it may be several lines.
    pub(super) code: String,
    /// The signal it reads, when it is nothing but a read.
    pub(super) place: Option<String>,
    /// An expression that borrows it (`item` in a grid, a constant's name).
    pub(super) borrowed: Option<String>,
    /// A number literal, which takes the type of what it meets.
    pub(super) literal: Option<serde_json::Number>,
    /// Whether a method can be called on `code` without parentheses.
    pub(super) atom: bool,
    /// A float known to be whole.
    pub(super) whole: bool,
    /// Most elements a list can have, when known.
    pub(super) most: Option<usize>,
}

impl Val {
    pub(super) fn new(ty: Ty, code: impl Into<String>) -> Self {
        Self { ty, code: code.into(), place: None, borrowed: None, literal: None, atom: true, whole: false, most: None }
    }

    pub(super) fn compound(ty: Ty, code: impl Into<String>) -> Self {
        Self { atom: false, ..Self::new(ty, code) }
    }

    /// `code`, in parentheses when something follows it.
    pub(super) fn paren(&self) -> String {
        if self.atom { self.code.clone() } else { format!("({})", self.code) }
    }
}

/// The name and fields of a node, an action or a value operation. Validation and the generated JSON
/// Schema both read these tables.
#[derive(Clone, Copy, Debug)]
pub(super) struct Shape {
    pub(super) name: &'static str,
    pub(super) required: &'static [&'static str],
    pub(super) optional: &'static [&'static str],
}

const fn shape(name: &'static str, required: &'static [&'static str], optional: &'static [&'static str]) -> Shape {
    Shape { name, required, optional }
}

/// Operations that give a value. One whose only required field is `of` also takes the operand itself.
pub(super) const VALUES: &[Shape] = &[
    shape("len", &["of"], &[]),
    shape("chars", &["of"], &[]),
    shape("trimmed", &["of"], &[]),
    shape("decimals", &["of", "places"], &[]),
    shape("filter_contains", &["of", "query"], &[]),
    shape("lookup", &["in", "at"], &["or"]),
    shape("message_if", &["when", "text"], &[]),
    shape("parse_number", &["of"], &["positive"]),
    shape("round", &["of"], &[]),
];

/// Operations over a list of operands.
pub(super) const LISTS: &[&str] = &["add", "sub", "mul", "div", "or"];

/// Operations that give a `bool`.
pub(super) const CONDITIONS: &[Shape] = &[
    shape("is_blank", &["of"], &[]),
    shape("is_empty", &["of"], &[]),
    shape("is_some", &["of"], &[]),
    shape("equals", &["of", "value"], &[]),
    shape("less", &["of", "value"], &[]),
    shape("at_least", &["of", "value"], &[]),
    shape("contains", &["of", "value"], &[]),
    shape("passes", &["of"], &[]),
];

/// Conditions over a list of conditions.
pub(super) const JUNCTIONS: &[&str] = &["all", "any"];

/// Operations that change state. One whose only required field is `state` also takes the name.
pub(super) const ACTIONS: &[Shape] = &[
    shape("set", &["state", "value"], &[]),
    shape("increment", &["state"], &["by", "max"]),
    shape("decrement", &["state"], &["by", "min"]),
    shape("toggle", &["state"], &[]),
    shape("clear", &["state"], &[]),
    shape("keep_max", &["state", "of"], &[]),
    shape("push", &["state", "value"], &[]),
    shape("insert_unique", &["state", "value"], &[]),
    shape("select", &["state"], &["index"]),
    shape("haptic", &["style"], &[]),
];

/// The nodes of a version 2 plan.
pub(super) const NODES: &[Shape] = &[
    shape("text", &["text"], &["style", "test_id"]),
    shape("reactive_text", &[], &["template", "with", "value", "style", "test_id"]),
    shape("button", &["label"], &["variant", "test_id", "on_tap"]),
    shape("text_input", &["state"], &["placeholder", "label", "test_id"]),
    shape("form_field", &["label", "control"], &["error"]),
    shape("field", &["name", "label", "rules"], &["placeholder", "password", "test_id"]),
    shape("toggle", &["label", "state"], &["test_id"]),
    shape("stepper", &["state", "min", "max"], &[]),
    shape("card", &["children"], &["test_id"]),
    shape("column", &["children"], &["gap", "test_id"]),
    shape("row", &["children"], &["gap", "test_id"]),
    shape("spacer", &[], &[]),
    shape("grid", &["items", "item"], &["columns", "min_item_width"]),
    shape("show_when", &["when", "child"], &[]),
    shape("rows", &["of"], &["max", "style"]),
];

pub(super) fn find(table: &'static [Shape], name: &str) -> Option<Shape> {
    table.iter().copied().find(|s| s.name == name)
}

/// Every operation that can stand where a value does.
pub(super) fn value_names() -> Vec<String> {
    let mut all: Vec<String> = ["state", "text", "template", "if", "rust"].iter().map(ToString::to_string).collect();
    all.extend(VALUES.iter().map(|s| s.name.to_string()));
    all.extend(LISTS.iter().map(ToString::to_string));
    all.extend(condition_names());
    all
}

pub(super) fn condition_names() -> Vec<String> {
    CONDITIONS.iter().map(|s| s.name).chain(JUNCTIONS.iter().copied()).chain(["not"]).map(str::to_string).collect()
}

pub(super) fn action_names() -> Vec<String> {
    ACTIONS.iter().map(|s| s.name).chain(["if", "rust"]).map(str::to_string).collect()
}
