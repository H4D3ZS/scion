//! The version 2 format, written from the tables validation uses: a guide for people and models, and a
//! JSON Schema for tools that constrain generation.

use serde_json::{Map, Value, json};

use super::SCHEMA_VERSION;
use super::types::{ACTIONS, CONDITIONS, JUNCTIONS, LISTS, NODES, Shape, VALUES};
use crate::compose::{GAPS, HAPTICS, MAX_ROWS, STATE_TYPES, STYLES, VARIANTS};

/// What a field of an operation or node holds: a line for the guide, and its JSON Schema.
fn field(owner: &str, field: &str) -> Option<(Value, Value)> {
    let s = json!({ "type": "string" });
    let refer = |name: &str| json!({ "$ref": format!("#/$defs/{name}") });
    let int = |lo: i64, hi: i64| json!({ "type": "integer", "minimum": lo, "maximum": hi });
    let actions = json!({ "type": "array", "items": refer("action"), "minItems": 1 });
    let nodes = json!({ "type": "array", "items": refer("node"), "minItems": 1 });
    Some(match (owner, field) {
        ("len", "of") => (json!("a list"), refer("list")),
        ("filter_contains", "of") => (json!("a list"), refer("list")),
        ("lookup", "in") => (json!("a list"), refer("list")),
        ("rows", "of") => (json!("a list: a constant, a Vec<String> state, a derived or `filter_contains`"), refer("list")),
        ("lookup", "at") => (json!("an index, or an Option<usize> state"), refer("operand")),
        ("lookup", "or") => (json!("the text when there is no element"), refer("value")),
        ("decimals", "places") => (json!("0 to 9"), int(0, 9)),
        ("parse_number", "positive") => (json!("true refuses zero and less"), json!({ "type": "boolean" })),
        ("message_if", "text") => (json!("the message"), refer("value")),
        ("stepper", "min") => (json!(0), int(0, 255)),
        ("stepper", "max") => (json!(9), int(0, 255)),
        ("haptic", "style") => (json!(HAPTICS), json!({ "enum": HAPTICS })),
        ("text_input", "state") => (json!("a String state"), s),
        ("toggle", "state") => (json!("a bool state"), s),
        ("stepper", "state") => (json!("a u8 state"), s),
        ("select", "index") => (json!("needed outside a grid; in one it is the item's own"), refer("operand")),
        ("rows", "max") => (json!("most rows to show"), int(1, i64::try_from(MAX_ROWS).unwrap_or(200))),
        ("increment" | "decrement", "by") => (json!("1 when left out"), refer("operand")),
        ("increment", "max") | ("decrement", "min") => (json!("a limit"), refer("operand")),
        ("reactive_text", "template") => (json!("text with {name} holes, or {name:.2} for decimals"), s),
        ("reactive_text", "with") => {
            (json!("a value for each hole that is not a declared name"), json!({ "type": "object", "additionalProperties": refer("operand") }))
        }
        ("reactive_text", "value") => (json!("or a name or an operation instead of a template"), refer("operand")),
        ("text", "text") => (json!("fixed text; $item and $n inside a grid"), s),
        ("form_field", "control") => (json!("a text_input, toggle or stepper"), refer("control")),
        ("field", "name") => (json!("snake_case; the text is read as that name, and `passes` checks them all"), s),
        ("field", "password") => (json!("true hides what is typed"), json!({ "type": "boolean" })),
        ("field", "rules") => (json!([{ "rule": "required", "message": "what the person reads when it is wrong" }]), json!({ "type": "array", "items": refer("rule"), "minItems": 1 })),
        ("passes", "of") => (json!("`form`: checks every field and shows the messages of those that fail; only in on_tap"), json!({ "const": "form" })),
        ("form_field", "error") => (json!("`message_if`, or a derived holding one"), refer("operand")),
        ("grid", "columns") => {
            (json!([1, 2, 3]), json!({ "type": "array", "items": int(1, 12), "minItems": 3, "maxItems": 3 }))
        }
        ("grid", "min_item_width") => (json!("or a width in points instead of columns"), int(1, 2000)),
        ("grid", "items") => (json!("a constant list"), s),
        ("grid", "item") => (json!("a node, repeated: $item is the element, $n its position from 1"), refer("node")),
        ("show_when", "child") => (json!("a node"), refer("node")),
        (_, "when") => (json!("a condition"), refer("condition")),
        (_, "on_tap") => (json!("actions"), actions),
        (_, "children") => (json!("nodes"), nodes),
        (_, "style") => (json!(STYLES), json!({ "enum": STYLES })),
        (_, "variant") => (json!(VARIANTS), json!({ "enum": VARIANTS })),
        (_, "gap") => (json!(GAPS), json!({ "enum": GAPS })),
        (_, "label" | "placeholder" | "test_id") => (json!("text"), s),
        (_, "state") => (json!("a state"), s),
        (_, "query") => (json!("a text"), refer("operand")),
        (_, "of") => (json!("a name, a number or an operation"), refer("operand")),
        (_, "value") => (json!("a literal or an operation"), refer("value")),
        _ => return None,
    })
}

fn describe(table: &[Shape]) -> Value {
    let mut out = Map::new();
    for shape in table {
        let mut fields = Map::new();
        for name in shape.required {
            fields.insert((*name).to_string(), field(shape.name, name).unwrap_or_default().0);
        }
        for name in shape.optional {
            fields.insert(format!("{name}?"), field(shape.name, name).unwrap_or_default().0);
        }
        out.insert(shape.name.to_string(), Value::Object(fields));
    }
    Value::Object(out)
}

/// The version 2 format, for `--schema --v2` and the MCP tool.
#[must_use]
pub fn guide() -> Value {
    json!({
        "schema_version": SCHEMA_VERSION,
        "screen": { "title": "app bar title", "name?": "home", "doc?": "one line", "app_bar?": true },
        "gap?": GAPS,
        "constants?": [{ "name": "SCREAMING_CASE", "value": ["text", "text"] }],
        "state?": [{ "name": "snake_case", "type": STATE_TYPES, "initial": "a literal of that type: \"\", 0, 1.5, false, null, []" }],
        "derived?": [{ "name": "snake_case", "value": "an operation" }],
        "children": describe(NODES),
        "values": describe(VALUES),
        "numbers": { "add | sub | mul | div": ["operands"], "or": ["a value that may be missing", "what to use instead"] },
        "conditions": describe(CONDITIONS),
        "logic": { "all | any": ["conditions"], "not": "a condition" },
        "choice": { "if": "a condition", "then": "a value, or actions in on_tap", "else": "the same; needed for a value" },
        "text": { "template": "Hi {name}", "with?": { "name": "an operand" } },
        "actions": describe(ACTIONS),
        "custom": { "rust": "Rust source, not checked by Scion", "type?": "its type, where that is not already known" },
        "rules": [
            "A JSON value is a literal. Where a text is a literal, read a state with { \"state\": \"name\" }.",
            "In `of`, `query`, `at`, `when` and lists of operands, a text is a name.",
            "{ \"len\": \"items\" } is short for { \"len\": { \"of\": \"items\" } }; so is { \"toggle\": \"on\" } for its `state`.",
            "div and parse_number give a number that may be missing; `or` supplies the one to use.",
            "Text that changes needs reactive_text. State the screen never shows or reads is refused.",
            "Every test_id is unique; inside a grid it carries $n or $item."
        ]
    })
}

fn object(props: Map<String, Value>, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": props, "required": required, "additionalProperties": false })
}

fn one(name: &str, value: Value) -> Value {
    object(Map::from_iter([(name.to_string(), value)]), &[name])
}

fn fields(shape: &Shape, skip: &str) -> Map<String, Value> {
    shape.required.iter().chain(shape.optional).filter(|f| **f != skip).map(|f| ((*f).to_string(), field(shape.name, f).unwrap_or_default().1)).collect()
}

/// `{ "op": .. }`: the bare operand where that is enough, the fields otherwise.
fn operations(table: &[Shape]) -> Vec<Value> {
    let mut out = Vec::new();
    for shape in table {
        let all = fields(shape, "");
        if let ([only @ ("of" | "state")], true) = (shape.required, shape.name != "haptic") {
            out.push(one(shape.name, all[*only].clone()));
            if shape.optional.is_empty() {
                continue;
            }
        }
        out.push(one(shape.name, object(all, shape.required)));
    }
    out
}

/// A JSON Schema for the format. State and lists come before the nodes that use them, because constrained
/// generation writes required properties in this order. It checks form only; `scion compose` checks meaning.
#[must_use]
pub fn json_schema() -> Value {
    let refer = |name: &str| json!({ "$ref": format!("#/$defs/{name}") });
    let string = json!({ "type": "string" });
    let list = |of: Value, least: usize| json!({ "type": "array", "items": of, "minItems": least });
    let props = |pairs: &[(&str, Value)]| pairs.iter().map(|(k, v)| ((*k).to_string(), v.clone())).collect::<Map<_, _>>();
    let whole = |pairs: &[(&str, Value)]| object(props(pairs), &pairs.iter().map(|(k, _)| *k).collect::<Vec<_>>());

    let mut conditions = operations(CONDITIONS);
    conditions.extend(JUNCTIONS.iter().map(|j| one(j, list(refer("condition"), 1))));
    conditions.push(one("not", refer("condition")));

    let template = object(
        props(&[("template", string.clone()), ("with", json!({ "type": "object", "additionalProperties": refer("operand") }))]),
        &["template"],
    );
    let mut values = vec![one("state", string.clone()), template];
    values.extend(operations(VALUES));
    values.extend(LISTS.iter().map(|l| one(l, list(refer("operand"), 2))));
    values.push(whole(&[("if", refer("condition")), ("then", refer("value")), ("else", refer("value"))]));
    values.push(whole(&[("rust", string.clone()), ("type", string.clone())]));

    // One rule of a `field`: every one carries its message, and three of them carry one more thing.
    let rule = |name: &str, more: &[(&str, Value)]| {
        let mut all = props(&[("rule", json!({ "const": name })), ("message", string.clone())]);
        all.extend(props(more));
        let required: Vec<&str> = ["rule", "message"].iter().chain(more.iter().map(|(k, _)| k)).copied().collect();
        object(all, &required)
    };
    let len = json!({ "type": "integer", "minimum": 1, "maximum": 1000 });
    let rules = vec![
        rule("required", &[]),
        rule("email", &[]),
        rule("number", &[]),
        rule("min_len", &[("len", len.clone())]),
        rule("max_len", &[("len", len)]),
        rule("same_as", &[("field", string.clone())]),
    ];

    let mut actions = operations(ACTIONS);
    let steps = list(refer("action"), 1);
    actions.push(object(props(&[("if", refer("condition")), ("then", steps.clone()), ("else", steps)]), &["if", "then"]));
    actions.push(one("rust", string.clone()));

    let node = |shape: &Shape, skip: &str, needs: &[&str]| {
        let mut all = props(&[("kind", json!({ "const": shape.name }))]);
        all.extend(fields(shape, skip));
        let required: Vec<&str> = ["kind"].iter().chain(needs).chain(shape.required).copied().collect();
        object(all, &required)
    };
    let kinds = |names: &[&str]| {
        let mut out = Vec::new();
        for shape in NODES.iter().filter(|n| names.is_empty() || names.contains(&n.name)) {
            match shape.name {
                // One way or the other, never both and never neither.
                "grid" => out.extend([node(shape, "min_item_width", &["columns"]), node(shape, "columns", &["min_item_width"])]),
                "reactive_text" => {
                    out.push(node(shape, "value", &["template"]));
                    out.push(whole(&[("kind", json!({ "const": "reactive_text" })), ("value", refer("operand"))]));
                    if let Some(Value::Object(last)) = out.last_mut() {
                        last["properties"]["style"] = json!({ "enum": STYLES });
                        last["properties"]["test_id"] = json!({ "type": "string" });
                    }
                }
                _ => out.push(node(shape, "", &[])),
            }
        }
        json!({ "anyOf": out })
    };

    let entry = |types: Vec<&str>, initial: Value| whole(&[("name", string.clone()), ("type", json!({ "enum": types })), ("initial", initial)]);
    let types = |pick: fn(&str) -> bool| STATE_TYPES.iter().copied().filter(|t| pick(t)).collect::<Vec<_>>();
    let or_null = |of: Value| json!({ "anyOf": [{ "type": "null" }, of] });
    let states = json!({ "anyOf": [
        entry(types(|t| t.starts_with(['i', 'u'])), json!({ "type": "integer" })),
        entry(types(|t| t.starts_with('f')), json!({ "type": "number" })),
        entry(vec!["bool"], json!({ "type": "boolean" })),
        entry(vec!["String"], string.clone()),
        entry(vec!["Vec<String>"], list(string.clone(), 0)),
        entry(vec!["Option<String>"], or_null(string.clone())),
        entry(vec!["Option<usize>"], or_null(json!({ "type": "integer" }))),
    ] });

    let mut root = props(&[
        ("schema_version", json!({ "const": SCHEMA_VERSION })),
        ("screen", whole(&[("title", string.clone())])),
        ("constants", list(whole(&[("name", string.clone()), ("value", list(string.clone(), 1))]), 0)),
        ("state", list(states, 0)),
        ("derived", list(whole(&[("name", string.clone()), ("value", refer("operation"))]), 0)),
        ("children", list(refer("node"), 1)),
    ]);
    root.insert("gap".to_string(), json!({ "enum": GAPS }));
    let mut schema = object(root, &["schema_version", "screen", "constants", "state", "derived", "children"]);
    schema["$defs"] = json!({
        "node": kinds(&[]),
        "control": kinds(&["text_input", "toggle", "stepper"]),
        "rule": { "anyOf": rules },
        "action": { "anyOf": actions },
        "condition": { "anyOf": [string, { "anyOf": conditions }] },
        "operation": { "anyOf": values.into_iter().chain([refer("condition_operation")]).collect::<Vec<_>>() },
        "list": { "anyOf": [{ "type": "string" }, one("filter_contains", whole(&[("of", refer("list")), ("query", refer("operand"))]))] },
        "operand": { "anyOf": [{ "type": "string" }, { "type": "number" }, refer("operation")] },
        "value": { "anyOf": [{ "type": "string" }, { "type": "number" }, { "type": "boolean" }, { "type": "null" }, { "type": "array", "items": { "type": "string" } }, refer("operation")] }
    });
    schema["$defs"]["condition_operation"] = schema["$defs"]["condition"]["anyOf"][1].clone();
    schema["$defs"]["condition"]["anyOf"][1] = refer("condition_operation");
    schema
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compose::EXAMPLES;

    /// Enough of JSON Schema for the ones this module writes.
    fn fits(root: &Value, schema: &Value, v: &Value) -> bool {
        if let Some(name) = schema["$ref"].as_str() {
            return fits(root, &root["$defs"][name.rsplit('/').next().unwrap()], v);
        }
        if let Some(any) = schema["anyOf"].as_array() {
            return any.iter().any(|s| fits(root, s, v));
        }
        if let Some(c) = schema.get("const") {
            return c == v;
        }
        if let Some(all) = schema["enum"].as_array() {
            return all.contains(v);
        }
        let within = |n: f64| schema["minimum"].as_f64().is_none_or(|m| n >= m) && schema["maximum"].as_f64().is_none_or(|m| n <= m);
        match schema["type"].as_str().unwrap() {
            "string" => v.is_string(),
            "boolean" => v.is_boolean(),
            "null" => v.is_null(),
            "number" => v.as_f64().is_some_and(within),
            "integer" => v.is_i64() && v.as_f64().is_some_and(within),
            "array" => v.as_array().is_some_and(|a| {
                let n = a.len() as u64;
                schema["minItems"].as_u64().is_none_or(|m| n >= m) && schema["maxItems"].as_u64().is_none_or(|m| n <= m) && a.iter().all(|x| fits(root, &schema["items"], x))
            }),
            "object" => v.as_object().is_some_and(|o| {
                schema["required"].as_array().is_none_or(|r| r.iter().all(|k| o.contains_key(k.as_str().unwrap())))
                    && o.iter().all(|(k, x)| match schema["properties"].get(k) {
                        Some(s) => fits(root, s, x),
                        None => schema["additionalProperties"].is_object() && fits(root, &schema["additionalProperties"], x),
                    })
            }),
            other => panic!("{other}"),
        }
    }

    #[test]
    fn every_field_of_every_table_is_described() {
        for shape in NODES.iter().chain(VALUES).chain(CONDITIONS).chain(ACTIONS) {
            for name in shape.required.iter().chain(shape.optional) {
                assert!(field(shape.name, name).is_some(), "{} {name}", shape.name);
            }
        }
        let text = guide().to_string();
        assert!(!text.contains("null,") || text.contains("false, null, []"), "{text}");
    }

    #[test]
    fn the_json_schema_accepts_the_examples_and_refuses_the_known_mistakes() {
        let schema = json_schema();
        for name in EXAMPLES {
            let mut plan = crate::semantic::example(name).unwrap();
            for field in ["constants", "state", "derived"] {
                if plan.get(field).is_none() {
                    plan[field] = json!([]);
                }
            }
            assert!(fits(&schema, &schema, &plan), "{name}");
        }
        let with = |child: Value| json!({ "schema_version": 2, "screen": { "title": "T" }, "constants": [], "state": [], "derived": [], "children": [child] });
        let item = json!({ "kind": "spacer" });
        for (good, child) in [
            (true, json!({ "kind": "grid", "columns": [1, 2, 3], "items": "A", "item": item })),
            (true, json!({ "kind": "reactive_text", "value": { "len": "items" }, "style": "title" })),
            (false, json!({ "kind": "grid", "columns": [1], "items": "A", "item": item })),
            (false, json!({ "kind": "grid", "items": "A", "item": item })),
            (false, json!({ "kind": "grid", "columns": [1, 2, 3], "min_item_width": 90, "items": "A", "item": item })),
            (false, json!({ "kind": "reactive_text", "test_id": "x" })),
            (false, json!({ "kind": "button", "label": "A", "on_tap": [{ "update": { "state": "n", "with": "*n += 1" } }] })),
            (false, json!({ "kind": "button", "label": "A", "on_tap": [{ "if": "on", "then": [] }] })),
        ] {
            assert_eq!(fits(&schema, &schema, &with(child.clone())), good, "{child}");
        }
    }
}
