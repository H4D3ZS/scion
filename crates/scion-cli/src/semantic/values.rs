//! Values and conditions: each JSON operation becomes a typed Rust expression.

use std::collections::BTreeSet;

use serde_json::{Map, Value};

use super::source::{Seen, Source, Use};
use super::types::{CONDITIONS, JUNCTIONS, LISTS, Shape, Ty, VALUES, Val, condition_names, find, value_names};
use crate::compose::{Derived, Problem, Report, check_expr, placeholders, quote};

/// A derived already lowered.
pub(super) struct Known {
    pub(super) name: String,
    pub(super) ty: Ty,
    /// The states it depends on, through other deriveds too.
    pub(super) inputs: BTreeSet<String>,
    pub(super) most: Option<usize>,
}

/// The state of one lowering.
pub(super) struct Lower<'a> {
    pub(super) report: Report<'a>,
    pub(super) states: Vec<(String, Ty)>,
    /// First values written as a number.
    pub(super) first: Vec<(String, f64)>,
    /// Constants; `None` for one whose type is not a text array.
    pub(super) constants: Vec<(String, Option<Ty>)>,
    pub(super) deriveds: Vec<Known>,
    /// Names of every derived the plan declares, lowered or not.
    pub(super) declared: Vec<String>,
    /// Names of every `field` node, anywhere in the tree. Each is a `Field`, whose text is read
    /// through `.value`, and together they are the `form` that `passes` asks.
    pub(super) fields: Vec<String>,
    /// Whether a handler asks the form, which is the only thing that shows a field its message.
    pub(super) submitted: bool,
    /// What the plan's `derived` becomes, with the ones a node needed.
    pub(super) out: Vec<Derived>,
    /// Every name something reads or shows.
    pub(super) read: BTreeSet<String>,
    /// States the current derived reads.
    pub(super) inputs: BTreeSet<String>,
    pub(super) in_action: bool,
    pub(super) in_grid: bool,
    /// Whether the current value follows the grid item, so that no derived outside the grid can hold it.
    pub(super) of_item: bool,
    /// Whether no action comes after the current one.
    pub(super) last: bool,
    /// Whether this is the body of a derived, where a filter needs no derived of its own.
    pub(super) filter_here: bool,
    /// States the current handler already changed.
    pub(super) changed: BTreeSet<String>,
    /// Where the plan holds Rust that is not checked.
    pub(super) custom: Vec<String>,
    pub(super) warnings: Vec<String>,
}

/// The one key of an operation and its argument.
fn single(map: &Map<String, Value>) -> Option<(&str, &Value)> {
    let mut it = map.iter();
    match (it.next(), it.next()) {
        (Some((k, v)), None) => Some((k, v)),
        _ => None,
    }
}

impl Lower<'_> {
    pub(super) fn problem(&mut self, code: &'static str, field: Option<&'static str>, expected: impl Into<String>, fix: impl Into<String>) -> &mut Problem {
        self.report.push(code, field, expected, fix)
    }

    /// Runs `f` with the path one step deeper.
    pub(super) fn within<R>(&mut self, step: &str, f: impl FnOnce(&mut Self) -> R) -> R {
        let len = self.report.at.len();
        if !self.report.at.is_empty() && !step.starts_with('[') {
            self.report.at.push('.');
        }
        self.report.at.push_str(step);
        let out = f(self);
        self.report.at.truncate(len);
        out
    }

    pub(super) fn names(&self) -> Vec<String> {
        self.states
            .iter()
            .map(|(n, t)| format!("{n} ({})", t.name()))
            .chain(self.deriveds.iter().map(|d| format!("{} ({})", d.name, d.ty.name())))
            .chain(self.constants.iter().map(|(n, t)| t.map_or_else(|| n.clone(), |t| format!("{n} ({})", t.name()))))
            .chain(self.fields.iter().map(|n| format!("{n} (field)")))
            .collect()
    }

    pub(super) fn is_name(&self, name: &str) -> bool {
        self.states.iter().any(|(n, _)| n == name)
            || self.declared.iter().any(|n| n == name)
            || self.constants.iter().any(|(n, _)| n == name)
            || self.fields.iter().any(|n| n == name)
    }

    /// A closure argument no name of the plan uses.
    pub(super) fn arg(&self, base: &str) -> String {
        let mut name = base.to_string();
        while self.is_name(&name) {
            name.push('_');
        }
        name
    }

    const fn get(&self) -> &'static str {
        if self.in_action { ".get_untracked()" } else { ".get()" }
    }

    const fn with(&self) -> &'static str {
        if self.in_action { ".with_untracked" } else { ".with" }
    }

    /// `f` over a borrow of `v`: inside `.with` for a signal, directly otherwise.
    fn borrow(&self, v: &Val, f: impl FnOnce(&str) -> String) -> String {
        match (&v.place, &v.borrowed) {
            (Some(name), _) => {
                let arg = self.arg("v");
                format!("{name}{}(|{arg}| {})", self.with(), f(&arg))
            }
            (None, Some(b)) => f(b),
            (None, None) => f(&v.paren()),
        }
    }

    fn mismatch(&mut self, field: Option<&'static str>, want: &str, got: Ty) {
        let fix = match got {
            Ty::OptNum => "give it a value for when there is no number: `{ \"or\": [.., 0] }`",
            Ty::OptText => "give it a value for when it is empty: `{ \"or\": [.., \"\"] }`",
            Ty::OptIndex => "use `lookup` for the chosen item, or `is_some` to ask whether there is one",
            Ty::Int(_) | Ty::Float(_) if want == "String" => "write it with `template`, e.g. `{ \"template\": \"{x}\", \"with\": { \"x\": .. } }`",
            Ty::List | Ty::Array(_) => "use `len`, `is_empty` or `contains`, or show it with `rows`",
            _ => "use a value of that type",
        };
        self.problem("P701", field, format!("a `{want}`, not a `{}`", got.name()), fix);
    }

    /// Reads a name.
    pub(super) fn name(&mut self, name: &str) -> Option<Val> {
        if let Some(ty) = self.states.iter().find(|(n, _)| n == name).map(|(_, t)| *t) {
            self.read.insert(name.to_string());
            self.inputs.insert(name.to_string());
            return Some(Val { place: Some(name.to_string()), ..Val::new(ty, format!("{name}{}", self.get())) });
        }
        if self.fields.iter().any(|f| f == name) {
            self.read.insert(name.to_string());
            let place = format!("{name}.value");
            return Some(Val { place: Some(place.clone()), ..Val::new(Ty::Text, format!("{place}{}", self.get())) });
        }
        if let Some(at) = self.deriveds.iter().position(|d| d.name == name) {
            let (ty, inputs, most) = (self.deriveds[at].ty, self.deriveds[at].inputs.clone(), self.deriveds[at].most);
            self.read.insert(name.to_string());
            let stale: BTreeSet<String> = inputs.intersection(&self.changed).cloned().collect();
            if self.in_action && !stale.is_empty() {
                self.stale(name, &stale);
                return None;
            }
            self.inputs.extend(inputs);
            return Some(Val { place: Some(name.to_string()), most, ..Val::new(ty, format!("{name}{}", self.get())) });
        }
        if let Some(ty) = self.constants.iter().find(|(n, _)| n == name).map(|(_, t)| *t) {
            self.read.insert(name.to_string());
            let Some(ty) = ty else {
                self.problem("P702", None, format!("a constant array of texts; `{name}` is not one"), "read it in `{ \"rust\": \"..\" }`");
                return None;
            };
            let most = if let Ty::Array(n) = ty { Some(n) } else { None };
            return Some(Val { borrowed: Some(name.to_string()), most, ..Val::new(ty, name) });
        }
        if name == "$item" && !self.in_grid {
            self.problem("P305", None, "a name; `$item` exists only inside a grid `item`", "name a state, derived or constant");
            return None;
        }
        if name == "$item" {
            self.of_item = true;
            return Some(Val { borrowed: Some("item".into()), ..Val::new(Ty::Text, "item.to_string()") });
        }
        if self.declared.iter().any(|n| n == name) {
            self.problem("P708", None, format!("a derived declared earlier; `{name}` comes later in `derived`"), format!("move `{name}` above this one"));
            return None;
        }
        let names = self.names();
        self.problem("P702", None, format!("the name of a state, derived or constant; `{name}` is not declared"), format!("declare `{name}`, or use an existing name; for literal text write `{{ \"text\": \"{name}\" }}`"))
            .alternatives = names;
        None
    }

    /// Something an operation works on: a name, a number, `true`/`false` or an operation.
    pub(super) fn operand(&mut self, v: &Value) -> Option<Val> {
        match v {
            Value::String(name) => self.name(name),
            _ => self.value(v, None),
        }
    }

    /// A value: a literal, or an operation. `want` is the type it has to fit, when known.
    pub(super) fn value(&mut self, v: &Value, want: Option<Ty>) -> Option<Val> {
        let got = match v {
            Value::Null => match want {
                Some(t) if t.option() => return Some(Val::new(t, "None")),
                _ => {
                    self.problem("P701", None, want.map_or_else(|| "a value".to_string(), |t| format!("a `{}`", t.name())), "`null` is only for `Option` types; give a value");
                    return None;
                }
            },
            Value::Bool(b) => Val::new(Ty::Bool, b.to_string()),
            Value::Number(n) => self.number(n, want)?,
            Value::String(s) => match want {
                None | Some(Ty::Text | Ty::OptText) => {
                    if self.in_grid && s == "$item" {
                        self.name(s)?
                    } else if s == "$item" {
                        self.problem("P305", None, "a text without `$item`; it exists only inside a grid `item`", "use a state, or `{ \"text\": \"$item\" }` for the word itself");
                        return None;
                    } else if self.is_name(s) {
                        self.problem("P705", None, format!("a literal text or a reference; `{s}` is both a text and a declared name"), format!("write `{{ \"state\": \"{s}\" }}` to read it, or `{{ \"text\": \"{s}\" }}` for the word itself"));
                        return None;
                    } else {
                        self.literal_text(s)?
                    }
                }
                Some(_) => self.name(s)?,
            },
            Value::Array(items) => match want {
                None | Some(Ty::List) => {
                    let mut texts = Vec::new();
                    for item in items {
                        let Value::String(s) = item else {
                            self.problem("P701", None, "a list of literal texts", "write e.g. `[]` or `[\"Milk\"]`");
                            return None;
                        };
                        texts.push(format!("{}.to_string()", quote(s)));
                    }
                    let empty = if want.is_some() { "Vec::new()" } else { "Vec::<String>::new()" };
                    Val::new(Ty::List, if texts.is_empty() { empty.to_string() } else { format!("vec![{}]", texts.join(", ")) })
                }
                Some(t) => {
                    self.problem("P701", None, format!("a `{}`, not a list", t.name()), "give a single value");
                    return None;
                }
            },
            Value::Object(map) => self.operation(map, want)?,
        };
        match want {
            Some(t) => self.fit(got, t),
            None => Some(got),
        }
    }

    /// Literal text; one that names a state in braces was meant as a template.
    pub(super) fn literal_text(&mut self, s: &str) -> Option<Val> {
        self.no_holes(s, None)?;
        Some(Val { borrowed: Some(quote(s)), ..Val::new(Ty::Text, if s.is_empty() { "String::new()".to_string() } else { format!("{}.to_string()", quote(s)) }) })
    }

    /// Refuses text that names something of the plan in braces.
    pub(super) fn no_holes(&mut self, s: &str, field: Option<&'static str>) -> Option<()> {
        let hole = s.match_indices('{').find_map(|(at, _)| {
            let inner = &s[at + 1..];
            let inner = inner[..inner.find('}')?].trim();
            self.is_name(inner).then(|| inner.to_string())
        });
        if let Some(name) = hole {
            self.problem("P706", field, format!("fixed text; `{{{name}}}` is not filled in here"), "use a `template` where the text has to follow state");
            return None;
        }
        Some(())
    }

    fn number(&mut self, n: &serde_json::Number, want: Option<Ty>) -> Option<Val> {
        let ty = match want {
            Some(t) if t.number() => t,
            Some(Ty::OptIndex) => Ty::Int("usize"),
            Some(Ty::OptNum) => Ty::Float("f64"),
            Some(t) => {
                self.problem("P701", None, format!("a `{}`, not the number {n}", t.name()), "use a value of that type");
                return None;
            }
            None if n.is_f64() => Ty::Float("f64"),
            // For now: it takes the type of what it meets, and `settle` judges one that meets nothing.
            None => Ty::Int(if n.as_i64().is_none() { "u64" } else if n.as_i64().is_some_and(|v| i32::try_from(v).is_ok()) { "i32" } else { "i64" }),
        };
        let code = self.literal(n, ty)?;
        Some(Val { literal: Some(n.clone()), atom: !code.starts_with('-'), whole: n.as_f64().is_some_and(|v| v.fract() == 0.0), ..Val::new(ty, code) })
    }

    /// A bare number that got its type from nothing is an `i32`.
    pub(super) fn settle(&mut self, v: Val) -> Option<Val> {
        if v.literal.is_some() && matches!(v.ty, Ty::Int(_)) { self.fit(v, Ty::Int("i32")) } else { Some(v) }
    }

    /// A number literal written in type `ty`.
    fn literal(&mut self, n: &serde_json::Number, ty: Ty) -> Option<String> {
        let whole = n.as_i128().or_else(|| n.as_f64().filter(|v| v.fract() == 0.0 && v.abs() < 9e15).map(|v| v as i128));
        let range = |lo: i128, hi: i128| whole.filter(|v| (lo..=hi).contains(v)).map(|v| v.to_string());
        let code = match ty {
            Ty::Int("i32") => range(i32::MIN.into(), i32::MAX.into()),
            Ty::Int("i64") => range(i64::MIN.into(), i64::MAX.into()),
            Ty::Int("u8") => range(0, u8::MAX.into()),
            Ty::Int("u16") => range(0, u16::MAX.into()),
            Ty::Int("u32") => range(0, u32::MAX.into()),
            Ty::Int(_) => range(0, u64::MAX.into()),
            Ty::Float("f32") => n.as_f64().filter(|v| (*v as f32).is_finite()).map(|v| format!("{v:?}")),
            _ => n.as_f64().map(|v| format!("{v:?}")),
        };
        if code.is_none() {
            self.problem("P701", None, format!("a number that fits `{}`; {n} does not", ty.name()), "use a value in range, or give the state another number type");
        }
        code
    }

    /// Converts `v` to `want` where nothing can be lost, else reports the difference.
    pub(super) fn fit(&mut self, v: Val, want: Ty) -> Option<Val> {
        if v.ty == want {
            return Some(v);
        }
        // Into the type inside the `Option` first.
        if let (true, Some(inner)) = (v.ty.number(), match want {
            Ty::OptIndex => Some(Ty::Int("usize")),
            Ty::OptNum => Some(Ty::Float("f64")),
            _ => None,
        }) {
            let v = self.fit(v, inner)?;
            return Some(Val { whole: v.whole, ..Val::new(want, format!("Some({})", v.code)) });
        }
        if let (Some(n), true) = (&v.literal, want.number()) {
            let code = self.literal(&n.clone(), want)?;
            return Some(Val { ty: want, atom: !code.starts_with('-'), code, ..v });
        }
        Some(match (v.ty, want) {
            (Ty::Text, Ty::OptText) => Val::new(want, format!("Some({})", v.code)),
            (Ty::Int(from), Ty::Float(to)) => Val { whole: true, ..float_from(&v, from, to) },
            (Ty::Float(_), Ty::Float("f64")) => Val { whole: v.whole, ..Val::new(want, format!("f64::from({})", v.code)) },
            (Ty::Float(_), Ty::Float(to)) => Val { whole: v.whole, ..Val::compound(want, format!("{} as {to}", v.paren())) },
            (Ty::Float(_), Ty::Int(to)) if v.whole => Val::compound(want, format!("{} as {to}", v.paren())),
            (Ty::Int(from), Ty::Int(to)) if widens(from, to) => Val::new(want, format!("{to}::from({})", v.code)),
            (Ty::Int("usize" | "u64" | "u32" | "u16" | "u8"), Ty::Int(to)) => Val::new(want, format!("{to}::try_from({}).unwrap_or({to}::MAX)", v.code)),
            (Ty::Array(_), Ty::List) => Val { most: v.most, ..Val::new(want, format!("{}.iter().map(ToString::to_string).collect::<Vec<_>>()", v.code)) },
            (Ty::Float(_), Ty::Int(to)) => {
                self.problem("P701", None, format!("a whole `{to}`, not a `{}`", v.ty.name()), "put `round` around it");
                return None;
            }
            (from, _) => {
                self.mismatch(None, &want.name(), from);
                return None;
            }
        })
    }

    /// The fields of an operation, checked against its shape; a bare operand stands for `first`.
    pub(super) fn fields(&mut self, shape: Shape, arg: &Value, first: &'static str) -> Option<Map<String, Value>> {
        let bare = shape.required == [first];
        let map = match arg {
            Value::Object(map) if !bare || map.contains_key(first) => map.clone(),
            other if bare => return Some(Map::from_iter([(first.to_string(), other.clone())])),
            _ => {
                self.problem("P703", None, format!("an object with {}", list(shape.required)), format!("write `{}`", sample(shape)));
                return None;
            }
        };
        let mut ok = true;
        for key in map.keys() {
            if !shape.required.contains(&key.as_str()) && !shape.optional.contains(&key.as_str()) {
                ok = false;
                self.problem("P703", None, format!("only the fields of `{}`; `{key}` is not one", shape.name), format!("remove `{key}` or rename it")).alternatives =
                    shape.required.iter().chain(shape.optional).map(ToString::to_string).collect();
            }
        }
        for field in shape.required {
            if !map.contains_key(*field) {
                ok = false;
                self.problem("P703", Some(field), format!("`{}` to have `{field}`", shape.name), format!("write `{}`", sample(shape)));
            }
        }
        ok.then_some(map)
    }

    fn operation(&mut self, map: &Map<String, Value>, want: Option<Ty>) -> Option<Val> {
        if map.contains_key("rust") {
            return self.rust_value(map, want);
        }
        if map.contains_key("template") {
            return self.template_map(map);
        }
        if map.contains_key("if") {
            return self.choice(map, want);
        }
        let Some((op, arg)) = single(map) else {
            let keys: Vec<&str> = map.keys().map(String::as_str).collect();
            self.problem("P700", None, format!("an object with one operation as its key, not {}", list(&keys)), "nest one operation inside the other").alternatives = value_names();
            return None;
        };
        if op == "state" || op == "text" {
            let Value::String(s) = arg else {
                self.problem("P703", None, format!("`{op}` with a text"), format!("write `{{ \"{op}\": \"..\" }}`"));
                return None;
            };
            return if op == "state" { self.name(s) } else { self.literal_text(s) };
        }
        if op == "not" || JUNCTIONS.contains(&op) || find(CONDITIONS, op).is_some() {
            let code = self.condition(&Value::Object(map.clone()))?;
            return Some(Val::compound(Ty::Bool, code));
        }
        if LISTS.contains(&op) {
            return self.within(op, |l| l.operands(op, arg));
        }
        let Some(shape) = find(VALUES, op) else {
            self.problem("P700", None, format!("a supported operation; `{op}` is not one"), "use one of them, or `{ \"rust\": \"..\" }` for what they cannot say").alternatives = value_names();
            return None;
        };
        self.within(op, |l| {
            let f = l.fields(shape, arg, "of")?;
            match shape.name {
                "len" => l.len(&f["of"]),
                "chars" => {
                    let of = l.text(&f["of"], "of")?;
                    Some(Val::new(Ty::Int("usize"), l.borrow(&of, |v| format!("{v}.chars().count()"))))
                }
                "trimmed" => {
                    let of = l.text(&f["of"], "of")?;
                    Some(Val::new(Ty::Text, l.borrow(&of, |v| format!("{v}.trim().to_string()"))))
                }
                "decimals" => {
                    let (of, places) = l.decimals(&f)?;
                    Some(Val::new(Ty::Text, format!("format!(\"{{:.{places}}}\", {})", of.code)))
                }
                "filter_contains" => l.filter(&f),
                "lookup" => l.lookup(&f),
                "message_if" => {
                    let when = l.within("when", |l| l.condition(&f["when"]))?;
                    let text = l.within("text", |l| l.value(&f["text"], Some(Ty::Text)))?;
                    Some(Val::new(Ty::OptText, format!("{}.then(|| {})", receiver(&when), text.code)))
                }
                "parse_number" => l.parse_number(&f),
                _ => {
                    let of = l.within("of", |l| l.operand(&f["of"]))?;
                    match of.ty {
                        Ty::Float(_) if of.literal.is_some() => {
                            let typed = Val { code: format!("{}_{}", of.code, of.ty.name()), ..of };
                            Some(Val { whole: true, ..Val::new(typed.ty, format!("{}.round()", typed.paren())) })
                        },
                        Ty::Float(_) => Some(Val { whole: true, ..Val::new(of.ty, format!("{}.round()", of.paren())) }),
                        Ty::OptNum => Some(Val { whole: true, ..Val::new(of.ty, format!("{}.map(f64::round)", of.paren())) }),
                        Ty::Int(_) => Some(of),
                        t => {
                            l.mismatch(Some("of"), "number", t);
                            None
                        }
                    }
                }
            }
        })
    }

    /// An operand that has to be text.
    fn text(&mut self, v: &Value, field: &'static str) -> Option<Val> {
        let of = self.within(field, |l| l.operand(v))?;
        if of.ty != Ty::Text {
            self.mismatch(Some(field), "String", of.ty);
            return None;
        }
        Some(of)
    }

    fn len(&mut self, of: &Value) -> Option<Val> {
        let of = self.within("of", |l| l.operand(of))?;
        match of.ty {
            Ty::List => Some(Val::new(Ty::Int("usize"), of.place.as_ref().map_or_else(|| format!("{}.len()", of.paren()), |p| format!("{p}{}(Vec::len)", self.with())))),
            Ty::Array(_) => Some(Val::new(Ty::Int("usize"), format!("{}.len()", of.code))),
            Ty::Text => {
                self.problem("P701", Some("of"), "a list; for a text the operation is `chars`", "use `chars`");
                None
            }
            t => {
                self.mismatch(Some("of"), "Vec<String>", t);
                None
            }
        }
    }

    pub(super) fn decimals(&mut self, f: &Map<String, Value>) -> Option<(Val, u64)> {
        let of = self.within("of", |l| l.operand(&f["of"]))?;
        let places = f["places"].as_u64().filter(|p| *p <= 9);
        let Some(places) = places else {
            self.problem("P703", Some("places"), "a number of digits, 0 to 9", "write e.g. `\"places\": 2`");
            return None;
        };
        if !of.ty.number() {
            self.mismatch(Some("of"), "number", of.ty);
            return None;
        }
        let of = if matches!(of.ty, Ty::Int(_)) { self.fit(of, Ty::Float("f64"))? } else { of };
        Some((of, places))
    }

    /// Whether every element that contains the query, ignoring case and outer spaces.
    fn filter(&mut self, f: &Map<String, Value>) -> Option<Val> {
        let here = std::mem::replace(&mut self.filter_here, false);
        let inputs = std::mem::take(&mut self.inputs);
        let of = self.within("of", |l| l.operand(&f["of"]));
        let query = self.text(&f["query"], "query");
        let (of, query) = (of?, query?);
        if !of.ty.list() {
            self.mismatch(Some("of"), "Vec<String>", of.ty);
            return None;
        }
        let needle = self.borrow(&query, |v| format!("{v}.trim().to_lowercase()"));
        let (needle_name, arg) = (self.arg("needle"), self.arg("v"));
        let body = |list: &str, copy: &str| format!("{list}.iter().filter(|{arg}| {arg}.to_lowercase().contains(&{needle_name})).{copy}.collect::<Vec<_>>()");
        let found = if of.ty == Ty::List {
            let all = self.arg("all");
            of.place.as_ref().map_or_else(|| body(&of.paren(), "cloned()"), |p| format!("{p}{}(|{all}| {})", self.with(), body(&all, "cloned()")))
        } else {
            body(&of.code, "map(ToString::to_string)")
        };
        if self.in_grid && !here {
            self.problem("P709", None, "a name here; a filter needs a derived of its own, which a grid item cannot create", "add it to `derived` and use its name");
            return None;
        }
        let filtered = Val { most: of.most, ..Val::compound(Ty::List, format!("let {needle_name} = {needle};\n{found}")) };
        let found = if here { Some(filtered) } else { self.hoist(filtered, "found") };
        self.inputs.extend(inputs);
        found
    }

    /// Gives `v` a derived of its own, for what needs a signal rather than an expression.
    pub(super) fn hoist(&mut self, v: Val, base: &str) -> Option<Val> {
        if self.in_action || self.of_item {
            let (place, fix) = if self.in_action { ("an action cannot create", "add it to `derived` and use its name") } else { ("cannot follow the item of a grid", "leave `$item` and `$n` out of it") };
            self.problem("P709", None, format!("a name here; this operation needs a derived of its own, which {place}"), fix);
            return None;
        }
        let mut name = base.to_string();
        let mut i = 2;
        while self.is_name(&name) {
            name = format!("{base}_{i}");
            i += 1;
        }
        self.out.push(Derived { name: name.clone(), expr: v.code, type_: Some(v.ty.name()) });
        self.declared.push(name.clone());
        self.deriveds.push(Known { name: name.clone(), ty: v.ty, inputs: self.inputs.clone(), most: v.most });
        self.name(&name)
    }

    /// The element at a position, or `or` (empty text by default). Never panics.
    fn lookup(&mut self, f: &Map<String, Value>) -> Option<Val> {
        let from = self.within("in", |l| l.operand(&f["in"]))?;
        if !from.ty.list() {
            self.mismatch(Some("in"), "Vec<String>", from.ty);
            return None;
        }
        let at = self.within("at", |l| {
            let at = l.operand(&f["at"])?;
            if at.literal.is_some() { l.fit(at, Ty::Int("usize")) } else { Some(at) }
        })?;
        let index = match at.ty {
            Ty::OptIndex => at.code.clone(),
            Ty::Int("usize") => format!("Some({})", at.code),
            Ty::Int(_) => format!("usize::try_from({}).ok()", at.code),
            t => {
                self.problem("P701", Some("at"), format!("a position: an `Option<usize>` or a whole number, not a `{}`", t.name()), "use the state that `select` writes");
                return None;
            }
        };
        let arg = self.arg("at");
        let item = if let (Ty::List, Some(place)) = (from.ty, &from.place) {
            let all = self.arg("all");
            format!("{place}{}(|{all}| {index}.and_then(|{arg}| {all}.get({arg})).cloned())", self.with())
        } else if from.ty == Ty::List {
            format!("{index}.and_then(|{arg}| {}.get({arg}).cloned())", from.paren())
        } else {
            format!("{index}.and_then(|{arg}| {}.get({arg})).map(ToString::to_string)", from.paren())
        };
        let or = match f.get("or") {
            Some(v) => self.within("or", |l| l.value(v, Some(Ty::Text)))?.code,
            None => "String::new()".to_string(),
        };
        Some(Val::new(Ty::Text, format!("{item}.{}", unwrap_or(&or, true))))
    }

    fn parse_number(&mut self, f: &Map<String, Value>) -> Option<Val> {
        let of = self.text(&f["of"], "of")?;
        let positive = match f.get("positive") {
            None => false,
            Some(Value::Bool(b)) => *b,
            Some(_) => {
                self.problem("P703", Some("positive"), "`true` or `false`", "write `\"positive\": true` to refuse zero and below");
                return None;
            }
        };
        let arg = self.arg("x");
        let test = if positive { format!("{arg}.is_finite() && *{arg} > 0.0") } else { format!("{arg}.is_finite()") };
        Some(Val::new(Ty::OptNum, self.borrow(&of, |v| format!("{v}.trim().parse::<f64>().ok().filter(|{arg}| {test})"))))
    }

    /// `add`, `sub`, `mul`, `div` and `or`.
    fn operands(&mut self, op: &str, arg: &Value) -> Option<Val> {
        let items = match arg {
            Value::Array(items) if items.len() >= 2 && (op != "or" || items.len() == 2) => items,
            _ => {
                let want = if op == "or" { "exactly two operands: what may be missing, and what to use then" } else { "a list of at least two operands" };
                self.problem("P703", None, want, format!("write `{{ \"{op}\": [\"name\", 1] }}`"));
                return None;
            }
        };
        if op == "or" {
            let of = self.within("[0]", |l| l.operand(&items[0]))?;
            let inner = match of.ty {
                Ty::OptNum => Ty::Float("f64"),
                Ty::OptText => Ty::Text,
                Ty::OptIndex => Ty::Int("usize"),
                t => {
                    self.within("[1]", |l| l.value(&items[1], Some(t)))?;
                    self.warnings.push(format!("{}: a `{}` is never missing, so the fallback of `or` is never used", self.report.at, t.name()));
                    return Some(of);
                }
            };
            let fallback = self.within("[1]", |l| l.value(&items[1], Some(inner)))?;
            let whole = of.whole && fallback.whole;
            return Some(Val { whole, ..Val::new(inner, format!("{}.{}", of.paren(), unwrap_or(&fallback.code, fallback.literal.is_none()))) });
        }
        let mut vals = Vec::new();
        for (i, item) in items.iter().enumerate() {
            let v = self.within(&format!("[{i}]"), |l| {
                let v = l.operand(item)?;
                if v.ty.number() || v.ty == Ty::OptNum {
                    Some(v)
                } else {
                    l.mismatch(None, "number", v.ty);
                    None
                }
            })?;
            vals.push(v);
        }
        // What a guarded division gives is an `Option<f64>`, whatever it divides.
        let guarded = op == "div" && vals.iter().skip(1).any(|v| v.literal.is_none());
        let ty = if guarded { Ty::Float("f64") } else { common(op, &vals) };
        // `(1.5 * 2.0).round()` has no type of its own; one typed number settles it.
        let bare = matches!(ty, Ty::Float(_)) && vals.iter().all(|v| v.literal.is_some());
        let mut vals = vals.into_iter().enumerate();
        let (_, first) = vals.next()?;
        let mut left = self.numeric(first, ty)?;
        if bare {
            left.code = format!("{}_{}", left.code, ty.name());
        }
        for (i, right) in vals {
            if op == "div" && right.literal.as_ref().and_then(serde_json::Number::as_f64) == Some(0.0) {
                self.problem("P701", None, format!("a divisor that is not zero (operand {i})"), "divide by something else");
                return None;
            }
            let right = self.numeric(right, ty)?;
            left = self.combine(op, &left, &right, ty);
        }
        Some(left)
    }

    fn numeric(&mut self, v: Val, ty: Ty) -> Option<Val> {
        if v.ty == Ty::OptNum {
            return Some(v);
        }
        let ty_name = ty.name();
        let mut v = self.fit(v, ty)?;
        // `1.saturating_add(..)` has no type of its own.
        if matches!(ty, Ty::Int(_)) && v.literal.is_some() {
            v.code = format!("{}_{ty_name}", v.code);
        }
        Some(v)
    }

    fn combine(&self, op: &str, a: &Val, b: &Val, ty: Ty) -> Val {
        if let Ty::Int(_) = ty {
            let name = match op {
                "add" => "saturating_add",
                "sub" => "saturating_sub",
                _ => "saturating_mul",
            };
            return Val::new(ty, format!("{}.{name}({})", a.paren(), b.code));
        }
        let sign = match op {
            "add" => "+",
            "sub" => "-",
            "mul" => "*",
            _ => "/",
        };
        let (x, y) = (self.arg("x"), self.arg("y"));
        let left = if a.ty == Ty::OptNum { x.clone() } else { a.paren() };
        let right = if b.ty == Ty::OptNum { y.clone() } else { b.paren() };
        // Dividing by something that can be zero gives no number rather than `inf`.
        let guarded = op == "div" && b.literal.is_none();
        let result = if guarded { format!("({right} != 0.0).then(|| {left} / {right})") } else { format!("{left} {sign} {right}") };
        let then = if guarded { "and_then" } else { "map" };
        match (a.ty == Ty::OptNum, b.ty == Ty::OptNum) {
            (false, false) if guarded => Val::new(Ty::OptNum, result),
            (false, false) => Val { whole: op != "div" && a.whole && b.whole, ..Val::compound(ty, result) },
            (true, false) => Val::new(Ty::OptNum, format!("{}.{then}(|{x}| {result})", a.paren())),
            (false, true) => Val::new(Ty::OptNum, format!("{}.{then}(|{y}| {result})", b.paren())),
            (true, true) => Val::new(Ty::OptNum, format!("{}.zip({}).{then}(|({x}, {y})| {result})", a.paren(), b.code)),
        }
    }

    fn choice(&mut self, map: &Map<String, Value>, want: Option<Ty>) -> Option<Val> {
        if map.len() != 3 || !map.contains_key("then") || !map.contains_key("else") {
            self.problem("P703", None, "`if`, `then` and `else`, and nothing else; a value needs both branches", "write `{ \"if\": .., \"then\": .., \"else\": .. }`");
            return None;
        }
        let when = self.within("if", |l| l.condition(&map["if"]))?;
        let a = self.within("then", |l| l.value(&map["then"], want))?;
        let a = if want.is_none() { self.within("then", |l| l.settle(a))? } else { a };
        let b = self.within("else", |l| l.value(&map["else"], Some(a.ty)))?;
        // Two bare numbers leave the `if` without a type, and then no method can be called on it.
        let then = if a.literal.is_some() && b.literal.is_some() { format!("{}_{}", a.code, a.ty.name()) } else { a.code };
        Some(Val { whole: a.whole && b.whole, ..Val::compound(a.ty, format!("if {when} {{ {} }} else {{ {} }}", then, b.code)) })
    }

    /// Marked Rust. The compiler checks its type where it is placed.
    fn rust_value(&mut self, map: &Map<String, Value>, want: Option<Ty>) -> Option<Val> {
        let ok = map.keys().all(|k| k == "rust" || k == "type");
        let declared = map.get("type").and_then(Value::as_str);
        let (Some(rust), true) = (map["rust"].as_str(), ok && declared.is_some() == map.contains_key("type")) else {
            self.problem("P703", None, "`rust` with the source as text, and optionally `type`", "write `{ \"rust\": \"..\", \"type\": \"i32\" }`");
            return None;
        };
        let ty = match (declared.map(Ty::parse), want) {
            (Some(Some(t)), _) => t,
            (None, Some(t)) => t,
            _ => {
                self.problem("P704", Some("type"), "the type of the Rust expression, one a state can have or `Option<f64>`", "add `\"type\": \"i32\"` beside `rust`");
                return None;
            }
        };
        let source = self.rust(rust, false)?;
        let placed = source.placed();
        // Statements need a block. The type is written down, so a wrong one does not compile.
        let placed = if source.statements() { format!("{{ {placed} }}") } else { placed };
        Some(Val::compound(ty, format!("{{ let value: {} = {placed}; value }}", ty.name())))
    }

    /// Records and checks a piece of custom Rust.
    pub(super) fn rust<'r>(&mut self, rust: &'r str, action: bool) -> Option<Source<'r>> {
        let before = self.report.problems.len();
        self.custom.push(self.report.at.clone());
        let source = match Source::new(rust) {
            Ok(source) => source,
            Err(want) => {
                self.problem("P506", Some("rust"), want, "correct the source; it is placed inside generated code");
                return None;
            }
        };
        // What follows a `;` is judged below.
        check_expr(&mut self.report, "rust", &source.joined().replace(';', " "), self.in_action);
        if !action && self.report.problems.len() == before && source.ends_without_value() {
            self.problem("P504", Some("rust"), "source that ends with its value, not with a `;` or a `let`", "drop the `;`, or end with the value");
        }
        if source.has("return") && !(action && self.last) {
            self.problem("P506", Some("rust"), "source without `return`, which would leave the generated code around it too", "use `if` and `else`");
        }
        self.of_item |= self.in_grid && (source.has("item") || source.has("i"));
        self.signals(&source, action);
        (self.report.problems.len() == before).then_some(source)
    }

    /// What custom Rust reads and changes.
    fn signals(&mut self, source: &Source<'_>, action: bool) {
        let mut writes: Vec<(String, Seen)> = Vec::new();
        for name in self.states.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>() {
            for seen in source.uses(&name) {
                if seen.how == Use::Write && !action {
                    self.problem("P507", Some("rust"), format!("a value; this changes `{name}`"), "change state in an action");
                }
                if seen.how != Use::Write {
                    self.read.insert(name.clone());
                    self.inputs.insert(name.clone());
                }
                if seen.how != Use::Read {
                    writes.push((name.clone(), seen));
                }
            }
        }
        for at in 0..self.deriveds.len() {
            let (name, inputs) = (self.deriveds[at].name.clone(), self.deriveds[at].inputs.clone());
            for seen in source.uses(&name) {
                if seen.how == Use::Write {
                    self.problem("P507", Some("rust"), format!("a change of a state; `{name}` is a derived, which is computed"), "change the states it is computed from");
                    continue;
                }
                self.read.insert(name.clone());
                self.inputs.extend(inputs.iter().cloned());
                let written = writes.iter().filter(|(_, w)| source.after(seen, *w)).map(|(n, _)| n);
                let stale: BTreeSet<String> = self.changed.iter().chain(written).filter(|n| inputs.contains(*n)).cloned().collect();
                if self.in_action && !stale.is_empty() {
                    self.stale(&name, &stale);
                    break;
                }
            }
        }
        for name in self.declared.iter().chain(self.constants.iter().map(|(n, _)| n)) {
            if source.has(name) {
                self.read.insert(name.clone());
            }
        }
        if self.in_action {
            self.changed.extend(writes.into_iter().map(|(n, _)| n));
        }
    }

    /// Refuses to read derived `name` in a handler that already changed what it is computed from.
    fn stale(&mut self, name: &str, changed: &BTreeSet<String>) {
        let changed = changed.iter().map(String::as_str).collect::<Vec<_>>().join("`, `");
        self.problem(
            "P708",
            None,
            format!("a value that is current; `{name}` is computed from `{changed}`, which this handler already changed, and is only recomputed afterwards"),
            format!("read `{name}` before changing `{changed}`, or compute it here from the states"),
        );
    }

    /// A Rust `bool` expression.
    pub(super) fn condition(&mut self, v: &Value) -> Option<String> {
        let bool_value = |l: &mut Self, val: Option<Val>| {
            let val = val?;
            if val.ty == Ty::Bool {
                return Some(val.code);
            }
            l.problem("P701", None, format!("a condition; this is a `{}`", val.ty.name()), "ask something about it, e.g. `is_blank`, `equals` or `at_least`").alternatives = condition_names();
            None
        };
        let map = match v {
            Value::Object(map) => map,
            other => {
                let val = self.operand(other);
                return bool_value(self, val);
            }
        };
        let Some((op, arg)) = single(map).filter(|(op, _)| *op == "not" || JUNCTIONS.contains(op) || find(CONDITIONS, op).is_some()) else {
            let val = self.operation(map, Some(Ty::Bool));
            return bool_value(self, val);
        };
        if op == "not" {
            let inner = self.within("not", |l| l.condition(arg))?;
            return Some(negate(&inner));
        }
        if JUNCTIONS.contains(&op) {
            let Some(items) = arg.as_array().filter(|a| !a.is_empty()) else {
                self.problem("P703", None, format!("`{op}` with a list of conditions"), format!("write `{{ \"{op}\": [.., ..] }}`"));
                return None;
            };
            let mut parts = Vec::new();
            for (i, item) in items.iter().enumerate() {
                let part = self.within(&format!("{op}[{i}]"), |l| l.condition(item));
                parts.push(part.map(|p| if tight(&p) { p } else { format!("({p})") }));
            }
            let parts: Option<Vec<String>> = parts.into_iter().collect();
            return Some(parts?.join(if op == "all" { " && " } else { " || " }));
        }
        if op == "passes" {
            return self.within(op, |l| l.passes(arg));
        }
        let shape = find(CONDITIONS, op)?;
        self.within(op, |l| {
            let f = l.fields(shape, arg, "of")?;
            let of = l.within("of", |l| l.operand(&f["of"]))?;
            match shape.name {
                "is_blank" if of.ty == Ty::Text => Some(l.borrow(&of, |v| format!("{v}.trim().is_empty()"))),
                "is_empty" if of.ty == Ty::Text => Some(l.borrow(&of, |v| format!("{v}.is_empty()"))),
                "is_empty" if of.ty == Ty::List => Some(of.place.as_ref().map_or_else(|| format!("{}.is_empty()", of.paren()), |p| format!("{p}{}(Vec::is_empty)", l.with()))),
                "is_empty" if of.ty.list() => Some(format!("{}.is_empty()", of.code)),
                "is_some" if of.ty.option() => Some(of.place.as_ref().map_or_else(|| format!("{}.is_some()", of.paren()), |p| format!("{p}{}(Option::is_some)", l.with()))),
                "is_blank" | "is_empty" | "is_some" => {
                    let want = match shape.name {
                        "is_blank" => "String",
                        "is_empty" => "String or list",
                        _ => "value that may be missing",
                    };
                    l.problem("P701", Some("of"), format!("a {want}, not a `{}`", of.ty.name()), if of.ty.option() { "use `is_some`, with `not` for the opposite" } else { "use a condition that fits its type, e.g. `equals`" });
                    None
                }
                "contains" => l.contains(&of, &f["value"]),
                "equals" => l.equals(&of, &f["value"]),
                _ => l.compare(shape.name, of, &f["value"]),
            }
        })
    }

    /// `{ "passes": "form" }`: every field checks its own rules and the ones that fail show their
    /// message. It changes what is on the screen, so it belongs in a handler and nowhere else.
    fn passes(&mut self, arg: &Value) -> Option<String> {
        if self.fields.is_empty() {
            self.problem("P702", Some("of"), "a screen with a `field`; this one has none", "add a `field` with its rules, or ask about a state instead");
            return None;
        }
        if arg.as_str() != Some("form") {
            self.problem("P703", Some("of"), "`form`, the fields of this screen taken together", "write `{ \"passes\": \"form\" }`");
            return None;
        }
        if !self.in_action {
            self.problem("P709", None, "a condition that only asks; `passes` also shows each failed field its message", "put it in an `on_tap`, and read the fields themselves here");
            return None;
        }
        self.submitted = true;
        Some("form.submit()".into())
    }

    fn contains(&mut self, of: &Val, value: &Value) -> Option<String> {
        if of.ty != Ty::Text && !of.ty.list() {
            self.mismatch(Some("of"), "String or list", of.ty);
            return None;
        }
        let value = self.within("value", |l| l.value(value, Some(Ty::Text)))?;
        let borrowed = value.borrowed.clone();
        Some(match of.ty {
            Ty::Text => self.borrow(of, |v| format!("{v}.contains({})", borrowed.unwrap_or_else(|| format!("&{}", value.paren())))),
            _ => {
                let arg = self.arg("e");
                let rhs = borrowed.unwrap_or_else(|| value.paren());
                self.borrow(of, |v| format!("{v}.iter().any(|{arg}| *{arg} == {rhs})"))
            }
        })
    }

    fn equals(&mut self, of: &Val, value: &Value) -> Option<String> {
        if value.is_null() && of.ty.option() {
            return Some(format!("{}.is_none()", of.paren()));
        }
        match of.ty {
            Ty::Text => {
                let value = self.within("value", |l| l.value(value, Some(Ty::Text)))?;
                if let Some(rhs) = &value.borrowed {
                    return Some(self.borrow(of, |v| format!("{v} == {rhs}")));
                }
                Some(format!("{} == {}", of.borrowed.clone().unwrap_or_else(|| of.paren()), value.paren()))
            }
            Ty::OptText | Ty::OptIndex => {
                let value = self.within("value", |l| l.value(value, Some(of.ty)))?;
                Some(format!("{} == {}", of.paren(), value.paren()))
            }
            Ty::Bool => match value {
                Value::Bool(true) => Some(of.code.clone()),
                Value::Bool(false) => Some(negate(&of.code)),
                other => {
                    let value = self.within("value", |l| l.value(other, Some(Ty::Bool)))?;
                    Some(format!("{} == {}", of.paren(), value.paren()))
                }
            },
            Ty::List | Ty::Array(_) => {
                self.mismatch(Some("of"), "single value", of.ty);
                None
            }
            _ => self.compare("equals", of.clone(), value),
        }
    }

    /// `equals`, `less` and `at_least` between numbers. A missing number never satisfies them.
    fn compare(&mut self, op: &str, of: Val, value: &Value) -> Option<String> {
        let sign = match op {
            "equals" => "==",
            "less" => "<",
            _ => ">=",
        };
        if !of.ty.number() && of.ty != Ty::OptNum {
            self.mismatch(Some("of"), "number", of.ty);
            return None;
        }
        let value = self.within("value", |l| {
            let v = l.operand(value)?;
            if v.ty.number() {
                return Some(v);
            }
            l.mismatch(None, "number", v.ty);
            None
        })?;
        if of.ty == Ty::OptNum {
            let arg = self.arg("x");
            let value = self.fit(value, Ty::Float("f64"))?;
            return Some(format!("{}.is_some_and(|{arg}| {arg} {sign} {})", of.paren(), value.paren()));
        }
        let pair = [of, value];
        let ty = common(op, &pair);
        let [of, value] = pair;
        let (of, value) = (self.fit(of, ty)?, self.fit(value, ty)?);
        // `x as i64 < y` would read as a generic argument.
        Some(format!("{} {sign} {}", of.paren(), value.paren()))
    }

    fn template_map(&mut self, map: &Map<String, Value>) -> Option<Val> {
        let empty = Map::new();
        let with = match map.get("with") {
            None => &empty,
            Some(Value::Object(w)) => w,
            Some(_) => {
                self.problem("P703", Some("with"), "an object from hole name to value", "write `\"with\": { \"count\": { \"len\": \"items\" } }`");
                return None;
            }
        };
        let (Some(template), true) = (map["template"].as_str(), map.keys().all(|k| k == "template" || k == "with")) else {
            self.problem("P703", None, "`template` with a text, and optionally `with`", "write `{ \"template\": \"{count} items\", \"with\": { \"count\": { \"len\": \"items\" } } }`");
            return None;
        };
        self.template(template, with)
    }

    /// Text with `{name}` holes. A hole is filled from `with`, or by the state or derived it names.
    pub(super) fn template(&mut self, template: &str, with: &Map<String, Value>) -> Option<Val> {
        if !self.in_grid && !placeholders(template).is_empty() {
            self.problem("P305", Some("template"), "a template without `$item` or `$n`; they exist only inside a grid `item`", "use `{name}` holes");
            return None;
        }
        let mut fmt = String::new();
        let mut args: Vec<Val> = Vec::new();
        let mut used: BTreeSet<&str> = BTreeSet::new();
        let mut rest = template;
        let mut ok = true;
        while let Some(at) = rest.find(['{', '}', '$']) {
            fmt.push_str(&rest[..at]);
            let tail = &rest[at..];
            if tail.starts_with("{{") || tail.starts_with("}}") {
                fmt.push_str(&tail[..2]);
                rest = &tail[2..];
                continue;
            }
            if let Some(after) = tail.strip_prefix('$') {
                let word = [("item", "item"), ("n", "i + 1")].into_iter().find(|(w, _)| {
                    self.in_grid && after.strip_prefix(w).is_some_and(|t| !t.starts_with(|c: char| c.is_alphanumeric() || c == '_'))
                });
                if let Some((w, code)) = word {
                    self.of_item = true;
                    fmt.push_str("{}");
                    args.push(Val::new(Ty::Text, code));
                    rest = &after[w.len()..];
                } else {
                    fmt.push('$');
                    rest = after;
                }
                continue;
            }
            let Some(end) = tail.find('}').filter(|_| tail.starts_with('{')) else {
                self.problem("P706", Some("template"), "every `{` closed by a `}`", "write `{{` and `}}` for literal braces");
                return None;
            };
            rest = &tail[end + 1..];
            let (name, places) = match tail[1..end].split_once(":.") {
                Some((name, places)) => (name.trim(), Some(places)),
                None => (tail[1..end].trim(), None),
            };
            match self.hole(name, places, with) {
                Some((val, places)) => {
                    used.extend(with.get_key_value(name).map(|(k, _)| k.as_str()));
                    fmt.push_str(&places.map_or_else(|| "{}".to_string(), |p| format!("{{:.{p}}}")));
                    args.push(val);
                }
                None => ok = false,
            }
        }
        fmt.push_str(rest);
        if ok {
            for key in with.keys().filter(|k| !used.contains(k.as_str())) {
                ok = false;
                self.problem("P706", Some("with"), format!("only names the template uses; `{{{key}}}` is not in it"), format!("put `{{{key}}}` in the template, or remove it from `with`"));
            }
        }
        if !ok {
            return None;
        }
        if args.is_empty() {
            let text = fmt.replace("{{", "{").replace("}}", "}");
            return Some(Val { borrowed: Some(quote(&text)), ..Val::new(Ty::Text, format!("{}.to_string()", quote(&text))) });
        }
        if let ([one], "{}") = (&args[..], fmt.as_str())
            && one.place.is_some()
            && one.ty == Ty::Text
        {
            return Some(one.clone());
        }
        let codes: Vec<&str> = args.iter().map(|a| a.code.as_str()).collect();
        Some(Val::new(Ty::Text, format!("format!({}, {})", quote(&fmt), codes.join(", "))))
    }

    fn hole(&mut self, name: &str, places: Option<&str>, with: &Map<String, Value>) -> Option<(Val, Option<u64>)> {
        let mut digits = None;
        if let Some(p) = places {
            digits = p.parse::<u64>().ok().filter(|p| *p <= 9);
            if digits.is_none() {
                self.problem("P706", Some("template"), format!("`{{name}}` or `{{name:.2}}`; `:.{p}` is not a number of digits"), "write the digits after `:.`");
                return None;
            }
        }
        let val = match with.get(name) {
            // Digits belong in the format string rather than in a nested `format!`.
            Some(Value::Object(m)) if digits.is_none() && m.len() == 1 && m.contains_key("decimals") => {
                let (val, places) = self.within(&format!("with.{name}.decimals"), |l| {
                    let f = l.fields(find(VALUES, "decimals")?, &m["decimals"], "of")?;
                    l.decimals(&f)
                })?;
                digits = Some(places);
                val
            }
            Some(v) => self.within(&format!("with.{name}"), |l| {
                let v = l.operand(v)?;
                l.settle(v)
            })?,
            None if self.is_name(name) => self.name(name)?,
            None => {
                let names = self.names();
                self.problem("P706", Some("with"), format!("a value for `{{{name}}}`; it is neither in `with` nor a declared name"), format!("add `\"{name}\": ..` to `with`")).alternatives = names;
                return None;
            }
        };
        let shown = val.ty.number() || matches!(val.ty, Ty::Text | Ty::Bool);
        if !shown || (digits.is_some() && !val.ty.number()) {
            self.within(&format!("with.{name}"), |l| l.mismatch(None, if digits.is_some() { "number" } else { "text or number" }, val.ty));
            return None;
        }
        let val = if digits.is_some() && matches!(val.ty, Ty::Int(_)) { self.fit(val, Ty::Float("f64"))? } else { val };
        Some((val, digits))
    }
}

/// The type arithmetic or a comparison happens in, whatever the order of the operands.
fn common(op: &str, vals: &[Val]) -> Ty {
    let double = Ty::Float("f64");
    let fractional = vals.iter().any(|v| v.literal.as_ref().is_some_and(serde_json::Number::is_f64));
    let mut typed = vals.iter().filter(|v| v.literal.is_none()).map(|v| v.ty);
    let Some(first) = typed.next() else { return double };
    let mut same = true;
    let mut whole = matches!(first, Ty::Int(_));
    for ty in typed {
        same &= ty == first;
        whole &= matches!(ty, Ty::Int(_));
    }
    match first {
        Ty::Int(_) if whole && (op == "div" || fractional) => double,
        Ty::Int(_) if whole && !same => Ty::Int("i64"),
        Ty::Int(_) | Ty::Float(_) if same => first,
        _ => double,
    }
}

fn float_from(v: &Val, from: &str, to: &'static str) -> Val {
    let exact = matches!((from, to), ("i32" | "u8" | "u16" | "u32", "f64") | ("u8" | "u16", "f32"));
    if exact { Val::new(Ty::Float(to), format!("{to}::from({})", v.code)) } else { Val::compound(Ty::Float(to), format!("{} as {to}", v.paren())) }
}

fn widens(from: &str, to: &str) -> bool {
    matches!(
        (from, to),
        ("u8", "u16" | "u32" | "u64" | "i32" | "i64" | "usize") | ("u16", "u32" | "u64" | "i32" | "i64" | "usize") | ("u32", "u64" | "i64") | ("i32", "i64")
    )
}

fn unwrap_or(code: &str, lazy: bool) -> String {
    if code == "String::new()" {
        "unwrap_or_default()".to_string()
    } else if lazy {
        format!("unwrap_or_else(|| {code})")
    } else {
        format!("unwrap_or({code})")
    }
}

/// Whether a condition can stand beside `&&`, `||` or `!` without parentheses changing nothing but looks.
fn tight(code: &str) -> bool {
    !code.contains("&&") && !code.contains("||") && !code.contains(" else ") && !code.starts_with('{')
}

/// Whether a method or `!` can be put on a condition as it is. Unsure means no.
fn simple(code: &str) -> bool {
    let shape = code.ends_with(')') || code.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '.'));
    shape && !code.starts_with('!') && ![" == ", " < ", " >= ", "&&", "||", " else "].iter().any(|s| code.contains(s))
}

fn receiver(code: &str) -> String {
    if simple(code) { code.to_string() } else { format!("({code})") }
}

fn negate(code: &str) -> String {
    match code.strip_prefix('!') {
        Some(inner) if simple(inner) => inner.to_string(),
        _ => format!("!{}", receiver(code)),
    }
}

pub(super) fn list(names: &[&str]) -> String {
    if names.is_empty() { "no fields".to_string() } else { names.iter().map(|n| format!("`{n}`")).collect::<Vec<_>>().join(", ") }
}

fn sample(shape: Shape) -> String {
    let fields: Vec<String> = shape.required.iter().map(|f| format!("\"{f}\": ..")).collect();
    format!("{{ \"{}\": {{ {} }} }}", shape.name, fields.join(", "))
}
