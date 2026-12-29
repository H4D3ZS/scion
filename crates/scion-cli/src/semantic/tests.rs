use serde_json::{Value, json};

use super::example;
use crate::compose::{ComposeError, Composed, EXAMPLES, Options, Problem, compose};

fn run(plan: &Value) -> Result<Composed, Vec<Problem>> {
    match compose(plan, &Options::default()) {
        Ok(c) => Ok(c),
        Err(ComposeError::Invalid { problems }) => Err(problems),
        Err(e) => panic!("{e}"),
    }
}

fn rust(plan: &Value) -> String {
    run(plan).unwrap_or_else(|p| panic!("{p:#?}\n{plan:#}")).rust
}

fn state(name: &str, type_: &str, initial: Value) -> Value {
    json!({ "name": name, "type": type_, "initial": initial })
}

/// A screen that reads every state, so only the part under test can fail.
fn screen(states: &[Value], derived: Value, on_tap: Value, more: Value) -> Value {
    let mut children = vec![json!({ "kind": "button", "label": "Go", "on_tap": on_tap })];
    children.extend(more.as_array().unwrap().clone());
    for s in states {
        let when = match s["type"].as_str().unwrap() {
            "bool" => s["name"].clone(),
            "String" | "Vec<String>" => json!({ "is_empty": s["name"] }),
            t if t.starts_with("Option") => json!({ "is_some": s["name"] }),
            _ => json!({ "at_least": { "of": s["name"], "value": 1 } }),
        };
        children.push(json!({ "kind": "show_when", "when": when, "child": { "kind": "text", "text": "." } }));
    }
    json!({ "schema_version": 2, "screen": { "title": "T" }, "constants": [{ "name": "NAMES", "value": ["Ann", "Bo"] }],
            "state": states, "derived": derived, "children": children })
}

fn all_states() -> Vec<Value> {
    vec![
        state("draft", "String", json!("")),
        state("items", "Vec<String>", json!([])),
        state("count", "i32", json!(0)),
        state("size", "u8", json!(1)),
        state("total", "f64", json!(15)),
        state("on", "bool", json!(false)),
        state("chosen", "Option<usize>", json!(null)),
        state("note", "Option<String>", json!(null)),
    ]
}

/// The statement an action becomes.
fn tap(action: &Value) -> String {
    rust(&screen(&all_states(), json!([]), json!([action]), json!([])))
}

/// The expression a value becomes, shown through a derived.
fn value(v: &Value) -> String {
    rust(&screen(&all_states(), json!([{ "name": "it", "value": v }]), json!([]), json!([{ "kind": "show_when", "when": "on", "child": { "kind": "text", "text": "x" } }, uses("it", v)])))
}

/// A node that reads derived `name` whatever its type.
fn uses(name: &str, v: &Value) -> Value {
    for when in [json!({ "is_some": name }), json!({ "at_least": { "of": name, "value": 1 } }), json!({ "is_empty": name }), json!(name)] {
        let node = json!({ "kind": "show_when", "when": when, "child": { "kind": "text", "text": "y" } });
        if run(&screen(&all_states(), json!([{ "name": name, "value": v }]), json!([]), json!([node.clone()]))).is_ok() {
            return node;
        }
    }
    json!({ "kind": "spacer" })
}

fn refused(plan: &Value) -> Vec<Problem> {
    let problems = run(plan).map(|c| c.rust).expect_err("the plan should be refused");
    for p in &problems {
        assert!(!p.expected.is_empty() && !p.fix.is_empty(), "{p:?}");
    }
    problems
}

fn code(plan: &Value) -> &'static str {
    refused(plan)[0].code
}

fn bad_tap(action: Value) -> &'static str {
    code(&screen(&all_states(), json!([]), json!([action]), json!([])))
}

fn bad_value(v: Value) -> &'static str {
    code(&screen(&all_states(), json!([{ "name": "it", "value": v }]), json!([]), json!([])))
}

#[test]
fn every_example_renders_the_shape_of_its_first_version() {
    for name in EXAMPLES {
        let plan = example(name).unwrap_or_else(|| panic!("{name}"));
        let composed = run(&plan).unwrap_or_else(|p| panic!("{name}: {p:#?}"));
        assert!(composed.warnings.is_empty() && composed.custom.is_empty(), "{name}: {composed:?}");
        assert_eq!(rust(&plan), composed.rust, "{name}: the same plan gives the same file");
        assert!(!composed.rust.contains("unwrap()") && !composed.rust.contains("unsafe"), "{name}");
    }
    let counter = rust(&example("counter").unwrap());
    assert!(counter.contains("format!(\"Count: {}\", count.get())"), "{counter}");
    assert!(counter.contains("count.update(|n| *n = n.saturating_add(1))"), "{counter}");
    assert!(counter.contains("count.update(|n| *n = n.saturating_sub(1).max(0))"), "{counter}");
}

#[test]
fn a_literal_takes_the_type_it_is_given_to() {
    let all = rust(&screen(&all_states(), json!([]), json!([]), json!([])));
    for line in [
        "let draft = cx.use_state::<String>(String::new());",
        "let items = cx.use_state::<Vec<String>>(Vec::new());",
        "let size = cx.use_state::<u8>(1);",
        "let total = cx.use_state::<f64>(15.0);",
        "let chosen = cx.use_state::<Option<usize>>(None);",
    ] {
        assert!(all.contains(line), "{line}\n{all}");
    }
    assert!(tap(&json!({ "set": { "state": "draft", "value": "Say \"hi\"" } })).contains("draft.set(\"Say \\\"hi\\\"\".to_string())"));
    assert!(tap(&json!({ "set": { "state": "note", "value": "Done" } })).contains("note.set(Some(\"Done\".to_string()))"));
    assert!(tap(&json!({ "set": { "state": "chosen", "value": 1 } })).contains("chosen.set(Some(1))"));
    for (type_, initial) in [("u8", json!(300)), ("u8", json!(-1)), ("i32", json!(1.5)), ("i32", json!("0")), ("String", json!(0)), ("bool", json!(0)), ("String", json!(null))] {
        let plan = screen(&[state("x", type_, initial.clone())], json!([]), json!([]), json!([]));
        assert!(matches!(code(&plan), "P701" | "P702"), "{type_} {initial}");
    }
}

#[test]
fn actions_change_state_with_the_right_ownership() {
    for (action, want) in [
        (json!({ "increment": { "state": "total", "by": 0.5, "max": 20 } }), "total.update(|n| *n = (*n + 0.5).min(20.0))"),
        (json!({ "increment": { "state": "count", "by": "size" } }), "count.set(count.get_untracked().saturating_add(i32::from(size.get_untracked())))"),
        (json!({ "toggle": "on" }), "on.update(|n| *n = !*n)"),
        (json!({ "clear": "items" }), "items.set(Vec::new())"),
        (json!({ "clear": "chosen" }), "chosen.set(None)"),
        (json!({ "keep_max": { "state": "count", "of": "size" } }), "count.set(count.get_untracked().max(i32::from(size.get_untracked())))"),
        (json!({ "push": { "state": "items", "value": { "trimmed": "draft" } } }), "items.update(|n| n.push(draft.with_untracked(|v| v.trim().to_string())))"),
        (json!({ "insert_unique": { "state": "items", "value": "Milk" } }), "items.update(|n| if !n.contains(&value) { n.push(value) })"),
        (json!({ "select": { "state": "chosen", "index": 2 } }), "chosen.set(Some(2))"),
        (json!({ "rust": "count.update(|n| *n /= 2);" }), "on_tap(move || count.update(|n| *n /= 2))"),
    ] {
        let rust = tap(&action);
        assert!(rust.contains(want), "{action}\n{want}\n{rust}");
    }
    // Reading the list inside its own update would panic, so the value comes first.
    let own = tap(&json!({ "push": { "state": "items", "value": { "template": "Item {n}", "with": { "n": { "add": [{ "len": "items" }, 1] } } } } }));
    assert!(own.contains("let value = format!(\"Item {}\", items.with_untracked(Vec::len).saturating_add(1_usize));") && own.contains("items.update(|n| n.push(value))"), "{own}");
    // A state called `value` keeps its meaning.
    let named = rust(&screen(&[state("value", "String", json!("")), state("items", "Vec<String>", json!([]))], json!([]), json!([{ "insert_unique": { "state": "items", "value": { "trimmed": "value" } } }]), json!([])));
    assert!(named.contains("let value_ = value.with_untracked("), "{named}");
}

#[test]
fn else_runs_when_the_condition_does_not_hold() {
    let rust = tap(&json!({ "if": { "is_blank": "draft" }, "then": [{ "clear": "items" }], "else": [{ "toggle": "on" }, { "clear": "draft" }] }));
    assert!(rust.contains("if draft.with_untracked(|v| v.trim().is_empty()) {\n") && rust.contains("} else {\n"), "{rust}");
    assert_eq!(bad_tap(json!({ "if": "on", "then": [] })), "P401");
    assert_eq!(bad_tap(json!({ "if": "on", "then": [{ "toggle": "on" }], "otherwise": [] })), "P703");
}

#[test]
fn values_render_to_typed_expressions() {
    for (v, want) in [
        (json!({ "len": "items" }), "items.with(Vec::len)"),
        (json!({ "chars": "draft" }), "draft.with(|v| v.chars().count())"),
        (json!({ "template": "{n:.2} of {draft}", "with": { "n": "total" } }), "format!(\"{:.2} of {}\", total.get(), draft.get())"),
        (json!({ "template": "{n}", "with": { "n": { "decimals": { "of": "count", "places": 1 } } } }), "format!(\"{:.1}\", f64::from(count.get()))"),
        (json!({ "template": "100% {{ok}} {on}" }), "format!(\"100% {{ok}} {}\", on.get())"),
        (json!({ "lookup": { "in": "NAMES", "at": "chosen" } }), "chosen.get().and_then(|at| NAMES.get(at)).map(ToString::to_string).unwrap_or_default()"),
        (json!({ "lookup": { "in": "items", "at": 0, "or": "None yet" } }), "items.with(|all| Some(0).and_then(|at| all.get(at)).cloned()).unwrap_or_else(|| \"None yet\".to_string())"),
        (json!({ "message_if": { "when": { "is_blank": "draft" }, "text": "Required" } }), "draft.with(|v| v.trim().is_empty()).then(|| \"Required\".to_string())"),
        (json!({ "message_if": { "when": { "any": ["on", { "is_blank": "draft" }] }, "text": "Required" } }), "(on.get() || draft.with(|v| v.trim().is_empty())).then(|| \"Required\".to_string())"),
        (json!({ "parse_number": { "of": "draft", "positive": true } }), "draft.with(|v| v.trim().parse::<f64>().ok().filter(|x| x.is_finite() && *x > 0.0))"),
        (json!({ "or": [{ "parse_number": "draft" }, 0] }), ".unwrap_or(0.0)"),
        (json!({ "mul": [{ "or": [{ "parse_number": "draft" }, 0] }, { "div": ["total", 100] }] }), " * (total.get() / 100.0)"),
        (json!({ "div": ["total", "count"] }), "(f64::from(count.get()) != 0.0).then(|| total.get() / f64::from(count.get()))"),
        (json!({ "add": ["count", "size"] }), "i64::from(count.get()).saturating_add(i64::from(size.get()))"),
        (json!({ "if": "on", "then": 1, "else": 0 }), "if on.get() { 1_i32 } else { 0 }"),
        (json!({ "equals": { "of": "chosen", "value": 2 } }), "chosen.get() == Some(2)"),
        (json!({ "equals": { "of": "draft", "value": "yes" } }), "draft.with(|v| v == \"yes\")"),
        (json!({ "contains": { "of": "items", "value": { "trimmed": "draft" } } }), "items.with(|v| v.iter().any(|e| *e == draft.with(|v| v.trim().to_string())))"),
        (json!({ "any": ["on", { "all": [{ "not": "on" }, { "less": { "of": "count", "value": 3 } }] }] }), "on.get() || (!on.get() && count.get() < 3)"),
        (json!({ "round": "total" }), "total.get().round()"),
    ] {
        let rust = value(&v);
        assert!(rust.contains(want), "{v}\n{want}\n{rust}");
    }
}

#[test]
fn unsupported_or_mistyped_operations_are_refused_with_a_code() {
    for (v, want) in [
        (json!({ "sort": "items" }), "P700"),
        (json!({ "len": "draft" }), "P701"),
        (json!({ "len": "missing" }), "P702"),
        (json!({ "equals": { "of": "draft" } }), "P703"),
        (json!({ "equals": { "of": "draft", "to": "x" } }), "P703"),
        (json!({ "add": ["count", "draft"] }), "P701"),
        (json!({ "add": ["count"] }), "P703"),
        (json!({ "div": ["total", 0] }), "P701"),
        (json!({ "or": ["total", "none"] }), "P702"),
        (json!({ "rust": "count.get() * 2" }), "P704"),
        (json!({ "template": "{who}" }), "P706"),
        (json!({ "template": "Hi", "with": { "who": "draft" } }), "P706"),
        (json!({ "template": "{chosen}" }), "P701"),
        (json!({ "template": "$item" }), "P305"),
        (json!({ "lookup": { "in": "NAMES", "at": "draft" } }), "P701"),
        (json!({ "all": [] }), "P703"),
        (json!({ "is_blank": "chosen" }), "P701"),
        (json!("draft"), "P705"),
        (json!("Count: {count}"), "P706"),
    ] {
        assert_eq!(bad_value(v.clone()), want, "{v}");
    }
    for (action, want) in [
        (json!({ "update": { "state": "count", "with": "*n += 1" } }), "P700"),
        (json!({ "kind": "text", "text": "x" }), "P700"),
        (json!({ "set": { "state": "missing", "value": 1 } }), "P702"),
        (json!({ "set": { "state": "count", "value": "total" } }), "P701"),
        (json!({ "set": { "state": "size", "value": "count" } }), "P701"),
        (json!({ "set": { "state": "draft", "value": { "len": "items" } } }), "P701"),
        (json!({ "set": { "state": "draft", "value": "items" } }), "P705"),
        (json!({ "clear": "count" }), "P701"),
        (json!({ "push": { "state": "draft", "value": "x" } }), "P701"),
        (json!({ "toggle": "count" }), "P701"),
        (json!({ "select": "chosen" }), "P703"),
        (json!({ "haptic": "Loud" }), "P402"),
        (json!({ "rust": "count.set(cx.use_state(1).get())" }), "P501"),
    ] {
        assert_eq!(bad_tap(action.clone()), want, "{action}");
    }
}

#[test]
fn a_problem_names_the_place_the_type_and_the_choices() {
    let p = refused(&screen(&all_states(), json!([]), json!([{ "if": "on", "then": [{ "set": { "state": "count", "value": { "len": "itms" } } }] }]), json!([])));
    assert_eq!((p[0].code, p[0].at.as_str()), ("P702", "children[0].on_tap[0].then[0].value.len.of"));
    assert!(p[0].alternatives.contains(&"items (Vec<String>)".to_string()), "{p:?}");
}

#[test]
fn a_derived_is_read_only_where_it_is_current() {
    let derived = json!([{ "name": "double", "value": { "mul": ["count", 2] } }]);
    let show = json!([{ "kind": "reactive_text", "value": "double" }]);
    let read = json!({ "set": { "state": "count", "value": "double" } });
    assert!(run(&screen(&all_states(), derived.clone(), json!([read]), show.clone())).is_ok());
    assert_eq!(code(&screen(&all_states(), derived.clone(), json!([{ "increment": "count" }, read]), show.clone())), "P708");
    // Only the branch that changed the input makes it stale, and only from there on.
    assert!(run(&screen(&all_states(), derived, json!([{ "if": "on", "then": [{ "increment": "count" }], "else": [read] }]), show)).is_ok());
    let late = json!([{ "name": "a", "value": { "add": ["b", 1] } }, { "name": "b", "value": { "add": ["count", 1] } }]);
    assert_eq!(code(&screen(&all_states(), late, json!([]), json!([]))), "P708");
}

#[test]
fn state_the_screen_never_uses_is_refused() {
    let plan = |shown: Value| {
        json!({ "schema_version": 2, "screen": { "title": "T" }, "state": [state("status", "String", json!("")), state("best", "i32", json!(0))],
                "children": [
                    { "kind": "button", "label": "Send", "on_tap": [{ "set": { "state": "status", "value": "Sent" } }, { "keep_max": { "state": "best", "of": 3 } }] },
                    { "kind": "reactive_text", "value": "best" }, shown ] })
    };
    let p = refused(&plan(json!({ "kind": "text", "text": "Please complete the form" })));
    assert_eq!((p[0].code, p[0].at.as_str()), ("P707", "state[status]"));
    assert!(run(&plan(json!({ "kind": "reactive_text", "value": "status" }))).is_ok());
    assert_eq!(code(&plan(json!({ "kind": "text", "text": "Status: {status}" }))), "P706");
}

#[test]
fn custom_rust_is_kept_and_reported() {
    let plan = screen(
        &all_states(),
        json!([{ "name": "words", "type": "i32", "value": { "rust": "draft.with(|d| d.split_whitespace().count() as i32)" } }]),
        json!([{ "rust": "items.update(|n| n.sort())" }]),
        json!([{ "kind": "reactive_text", "template": "{words} words" }]),
    );
    let composed = run(&plan).unwrap_or_else(|p| panic!("{p:#?}"));
    assert!(composed.rust.contains("draft.with(|d| d.split_whitespace().count() as i32)"), "{}", composed.rust);
    assert_eq!(composed.custom, ["derived[words].value", "children[0].on_tap[0]"]);
}

#[test]
fn a_number_with_a_method_on_it_has_a_type() {
    let pick = json!({ "if": "on", "then": 1, "else": 0 });
    assert!(value(&json!({ "add": [pick, pick] })).contains("(if on.get() { 1_i32 } else { 0 }).saturating_add(if on.get() { 1_i32 } else { 0 })"));
    assert!(value(&json!({ "round": 2.5 })).contains("2.5_f64.round()"));
    assert!(value(&json!({ "round": -2.5 })).contains("(-2.5_f64).round()"));
    assert!(value(&json!({ "round": { "mul": [1.5, 3] } })).contains("(1.5_f64 * 3.0).round()"));
    assert!(value(&json!({ "round": { "mul": ["total", 1.5] } })).contains("(total.get() * 1.5).round()"));
}

#[test]
fn a_division_that_may_fail_is_done_in_f64() {
    let mut states = all_states();
    states.push(state("part", "f32", json!(1.5)));
    let plan = screen(&states, json!([]), json!([]), json!([{ "kind": "show_when", "when": { "is_some": { "div": [2, "part"] } }, "child": { "kind": "text", "text": "x" } }]));
    assert!(rust(&plan).contains("2.0 / f64::from(part.get())"), "{}", rust(&plan));
}

#[test]
fn a_derived_that_is_a_bare_number_has_a_type() {
    assert!(value(&json!(2.5)).contains("cx.use_derived(move || 2.5_f64)"));
    assert!(value(&json!(-3)).contains("cx.use_derived(move || -3_i32)"));
    let given = screen(&all_states(), json!([{ "name": "it", "type": "u8", "value": 5 }]), json!([{ "increment": { "state": "size", "by": "it" } }]), json!([]));
    assert!(rust(&given).contains("cx.use_derived(move || 5_u8)"), "{}", rust(&given));
}

#[test]
fn an_empty_list_has_a_type_where_nothing_gives_it_one() {
    assert!(value(&json!([])).contains("cx.use_derived(move || Vec::<String>::new())"));
    assert!(value(&json!({ "is_empty": [] })).contains("Vec::<String>::new().is_empty()"));
    assert!(tap(&json!({ "set": { "state": "items", "value": [] } })).contains("items.set(Vec::new())"));
}

#[test]
fn a_literal_beyond_f32_is_refused() {
    let mut states = all_states();
    states.push(state("part", "f32", json!(1.5)));
    let set = |v: Value| screen(&states, json!([]), json!([{ "set": { "state": "part", "value": v } }]), json!([]));
    assert!(rust(&set(json!(1e38))).contains("part.set(1e38)"));
    assert_eq!(code(&set(json!(1e300))), "P701");
}

#[test]
fn the_grid_item_is_not_a_word_outside_a_grid() {
    assert_eq!(bad_value(json!("$item")), "P305");
    assert_eq!(bad_tap(json!({ "push": { "state": "items", "value": "$item" } })), "P305");
    assert!(tap(&json!({ "push": { "state": "items", "value": { "text": "$item" } } })).contains("\"$item\".to_string()"));
}

#[test]
fn the_order_of_the_operands_does_not_choose_the_type() {
    let mut states = all_states();
    states.push(state("part", "f32", json!(1.5)));
    let number = json!({ "parse_number": "draft" });
    // What is added, and whether it happens in f64.
    for (of, double) in [
        (vec![json!(2.5), json!("part"), number], true),
        (vec![json!(2.5), json!("part"), json!("count")], true),
        (vec![json!(2.5), json!("part"), json!("total")], true),
        (vec![json!(2.5), json!("part")], false),
    ] {
        for turn in 0..of.len() {
            let mut of = of.clone();
            of.rotate_left(turn);
            let shown = match of.iter().any(Value::is_object) {
                true => json!({ "or": [{ "add": of }, 0] }),
                false => json!({ "add": of }),
            };
            let source = rust(&screen(&states, json!([{ "name": "sum", "value": shown }]), json!([]), json!([{ "kind": "reactive_text", "value": "sum" }])));
            assert_eq!(source.contains("f64::from(part.get())"), double, "{source}");
        }
    }
}

#[test]
fn a_position_cannot_be_negative() {
    let shown = |at: i32| screen(&all_states(), json!([]), json!([]), json!([{ "kind": "reactive_text", "value": { "lookup": { "in": "items", "at": at } } }]));
    assert!(run(&shown(0)).is_ok());
    assert_eq!(code(&shown(-1)), "P701");
}

#[test]
fn a_fallback_that_is_never_used_is_a_warning() {
    let v = json!({ "or": ["total", 0] });
    let composed = run(&screen(&all_states(), json!([{ "name": "it", "value": v }]), json!([]), json!([{ "kind": "reactive_text", "value": "it" }]))).unwrap_or_else(|p| panic!("{p:#?}"));
    assert!(composed.warnings.iter().any(|w| w.contains("never missing")), "{composed:?}");
}

#[test]
fn nodes_say_what_is_wrong_with_them() {
    let node = |n: Value| code(&screen(&all_states(), json!([]), json!([]), json!([n])));
    assert_eq!(node(json!({ "kind": "derived_rows", "derived": "items", "count": 3 })), "P709");
    assert_eq!(node(json!({ "kind": "slider" })), "P709");
    assert_eq!(node(json!({ "kind": "reactive_text", "format": "{}", "reads": ["count"] })), "P709");
    assert_eq!(node(json!({ "kind": "reactive_text", "test_id": "x" })), "P709");
    assert_eq!(node(json!({ "kind": "grid", "columns": [1], "items": "NAMES", "item": { "kind": "spacer" } })), "P709");
    assert_eq!(node(json!({ "kind": "grid", "items": "NAMES", "item": { "kind": "spacer" } })), "P316");
    assert_eq!(node(json!({ "kind": "show_when", "when": "count", "child": { "kind": "spacer" } })), "P701");
    assert_eq!(node(json!({ "kind": "text_input", "state": "count" })), "P301");
}

#[test]
fn rows_need_no_count_and_rows_can_be_shown_conditionally() {
    let of = |rows: Value| run(&screen(&all_states(), json!([]), json!([]), json!([rows]))).unwrap_or_else(|p| panic!("{p:#?}"));
    let open = of(json!({ "kind": "rows", "of": "items" }));
    assert!(open.rust.contains("for i in 0..50 {") && open.warnings.iter().any(|w| w.contains("at most 50 elements of `items`")), "{open:?}");
    assert!(of(json!({ "kind": "rows", "of": "NAMES" })).rust.contains("for i in 0..2 {"));
    let filtered = of(json!({ "kind": "show_when", "when": "on", "child": { "kind": "rows", "of": { "filter_contains": { "of": "NAMES", "query": "draft" } } } }));
    assert!(filtered.rust.contains("let found = cx.use_derived(move || {") && filtered.rust.contains("for i in 0..2 {"), "{}", filtered.rust);
}

#[test]
fn a_grid_item_can_be_selected_and_added() {
    let grid = |item: Value| screen(&all_states(), json!([]), json!([]), json!([{ "kind": "grid", "columns": [1, 2, 3], "items": "NAMES", "item": item }]));
    let rust = rust(&grid(json!({ "kind": "button", "label": "Open $item", "test_id": "open-$n", "on_tap": [
        { "select": "chosen" }, { "insert_unique": { "state": "items", "value": "$item" } }] })));
    assert!(rust.contains("chosen.set(Some(i));") && rust.contains("let value = item.to_string();"), "{rust}");
    let shown = run(&grid(json!({ "kind": "show_when", "when": { "contains": { "of": "items", "value": "$item" } }, "child": { "kind": "text", "text": "Saved" } }))).unwrap();
    assert!(shown.rust.contains("items.with(|v| v.iter().any(|e| *e == item))"), "{}", shown.rust);
}

#[test]
fn the_word_item_is_free_without_a_grid() {
    let plan = |children: Value| json!({ "schema_version": 2, "screen": { "title": "T" }, "constants": [{ "name": "NAMES", "value": ["A"] }], "state": [state("item", "String", json!(""))], "children": children });
    let input = json!({ "kind": "text_input", "state": "item" });
    assert!(run(&plan(json!([input]))).is_ok());
    let grid = json!({ "kind": "grid", "columns": [1, 2, 3], "items": "NAMES", "item": { "kind": "text", "text": "$item" } });
    assert_eq!(code(&plan(json!([input, grid]))), "P201");
}

/// A plan with `num` (i32), `out` (i32), and `twice`, which is computed from `num`.
fn with_twice(actions: Value) -> Value {
    json!({ "schema_version": 2, "screen": { "title": "T" },
            "state": [state("num", "i32", json!(1)), state("out", "i32", json!(0))],
            "derived": [{ "name": "twice", "value": { "mul": ["num", 2] } }],
            "children": [{ "kind": "button", "label": "Go", "on_tap": actions },
                         { "kind": "reactive_text", "template": "{num} {out} {twice}" }] })
}

#[test]
fn custom_rust_cannot_read_a_derived_that_is_no_longer_current() {
    for actions in [
        json!([{ "increment": "num" }, { "rust": "out.set(twice.get_untracked())" }]),
        json!([{ "rust": "num.set(5);\nout.set(twice.get_untracked())" }]),
        json!([{ "rust": "num.set(5); out.set(twice.get_untracked())" }]),
        json!([{ "rust": "num\n    .set(5)" }, { "set": { "state": "out", "value": { "state": "twice" } } }]),
        json!([{ "rust": "num.set_if_changed(5)" }, { "set": { "state": "out", "value": { "state": "twice" } } }]),
        json!([{ "rust": "let n = num; n.set(5)" }, { "set": { "state": "out", "value": { "state": "twice" } } }]),
        json!([{ "rust": "for _ in 0..2 { out.set(twice.get_untracked()); num.set(5); }" }]),
        json!([{ "increment": "num" }, { "set": { "state": "out", "value": { "rust": "twice.get_untracked() + 1" } } }]),
        json!([{ "if": { "rust": "num.get_untracked() > 1" }, "then": [{ "increment": "num" }] }, { "rust": "out.set(twice.get_untracked())" }]),
    ] {
        assert_eq!(code(&with_twice(actions.clone())), "P708", "{actions}");
    }
    for actions in [
        json!([{ "rust": "out.set(twice.get_untracked()); num.set(5)" }]),
        json!([{ "rust": "num.set(twice.get_untracked())" }]),
        json!([{ "rust": "out.set(twice.get_untracked())" }, { "increment": "num" }]),
        json!([{ "increment": "out" }, { "rust": "out.set(twice.get_untracked())" }]),
        json!([{ "rust": "num.set(5) // twice.get_untracked()" }]),
    ] {
        rust(&with_twice(actions));
    }
}

#[test]
fn custom_rust_is_held_to_its_declared_type() {
    assert!(value(&json!({ "rust": "1 << count.get()", "type": "i64" })).contains("cx.use_derived(move || { let value: i64 = 1 << count.get(); value })"));
    assert!(value(&json!({ "add": [{ "rust": "1 << count.get()", "type": "i32" }, 1] })).contains("({ let value: i32 = 1 << count.get(); value }).saturating_add(1_i32)"));
    assert!(value(&json!({ "message_if": { "when": { "rust": "count.get() > size.get().into()" }, "text": "m" } })).contains("value: bool = count.get() > size.get().into(); value }).then("));
    // A type nobody wrote is the one the place gives.
    assert!(tap(&json!({ "increment": { "state": "size", "by": { "rust": "2 + 1" } } })).contains("let value: u8 = 2 + 1; value"));
}

#[test]
fn custom_rust_keeps_its_comments_and_statements() {
    let text = value(&json!({ "rust": "count.get() // now", "type": "i32" }));
    assert!(text.contains("// now\n") && !text.contains("// now;") && !text.contains("get() // now"), "{text}");
    assert!(value(&json!({ "rust": "let a = 1; a + count.get()", "type": "i32" })).contains("let a = 1; a + count.get()"));
    let text = tap(&json!({ "rust": "count.set(1); size.set(2); // both" }));
    assert!(text.contains("// both\n") && text.contains("count.set(1); size.set(2);"), "{text}");
}

#[test]
fn custom_rust_that_cannot_be_placed_or_judged_is_refused() {
    for (source, want) in [
        ("count.get() + (1", "P506"),
        ("1 }; {", "P506"),
        ("\"open", "P506"),
        ("1 /* open", "P506"),
        ("\"a\nb\".len() as i32", "P506"),
        ("if on.get() { return 1 } else { 2 }", "P506"),
        ("count.get();", "P504"),
        ("let a = 1", "P504"),
        ("// nothing", "P500"),
        ("{ count.set(1); 1 }", "P507"),
    ] {
        assert_eq!(bad_value(json!({ "rust": source, "type": "i32" })), want, "{source}");
    }
    for (source, want) in [("count.set(1", "P506"), ("/* nothing */", "P500")] {
        assert_eq!(bad_tap(json!({ "rust": source })), want, "{source}");
    }
    // `return` ends the handler, so it is allowed where nothing follows it.
    assert!(tap(&json!({ "rust": "if on.get_untracked() { return; } count.set(1)" })).contains("return;"));
    let after = screen(&all_states(), json!([]), json!([{ "rust": "if on.get_untracked() { return; }" }, { "increment": "count" }]), json!([]));
    assert_eq!(code(&after), "P506");
}

#[test]
fn a_first_value_in_rust_stands_alone() {
    let plan = |initial: &str| {
        json!({ "schema_version": 2, "screen": { "title": "T" },
                "state": [state("num", "i32", json!(1)), state("out", "i32", json!({ "rust": initial }))],
                "children": [{ "kind": "reactive_text", "template": "{num} {out}" }] })
    };
    assert_eq!(code(&plan("num.get() + 1")), "P702");
    rust(&plan("40 + 2"));
}

#[test]
fn a_wide_literal_takes_the_type_of_what_it_meets() {
    let big = 3_000_000_000_u64;
    let states = [state("wide", "i64", json!(1)), state("huge", "u64", json!(1)), state("size", "u8", json!(1)), state("other", "u8", json!(2)), state("on", "bool", json!(true))];
    let show = |v: Value| rust(&screen(&states, json!([{ "name": "it", "value": v }]), json!([]), json!([{ "kind": "reactive_text", "template": "{it}" }])));
    let act = |a: Value| rust(&screen(&states, json!([]), json!([a]), json!([])));
    assert!(show(json!({ "add": ["wide", big] })).contains("wide.get().saturating_add(3000000000_i64)"));
    assert!(show(json!({ "less": { "of": "huge", "value": u64::MAX } })).contains("huge.get() < 18446744073709551615"));
    assert!(show(json!({ "less": { "of": big, "value": "wide" } })).contains("3000000000 < wide.get()"));
    act(json!({ "increment": { "state": "wide", "by": big, "max": big } }));
    act(json!({ "keep_max": { "state": "huge", "of": big } }));
    let choice = json!({ "if": "on", "then": 255, "else": { "state": "other" } });
    act(json!({ "keep_max": { "state": "size", "of": choice } }));
    act(json!({ "increment": { "state": "size", "by": choice } }));
    // One that meets nothing is an `i32`, and one that does not fit what it meets is refused.
    for v in [json!(big), json!({ "if": "on", "then": big, "else": 1 }), json!({ "add": ["size", 256] })] {
        assert_eq!(code(&screen(&states, json!([{ "name": "it", "value": v }]), json!([]), json!([{ "kind": "reactive_text", "template": "{it}" }]))), "P701", "{v}");
    }
    // A bare `then` is an `i32`; the other side is brought to it.
    assert!(show(json!({ "if": "on", "then": 3, "else": { "state": "other" } })).contains("{ 3 } else { i32::from(other.get()) }"));
}

#[test]
fn conditions_and_positions_take_every_type_the_contract_names() {
    assert!(value(&json!({ "is_empty": "NAMES" })).contains("NAMES.is_empty()"));
    assert!(value(&json!({ "equals": { "of": "note", "value": { "state": "note" } } })).contains("note.get() == note.get()"));
    assert!(tap(&json!({ "select": { "state": "chosen", "index": "size" } })).contains("Some(usize::from(size.get_untracked()))"));
    assert_eq!(bad_tap(json!({ "select": { "state": "chosen", "index": "count" } })), "P701");
}

#[test]
fn a_grid_item_can_use_what_does_not_follow_the_item() {
    let grid = |item: Value| screen(&all_states(), json!([]), json!([]), json!([{ "kind": "grid", "items": "NAMES", "columns": [1, 2, 3], "item": item }]));
    rust(&grid(json!({ "kind": "rows", "of": "NAMES" })));
    assert_eq!(code(&grid(json!({ "kind": "rows", "of": { "filter_contains": { "of": "items", "query": "draft" } } }))), "P709");
    let field = |when: Value| json!({ "kind": "form_field", "label": "F", "control": { "kind": "text_input", "state": "draft" }, "error": { "message_if": { "when": when, "text": "m" } } });
    rust(&grid(field(json!({ "is_blank": "draft" }))));
    assert_eq!(code(&grid(field(json!({ "equals": { "of": "draft", "value": "$item" } })))), "P709");
    assert_eq!(code(&grid(field(json!({ "rust": "draft.with(|d| d == item)" })))), "P709");
}

/// A `field` is read by its own name, and `passes` is the only thing that submits the form.
#[test]
fn a_checked_field_is_read_by_name_and_the_form_is_asked_in_a_handler() {
    let email = json!({ "kind": "field", "name": "email", "label": "Email",
                        "rules": [{ "rule": "required", "message": "An address is needed" }] });
    let plan = |children: Value| json!({ "schema_version": 2, "screen": { "title": "T" },
                                         "state": [{ "name": "welcome", "type": "String", "initial": "" }], "children": children });
    let tap = |action: Value| plan(json!([email, { "kind": "button", "label": "Go", "on_tap": [action] }, { "kind": "reactive_text", "value": "welcome" }]));
    let submit = json!({ "if": { "passes": "form" },
                         "then": [{ "set": { "state": "welcome", "value": { "template": "Hi {who}", "with": { "who": "email" } } } }] });
    let out = rust(&tap(submit.clone()));
    assert!(out.contains("if form.submit() {"), "{out}");
    assert!(out.contains("format!(\"Hi {}\", email.value.get_untracked())"), "{out}");
    // Outside a handler the field is read reactively, and asking the form is refused.
    let shown = rust(&plan(json!([email, { "kind": "reactive_text", "template": "{email}" }, { "kind": "reactive_text", "value": "welcome" }])));
    assert!(shown.contains("cx.reactive_text(move || email.value.get())"), "{shown}");
    assert_eq!(code(&plan(json!([email, { "kind": "show_when", "when": { "passes": "form" }, "child": { "kind": "text", "text": "." } }]))), "P709");
    // Rules nothing submits show no message, which is worth saying.
    let never = run(&plan(json!([email, { "kind": "reactive_text", "value": "welcome" }]))).expect("renders").warnings;
    assert_eq!(never, vec!["children: `email` has rules, but no handler has `{ \"passes\": \"form\" }`, so no message is ever shown".to_string()]);
    assert!(run(&tap(submit.clone())).expect("renders").warnings.is_empty());
    // A form of no fields, and a name for it that is not `form`.
    assert_eq!(code(&plan(json!([{ "kind": "button", "label": "Go", "on_tap": [submit] }]))), "P702");
    assert_eq!(code(&tap(json!({ "if": { "passes": "the_form" }, "then": [{ "clear": "welcome" }] }))), "P703");
}

#[test]
fn a_field_holds_an_input_and_a_stepper_starts_within_its_limits() {
    let node = |n: Value| screen(&all_states(), json!([]), json!([]), json!([n]));
    for control in [json!({ "kind": "button", "label": "x", "on_tap": [{ "clear": "draft" }] }), json!({ "kind": "column", "children": [{ "kind": "text", "text": "t" }] })] {
        assert_eq!(code(&node(json!({ "kind": "form_field", "label": "F", "control": control }))), "P709", "{control}");
    }
    assert_eq!(code(&node(json!({ "kind": "stepper", "state": "size", "min": 2, "max": 5 }))), "P312");
    rust(&node(json!({ "kind": "stepper", "state": "size", "min": 1, "max": 5 })));
}
