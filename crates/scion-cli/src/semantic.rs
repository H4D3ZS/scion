//! Semantic Compose: version 2 plans, where values, conditions and updates are typed operations
//! instead of strings of Rust.
//!
//! A plan is lowered to the version 1 [`Plan`] and rendered by the same code, so both versions give
//! the same plain Rust that the project owns. Nothing here runs in an application. Rust in a plan has
//! to be marked (`{ "rust": ".." }`) and is reported as custom, because Scion has not checked it.

mod examples;
mod schema;
mod source;
#[cfg(test)]
mod tests;
mod types;
mod values;

pub(crate) use examples::example;
pub use schema::{guide, json_schema};

use std::collections::BTreeSet;

use serde_json::{Map, Value, json};

use crate::compose::{Action, Constant, Derived, Node, Plan, Problem, Problems, Report, STATE_TYPES, Screen, State, has_word, quote, validate_typed};
use source::Source;
use types::{ACTIONS, NODES, Shape, Ty, Val, action_names, find};
use values::{Known, Lower, list};

/// The plan format this module reads.
pub const SCHEMA_VERSION: u64 = 2;

/// What a `form_field` can hold.
const FIELD_CONTROLS: &[&str] = &["text_input", "toggle", "stepper"];

/// Rows rendered for a list whose length is not known.
const DEFAULT_ROWS: usize = 50;

/// A version 2 plan as a version 1 plan of generated Rust.
pub(crate) struct Lowered {
    pub(crate) plan: Plan,
    pub(crate) warnings: Vec<String>,
    pub(crate) custom: Vec<String>,
}

/// Lowers a version 2 plan.
pub(crate) fn lower(plan: &Value) -> Result<Lowered, Problems> {
    let mut l = Lower {
        report: Report { problems: Vec::new(), at: String::new(), kind: None },
        states: Vec::new(),
        first: Vec::new(),
        constants: Vec::new(),
        deriveds: Vec::new(),
        declared: Vec::new(),
        fields: Vec::new(),
        submitted: false,
        out: Vec::new(),
        read: BTreeSet::new(),
        inputs: BTreeSet::new(),
        in_action: false,
        in_grid: false,
        of_item: false,
        last: true,
        filter_here: false,
        changed: BTreeSet::new(),
        custom: Vec::new(),
        warnings: Vec::new(),
    };
    let plan = l.plan(plan);
    if l.report.problems.is_empty() {
        l.unread();
    } else {
        // Names and titles can be judged whatever else is wrong; the rest would repeat itself.
        let named = |p: &Problem| p.code.starts_with("P10") && p.code != "P104" || p.code.starts_with("P20");
        let seen: BTreeSet<&str> = l.report.problems.iter().map(|p| p.code).collect();
        let more: Vec<Problem> = validate_typed(&plan).into_iter().filter(|p| named(p) && !seen.contains(p.code)).collect();
        l.report.problems.extend(more);
    }
    if l.report.problems.is_empty() { Ok(Lowered { plan, warnings: l.warnings, custom: l.custom }) } else { Err(l.report.problems) }
}

/// The elements of an optional list field.
fn items<'v>(l: &mut Lower<'_>, map: &'v Map<String, Value>, field: &'static str) -> &'v [Value] {
    match map.get(field) {
        None => &[],
        Some(Value::Array(items)) => items,
        Some(_) => {
            l.problem("P709", Some(field), "a list", format!("write `\"{field}\": [ .. ]`"));
            &[]
        }
    }
}

/// The `name` of every `field` node in a tree of nodes, in the order they stand.
fn field_names(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::Array(items) => items.iter().for_each(|i| field_names(i, out)),
        Value::Object(map) => {
            if map.get("kind").and_then(Value::as_str) == Some("field")
                && let Some(name) = map.get("name").and_then(Value::as_str)
            {
                out.push(name.to_string());
            }
            map.values().for_each(|i| field_names(i, out));
        }
        _ => {}
    }
}

fn text_of<'v>(map: &'v Map<String, Value>, field: &str) -> &'v str {
    map.get(field).and_then(Value::as_str).unwrap_or_default()
}

impl Lower<'_> {
    fn plan(&mut self, plan: &Value) -> Plan {
        const TOP: Shape = Shape { name: "plan", required: &["screen", "children"], optional: &["schema_version", "gap", "constants", "state", "derived"] };
        let empty = Map::new();
        let map = plan.as_object().unwrap_or(&empty);
        self.shape(TOP, map);
        let mut out = Plan { schema_version: crate::compose::SCHEMA_VERSION, ..Plan::default() };
        match serde_json::from_value::<Screen>(map.get("screen").cloned().unwrap_or_else(|| json!({ "title": "?" }))) {
            Ok(screen) => out.screen = screen,
            Err(e) => {
                self.problem("P709", Some("screen"), format!("`title`, and optionally `name`, `doc` and `app_bar` ({e})"), "write `\"screen\": { \"title\": \"..\" }`");
                out.screen = Screen { name: "home".into(), title: "?".into(), doc: None, app_bar: true };
            }
        }
        match map.get("gap") {
            None => {}
            Some(Value::String(gap)) => out.gap = Some(gap.clone()),
            Some(_) => {
                self.problem("P709", Some("gap"), "`s`, `m` or `l`", "write `\"gap\": \"m\"`");
            }
        }
        for c in items(self, map, "constants") {
            out.constants.extend(self.constant(c));
        }
        let mut states = Vec::new();
        for (i, s) in items(self, map, "state").iter().enumerate() {
            let known = self.state(i, s);
            states.extend(known.as_ref().map(|(s, ty)| (s.name.clone(), *ty)));
            out.state.extend(known.map(|(s, _)| s));
        }
        // Visible only now: the first value of a state cannot come from another state.
        self.states = states;
        let deriveds = items(self, map, "derived");
        self.declared = deriveds.iter().filter_map(|d| d["name"].as_str()).map(str::to_string).collect();
        let states = items(self, map, "state");
        self.first_values(states);
        for (i, d) in deriveds.iter().enumerate() {
            self.derived(i, d);
        }
        // Found before the nodes are lowered, because a button above the fields still reads them.
        field_names(map.get("children").unwrap_or(&Value::Null), &mut self.fields);
        out.children = self.children(map, "children");
        out.derived = std::mem::take(&mut self.out);
        out
    }

    /// Refuses a first value in Rust that names a state or derived.
    fn first_values(&mut self, states: &[Value]) {
        for state in states {
            let source = state["initial"]["rust"].as_str().and_then(|r| Source::new(r).ok());
            let named = source.and_then(|s| self.states.iter().map(|(n, _)| n).chain(&self.declared).find(|n| !s.uses(n).is_empty()).cloned());
            if let Some(named) = named {
                self.within(&format!("state[{}].initial", state["name"].as_str().unwrap_or("?")), |l| {
                    l.problem("P702", Some("rust"), format!("a first value of its own; `{named}` is another state or derived"), "write the value itself, or make this a derived");
                });
            }
        }
    }

    /// Checks the field names of a node or of a plan part.
    fn shape(&mut self, shape: Shape, map: &Map<String, Value>) -> bool {
        let before = self.report.problems.len();
        for key in map.keys().filter(|k| *k != "kind") {
            if !shape.required.contains(&key.as_str()) && !shape.optional.contains(&key.as_str()) {
                self.problem("P709", None, format!("only the fields of `{}`; `{key}` is not one", shape.name), format!("remove `{key}` or rename it")).alternatives =
                    shape.required.iter().chain(shape.optional).map(ToString::to_string).collect();
            }
        }
        for field in shape.required.iter().filter(|f| !map.contains_key(**f)) {
            self.problem("P709", Some(field), format!("`{}` to have {}", shape.name, list(shape.required)), format!("add `{field}`"));
        }
        self.report.problems.len() == before
    }

    /// The object behind one entry of `constants`, `state` or `derived`, with its name in the path.
    fn entry<R>(&mut self, what: &str, i: usize, v: &Value, shape: Shape, f: impl FnOnce(&mut Self, &Map<String, Value>, &str) -> Option<R>) -> Option<R> {
        let name = v["name"].as_str().map_or_else(|| i.to_string(), str::to_string);
        self.within(&format!("{what}[{name}]"), |l| {
            let empty = Map::new();
            let map = v.as_object().unwrap_or(&empty);
            if !l.shape(shape, map) {
                return None;
            }
            if v["name"].as_str().is_none() || v.get("type").is_some_and(|t| !t.is_string()) {
                l.problem("P709", Some("name"), "`name` and `type` as text", "write them in quotes");
                return None;
            }
            f(l, map, &name)
        })
    }

    fn constant(&mut self, v: &Value) -> Option<Constant> {
        const SHAPE: Shape = Shape { name: "constant", required: &["name", "value"], optional: &["type"] };
        let i = self.constants.len();
        self.entry("constants", i, v, SHAPE, |l, map, name| {
            let given = map.get("type").and_then(Value::as_str);
            if let Some(rust) = map["value"].get("rust").and_then(Value::as_str) {
                l.constants.push((name.to_string(), None));
                let Some(type_) = given else {
                    l.problem("P704", Some("type"), "the Rust type of a constant written in Rust", "add `\"type\": \"[i32; 3]\"`");
                    return None;
                };
                let value = l.rust(rust, false)?.placed();
                return Some(Constant { name: name.to_string(), type_: type_.to_string(), value });
            }
            let texts: Option<Vec<&str>> = map["value"].as_array().and_then(|a| a.iter().map(Value::as_str).collect());
            let Some(texts) = texts else {
                l.constants.push((name.to_string(), None));
                l.problem("P701", Some("value"), "a list of texts", "write `[\"A\", \"B\"]`, or `{ \"rust\": \"..\" }` with a `type`");
                return None;
            };
            let ty = Ty::Array(texts.len());
            l.constants.push((name.to_string(), Some(ty)));
            if given.is_some_and(|t| t.replace(' ', "") != ty.name().replace(' ', "")) {
                l.problem("P701", Some("type"), format!("`{}`, the type of the value", ty.name()), "correct it, or leave `type` out");
                return None;
            }
            let quoted: Vec<String> = texts.iter().map(|t| quote(t)).collect();
            Some(Constant { name: name.to_string(), type_: ty.name(), value: format!("[{}]", quoted.join(", ")) })
        })
    }

    fn state(&mut self, i: usize, v: &Value) -> Option<(State, Ty)> {
        const SHAPE: Shape = Shape { name: "state", required: &["name", "type", "initial"], optional: &[] };
        self.entry("state", i, v, SHAPE, |l, map, name| {
            let type_ = text_of(map, "type");
            let Some(ty) = Ty::parse(type_).filter(|t| *t != Ty::OptNum) else {
                l.report.one_of("P204", "type", type_, STATE_TYPES);
                return None;
            };
            let state = |initial: String| (State { name: name.to_string(), type_: type_.to_string(), initial }, ty);
            l.first.extend(map["initial"].as_f64().map(|v| (name.to_string(), v)));
            let initial = l.within("initial", |l| l.value(&map["initial"], Some(ty)));
            // The state exists either way, so its other uses are judged on their own.
            Some(state(initial.map_or_else(|| "?".to_string(), |v| v.code)))
        })
    }

    fn derived(&mut self, i: usize, v: &Value) {
        const SHAPE: Shape = Shape { name: "derived", required: &["name", "value"], optional: &["type"] };
        self.inputs.clear();
        let lowered = self.entry("derived", i, v, SHAPE, |l, map, name| {
            let given = match map.get("type").and_then(Value::as_str) {
                None => None,
                Some(t) => {
                    let ty = Ty::parse(t);
                    if ty.is_none() {
                        l.problem("P701", Some("type"), format!("a type a derived can have, not `{t}`"), "leave `type` out; it is worked out from the value");
                        return None;
                    }
                    ty
                }
            };
            l.filter_here = map["value"].get("filter_contains").is_some();
            let val = l.within("value", |l| {
                let v = l.value(&map["value"], given)?;
                if given.is_none() { l.settle(v) } else { Some(v) }
            });
            l.filter_here = false;
            let val = val?;
            let val = match val.ty {
                Ty::Array(_) => l.fit(val, Ty::List)?,
                // Nothing else gives a bare number its type, and what reads the derived counts on it.
                Ty::Int(t) | Ty::Float(t) if val.literal.is_some() => Val { code: format!("{}_{t}", val.code), ..val },
                _ => val,
            };
            Some((name.to_string(), val))
        });
        if let Some((name, val)) = lowered {
            self.out.push(Derived { name: name.clone(), expr: val.code, type_: Some(val.ty.name()) });
            self.deriveds.push(Known { name, ty: val.ty, inputs: self.inputs.clone(), most: val.most });
        }
    }

    fn children(&mut self, map: &Map<String, Value>, field: &'static str) -> Vec<Node> {
        let mut out = Vec::new();
        for (i, child) in items(self, map, field).iter().enumerate() {
            out.extend(self.within(&format!("{field}[{i}]"), |l| l.node(child)));
        }
        out
    }

    fn node(&mut self, v: &Value) -> Option<Node> {
        let outer = self.report.kind;
        let node = self.node_of(v);
        self.report.kind = outer;
        node
    }

    fn node_of(&mut self, v: &Value) -> Option<Node> {
        let kind = v["kind"].as_str().unwrap_or_default();
        let Some(shape) = find(NODES, kind) else {
            let fix = match kind {
                "derived_rows" => "use `rows` with `of`",
                "" => "add `kind`",
                _ => "use one of them",
            };
            self.problem("P709", Some("kind"), format!("the kind of a node; `{kind}` is not one"), fix).alternatives = NODES.iter().map(|s| s.name.to_string()).collect();
            return None;
        };
        self.report.kind = Some(shape.name);
        let map = v.as_object()?;
        if !self.shape(shape, map) {
            return None;
        }
        for field in ["text", "label", "placeholder", "test_id"] {
            match map.get(field) {
                Some(Value::String(s)) => self.no_holes(s, Some(field_name(field)))?,
                Some(Value::Object(_)) => {
                    self.problem("P709", Some(field_name(field)), "fixed text", "text that follows state is a `reactive_text` with a `template`");
                    return None;
                }
                _ => {}
            }
        }
        let mut flat = map.clone();
        for field in ["children", "child", "item", "control", "on_tap", "template", "with", "value", "when", "of", "max", "error"] {
            // `max` of a stepper is a plain number.
            if field != "max" || shape.name == "rows" {
                flat.remove(field);
            }
        }
        match shape.name {
            "reactive_text" => {
                let expr = self.shown(map)?;
                flat.insert("expr".into(), expr.into());
                self.simple(flat)
            }
            "button" => {
                let node = self.simple(flat);
                let actions = self.handler(map);
                let Some(Node::Button { label, variant, test_id, .. }) = node else { return None };
                Some(Node::Button { label, variant, test_id, on_tap: actions })
            }
            "text_input" | "toggle" | "stepper" => {
                if let (Some(min), Some(max)) = (map.get("min").and_then(Value::as_f64), map.get("max").and_then(Value::as_f64))
                    && let Some(first) = self.first.iter().find(|(n, _)| n == text_of(map, "state")).map(|(_, v)| *v)
                    && min < max
                    && !(min..=max).contains(&first)
                {
                    self.problem("P312", Some("state"), format!("a state that starts within {min} to {max}; this one starts at {first}"), "change its `initial`, or the limits");
                    return None;
                }
                self.read.insert(text_of(map, "state").to_string());
                self.simple(flat)
            }
            "form_field" => {
                let control = map["control"]["kind"].as_str().unwrap_or_default();
                if find(NODES, control).is_some() && !FIELD_CONTROLS.contains(&control) {
                    self.problem("P709", Some("control"), format!("an input; a `{control}` is not one"), "put it beside the field").alternatives = FIELD_CONTROLS.iter().map(ToString::to_string).collect();
                    return None;
                }
                let error = map.get("error").map(|e| self.within("error", |l| l.error(e)));
                let control = self.within("control", |l| l.node(&map["control"]))?;
                let error = match error {
                    None => None,
                    Some(name) => Some(name?),
                };
                flat.insert("control".into(), json!({ "kind": "spacer" }));
                match self.simple(flat)? {
                    Node::FormField { label, .. } => Some(Node::FormField { label, error, control: Box::new(control) }),
                    _ => None,
                }
            }
            "card" | "column" | "row" => {
                let kids = self.children(map, "children");
                flat.insert("children".into(), json!([]));
                let mut node = self.simple(flat)?;
                if let Node::Card { children, .. } | Node::Column { children, .. } | Node::Row { children, .. } = &mut node {
                    *children = kids;
                }
                Some(node)
            }
            "grid" => {
                self.read.insert(text_of(map, "items").to_string());
                let was = std::mem::replace(&mut self.in_grid, true);
                let inner = self.within("item", |l| l.node(&map["item"]));
                self.in_grid = was;
                flat.insert("item".into(), json!({ "kind": "spacer" }));
                let mut node = self.simple(flat)?;
                if let Node::Grid { item, .. } = &mut node {
                    **item = inner?;
                }
                Some(node)
            }
            "show_when" => {
                let expr = self.within("when", |l| l.condition(&map["when"]));
                let child = self.within("child", |l| l.node(&map["child"]))?;
                // Rows are several views, and a view has one condition: both need a view around them.
                let child = if matches!(child, Node::DerivedRows { .. } | Node::ShowWhen { .. }) { Node::Column { gap: None, test_id: None, children: vec![child] } } else { child };
                Some(Node::ShowWhen { expr: expr?, child: Box::new(child) })
            }
            "rows" => self.rows(map),
            _ => self.simple(flat),
        }
    }

    /// A node whose remaining fields are the ones of version 1.
    fn simple(&mut self, flat: Map<String, Value>) -> Option<Node> {
        match serde_json::from_value(Value::Object(flat)) {
            Ok(node) => Some(node),
            Err(e) => {
                let e = e.to_string();
                let fix = if e.contains("length") || e.contains("array") { "write `columns` as three whole numbers for phone, medium and tablet width, e.g. `[1, 2, 3]`" } else { "correct the type of that field" };
                self.problem("P709", None, format!("fields of the right type ({e})"), fix);
                None
            }
        }
    }

    /// What a `reactive_text` shows.
    fn shown(&mut self, map: &Map<String, Value>) -> Option<String> {
        match (map.get("template"), map.get("value")) {
            (Some(template), None) => {
                let mut t = Map::from_iter([("template".to_string(), template.clone())]);
                t.extend(map.get("with").map(|w| ("with".to_string(), w.clone())));
                self.value(&Value::Object(t), Some(Ty::Text)).map(|v| v.code)
            }
            (None, Some(value)) if !map.contains_key("with") => self.within("value", |l| {
                let v = l.operand(value)?;
                let v = l.settle(v)?;
                if v.ty.number() {
                    return Some(format!("{}.to_string()", v.paren()));
                }
                l.fit(v, Ty::Text).map(|v| v.code)
            }),
            _ => {
                self.problem("P709", Some("template"), "either `template` (with `with` for its holes) or `value`", "keep one of them");
                None
            }
        }
    }

    /// The name of a derived with the message of a field.
    fn error(&mut self, v: &Value) -> Option<String> {
        self.inputs.clear();
        self.of_item = false;
        let val = self.operand(v)?;
        let val = self.fit(val, Ty::OptText)?;
        self.derived_name(val, "field_error")
    }

    /// The derived `val` reads, or a new one that computes it.
    fn derived_name(&mut self, val: Val, base: &str) -> Option<String> {
        if let Some(name) = val.place.clone().filter(|p| self.deriveds.iter().any(|d| d.name == *p)) {
            return Some(name);
        }
        self.hoist(val, base)?.place
    }

    fn rows(&mut self, map: &Map<String, Value>) -> Option<Node> {
        self.inputs.clear();
        self.of_item = false;
        let val = self.within("of", |l| {
            let v = l.operand(&map["of"])?;
            l.fit(v, Ty::List)
        })?;
        let known = val.most;
        let max = match map.get("max") {
            None => None,
            Some(v) => {
                let max = v.as_u64().and_then(|m| usize::try_from(m).ok());
                if max.is_none() {
                    self.problem("P703", Some("max"), "the most rows to show, a whole number", "write e.g. `\"max\": 20`");
                    return None;
                }
                max
            }
        };
        let style = match map.get("style") {
            None => None,
            Some(Value::String(s)) => Some(s.clone()),
            Some(_) => {
                self.problem("P709", Some("style"), "the name of a text style", "write e.g. `\"style\": \"body\"`");
                return None;
            }
        };
        let count = max.or(known).unwrap_or(DEFAULT_ROWS);
        let list = match &val.place {
            Some(name) => name.clone(),
            None => self.derived_name(val, "shown")?,
        };
        if max.is_none() && known.is_none() {
            self.warnings.push(format!("{}: shows at most {DEFAULT_ROWS} elements of `{list}`; set `max` for another limit", self.report.at));
        } else if known.is_some_and(|k| k > count) {
            self.warnings.push(format!("{}: `{list}` can have more than the {count} elements shown", self.report.at));
        }
        Some(Node::DerivedRows { derived: list, count, style })
    }

    fn handler(&mut self, map: &Map<String, Value>) -> Vec<Action> {
        self.changed.clear();
        self.in_action = true;
        let mut actions = self.actions(map, "on_tap");
        self.in_action = false;
        self.changed.clear();
        // Several lines get a block when they are rendered; one is enough.
        if let [Action::Code { rust }] = &mut actions[..]
            && let Some(inner) = rust.strip_prefix("{\n").and_then(|r| r.strip_suffix(";\n}"))
        {
            *rust = inner.lines().map(|l| l.strip_prefix("    ").unwrap_or(l)).collect::<Vec<_>>().join("\n");
        }
        actions
    }

    fn actions(&mut self, map: &Map<String, Value>, field: &'static str) -> Vec<Action> {
        let mut out = Vec::new();
        let (list, last) = (items(self, map, field), self.last);
        for (i, action) in list.iter().enumerate() {
            let outer = self.report.kind;
            self.last = last && i + 1 == list.len();
            out.extend(self.within(&format!("{field}[{i}]"), |l| l.action(action)));
            self.report.kind = outer;
        }
        self.last = last;
        out
    }

    fn action(&mut self, v: &Value) -> Option<Action> {
        let empty = Map::new();
        let map = v.as_object().unwrap_or(&empty);
        if map.contains_key("if") {
            return self.branch(map);
        }
        let mut entries = map.iter();
        let (Some((op, arg)), None) = (entries.next(), entries.next()) else {
            self.problem("P700", None, "an object with one action as its key", "write one action per entry, e.g. `{ \"clear\": \"draft\" }`").alternatives = action_names();
            return None;
        };
        if op == "rust" {
            self.report.kind = Some("rust");
            let Some(rust) = arg.as_str() else {
                self.problem("P703", None, "`rust` with the source as text", "write `{ \"rust\": \"..\" }`");
                return None;
            };
            let source = self.rust(rust, true)?;
            let placed = source.placed();
            // In a block its names stay its own, and what it returns is not the handler's.
            let rust = if source.plain_write() {
                placed
            } else if placed.contains('\n') {
                format!("{{\n    {};\n}}", placed.replace('\n', "\n    "))
            } else {
                format!("{{ {placed}; }}")
            };
            return Some(Action::Code { rust });
        }
        let Some(shape) = find(ACTIONS, op) else {
            let fix = if op == "update" { "use `increment`, `push`, `toggle` or another action, or `{ \"rust\": \"..\" }`" } else { "use one of them, or `{ \"rust\": \"..\" }` for what they cannot say" };
            self.problem("P700", None, format!("a supported action; `{op}` is not one"), fix).alternatives = action_names();
            return None;
        };
        self.report.kind = Some(shape.name);
        let f = self.fields(shape, arg, if shape.name == "haptic" { "style" } else { "state" })?;
        if shape.name == "haptic" {
            return Some(Action::Haptic { style: text_of(&f, "style").to_string() });
        }
        let name = f["state"].as_str().unwrap_or_default().to_string();
        let Some(ty) = self.states.iter().find(|(n, _)| *n == name).map(|(_, t)| *t) else {
            let why = if self.declared.contains(&name) { "; a derived is computed and cannot be changed" } else { "" };
            let states = self.states.iter().map(|(n, t)| format!("{n} ({})", t.name())).collect();
            self.problem("P702", Some("state"), format!("the name of a state; `{name}` is not one{why}"), "name a state, or declare one").alternatives = states;
            return None;
        };
        let rust = self.change(shape.name, &name, ty, &f)?;
        self.changed.insert(name);
        Some(Action::Code { rust })
    }

    fn branch(&mut self, map: &Map<String, Value>) -> Option<Action> {
        self.report.kind = Some("if");
        if let Some(extra) = map.keys().find(|k| !["if", "then", "else"].contains(&k.as_str())) {
            self.problem("P703", None, format!("`if`, `then` and optionally `else`; `{extra}` is not one"), format!("remove `{extra}`; another action is another entry of the list"));
            return None;
        }
        let cond = self.within("if", |l| l.condition(&map["if"]));
        let before = self.changed.clone();
        let then = self.actions(map, "then");
        let after = std::mem::replace(&mut self.changed, before);
        let otherwise = self.actions(map, "else");
        self.changed.extend(after);
        if items(self, map, "then").is_empty() {
            self.problem("P401", Some("then"), "at least one action", "add what to do when the condition holds; for the opposite case put `not` around the condition");
            return None;
        }
        Some(Action::If { cond: cond?, then, otherwise })
    }

    /// The statement for a change of state. It may take two lines.
    fn change(&mut self, op: &'static str, name: &str, ty: Ty, f: &Map<String, Value>) -> Option<String> {
        let wrong = |l: &mut Self, want: &str, fix: &str| -> Option<String> {
            l.problem("P701", Some("state"), format!("a {want} state; `{name}` is `{}`", ty.name()), fix);
            None
        };
        match op {
            "set" => {
                let v = self.within("value", |l| l.value(&f["value"], Some(ty)))?;
                Some(format!("{name}.set({})", v.code))
            }
            "toggle" if ty == Ty::Bool => Some(format!("{name}.update(|n| *n = !*n)")),
            "toggle" => wrong(self, "`bool`", "use `set`"),
            "clear" => match ty {
                Ty::Text => Some(format!("{name}.set(String::new())")),
                Ty::List => Some(format!("{name}.set(Vec::new())")),
                t if t.option() => Some(format!("{name}.set(None)")),
                _ => wrong(self, "text, list or `Option`", "use `set` with the value it should have, e.g. `0` or `false`"),
            },
            "increment" | "decrement" => {
                if !ty.number() {
                    return wrong(self, "number", "use an action that fits its type");
                }
                self.step(op, name, ty, f)
            }
            "keep_max" => {
                if !ty.number() {
                    return wrong(self, "number", "use an action that fits its type");
                }
                let of = self.within("of", |l| l.value(&f["of"], Some(ty)))?;
                Some(format!("{name}.set({name}.get_untracked().max({}))", of.code))
            }
            "select" => {
                if ty != Ty::OptIndex {
                    return wrong(self, "`Option<usize>`", "declare it `Option<usize>` with `initial: null`; to keep the text itself use `set`");
                }
                match f.get("index") {
                    Some(v) => {
                        let index = self.within("index", |l| {
                            let v = l.operand(v)?;
                            l.fit(v, Ty::OptIndex)
                        })?;
                        Some(format!("{name}.set({})", index.code))
                    }
                    None if self.in_grid => Some(format!("{name}.set(Some(i))")),
                    None => {
                        self.problem("P703", Some("index"), "`index` outside a grid, where there is no current item", "add `\"index\": 0`");
                        None
                    }
                }
            }
            _ => {
                if ty != Ty::List {
                    return wrong(self, "`Vec<String>`", "use `set` for a single value");
                }
                let v = self.within("value", |l| l.value(&f["value"], Some(Ty::Text)))?;
                let new = self.arg("value");
                if op == "insert_unique" {
                    return Some(format!("let {new} = {};\n{name}.update(|n| if !n.contains(&{new}) {{ n.push({new}) }})", v.code));
                }
                // A signal cannot be read while it is being updated.
                Some(if has_word(&v.code, name) { format!("let {new} = {};\n{name}.update(|n| n.push({new}))", v.code) } else { format!("{name}.update(|n| n.push({}))", v.code) })
            }
        }
    }

    fn step(&mut self, op: &str, name: &str, ty: Ty, f: &Map<String, Value>) -> Option<String> {
        let up = op == "increment";
        let (bound, clamp) = if up { ("max", "min") } else { ("min", "max") };
        let mut number = |field: &'static str, or: &Value| {
            let v = f.get(field).unwrap_or(or);
            self.within(field, |l| l.value(v, Some(ty)))
        };
        let by = number("by", &json!(1))?;
        let limit = if f.contains_key(bound) { Some(number(bound, &Value::Null)?) } else { None };
        // Reading a signal inside its own `update` is not allowed, so other values mean `set`.
        let reads = by.literal.is_none() || limit.as_ref().is_some_and(|l| l.literal.is_none());
        let clamp = limit.map(|l| format!(".{clamp}({})", l.code)).unwrap_or_default();
        let int = matches!(ty, Ty::Int(_));
        let method = if up { "saturating_add" } else { "saturating_sub" };
        let sign = if up { '+' } else { '-' };
        Some(if reads {
            let now = format!("{name}.get_untracked()");
            match (int, clamp.is_empty()) {
                (true, _) => format!("{name}.set({now}.{method}({}){clamp})", by.code),
                (false, true) => format!("{name}.set({now} {sign} {})", by.paren()),
                (false, false) => format!("{name}.set(({now} {sign} {}){clamp})", by.paren()),
            }
        } else {
            match (int, clamp.is_empty()) {
                (true, _) => format!("{name}.update(|n| *n = n.{method}({}){clamp})", by.code),
                (false, true) => format!("{name}.update(|n| *n {sign}= {})", by.code),
                (false, false) => format!("{name}.update(|n| *n = (*n {sign} {}){clamp})", by.paren()),
            }
        })
    }

    /// States and deriveds nothing shows or reads: the plan says something the screen will not do.
    fn unread(&mut self) {
        let states: Vec<String> = self.states.iter().map(|(n, _)| n.clone()).filter(|n| !self.read.contains(n)).collect();
        for name in states {
            self.within(&format!("state[{name}]"), |l| {
                l.problem("P707", None, format!("a state something shows or reads; nothing reads `{name}`"), format!("show it, e.g. `{{ \"kind\": \"reactive_text\", \"value\": \"{name}\" }}` in place of fixed text, or remove it"));
            });
        }
        let deriveds: Vec<String> = self.deriveds.iter().map(|d| d.name.clone()).filter(|n| !self.read.contains(n)).collect();
        for name in deriveds {
            self.within(&format!("derived[{name}]"), |l| {
                l.problem("P707", None, format!("a derived something shows or reads; nothing reads `{name}`"), "show it, use it in a condition, or remove it");
            });
        }
        let constants: Vec<String> = self.constants.iter().map(|(n, _)| n.clone()).filter(|n| !self.read.contains(n)).collect();
        for name in constants {
            self.warnings.push(format!("constants[{name}]: nothing uses it"));
        }
        // A field keeps its message hidden until the form is asked, so rules nothing submits never show.
        if !self.fields.is_empty() && !self.submitted {
            let names = self.fields.iter().map(|f| format!("`{f}`")).collect::<Vec<_>>().join(", ");
            let have = if self.fields.len() == 1 { "has" } else { "have" };
            self.warnings.push(format!("children: {names} {have} rules, but no handler has `{{ \"passes\": \"form\" }}`, so no message is ever shown"));
        }
    }
}

fn field_name(field: &str) -> &'static str {
    ["text", "label", "placeholder", "test_id"].into_iter().find(|f| *f == field).unwrap_or("text")
}
