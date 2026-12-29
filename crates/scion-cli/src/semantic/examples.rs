//! The version 2 twins of the version 1 examples.

use serde_json::{Value, json};

/// A version 2 plan the repository has compiled and accepted.
pub(crate) fn example(name: &str) -> Option<Value> {
    Some(match name {
        "counter" => json!({
            "schema_version": 2,
            "screen": { "title": "Counter" },
            "state": [{ "name": "count", "type": "i32", "initial": 0 }],
            "children": [
                { "kind": "reactive_text", "template": "Count: {count}", "style": "title", "test_id": "count" },
                { "kind": "button", "label": "Add one", "test_id": "inc", "on_tap": [{ "increment": "count" }] },
                { "kind": "button", "label": "Remove one", "variant": "Secondary", "test_id": "dec",
                  "on_tap": [{ "decrement": { "state": "count", "min": 0 } }] }
            ]
        }),
        "signup_form" => json!({
            "schema_version": 2,
            "screen": { "title": "Sign up" },
            "state": [
                { "name": "name", "type": "String", "initial": "" },
                { "name": "email", "type": "String", "initial": "" },
                { "name": "welcome", "type": "String", "initial": "" }
            ],
            "derived": [
                { "name": "email_error", "value": { "message_if": {
                    "when": { "all": [{ "not": { "is_empty": "email" } }, { "not": { "contains": { "of": "email", "value": "@" } } }] },
                    "text": "Enter a valid email" } } }
            ],
            "children": [
                { "kind": "form_field", "label": "Name", "control": { "kind": "text_input", "state": "name", "label": "Name", "test_id": "name" } },
                { "kind": "form_field", "label": "Email", "error": "email_error",
                  "control": { "kind": "text_input", "state": "email", "label": "Email", "test_id": "email" } },
                { "kind": "button", "label": "Create account", "test_id": "submit", "on_tap": [
                    { "if": { "all": [{ "not": { "is_blank": "name" } }, { "contains": { "of": "email", "value": "@" } }] },
                      "then": [{ "set": { "state": "welcome", "value": { "template": "Welcome, {who}!", "with": { "who": { "trimmed": "name" } } } } }] }
                ] },
                { "kind": "reactive_text", "value": "welcome", "test_id": "welcome" }
            ]
        }),
        "validated_form" => json!({
            "schema_version": 2,
            "screen": { "title": "Create an account" },
            "state": [{ "name": "welcome", "type": "String", "initial": "" }],
            "children": [
                { "kind": "field", "name": "email", "label": "Email", "placeholder": "you@example.com", "test_id": "email",
                  "rules": [
                      { "rule": "required", "message": "An address, so a receipt has somewhere to go" },
                      { "rule": "email", "message": "That is not an email address" }
                  ] },
                { "kind": "field", "name": "password", "label": "Password", "password": true, "test_id": "password",
                  "rules": [
                      { "rule": "required", "message": "A password is needed" },
                      { "rule": "min_len", "len": 8, "message": "Eight characters or more" }
                  ] },
                { "kind": "field", "name": "again", "label": "Password again", "password": true, "test_id": "again",
                  "rules": [{ "rule": "same_as", "field": "password", "message": "The two do not match" }] },
                { "kind": "button", "label": "Create account", "test_id": "submit", "on_tap": [
                    { "if": { "passes": "form" },
                      "then": [{ "set": { "state": "welcome", "value": { "template": "Welcome, {who}!", "with": { "who": "email" } } } }] }
                ] },
                { "kind": "reactive_text", "value": "welcome", "test_id": "welcome" }
            ]
        }),
        "search_filter" => json!({
            "schema_version": 2,
            "screen": { "title": "Fruit" },
            "gap": "s",
            "constants": [{ "name": "FRUIT", "value": ["Mango", "Banana", "Calamansi", "Durian", "Guava", "Papaya", "Pomelo", "Rambutan"] }],
            "state": [{ "name": "query", "type": "String", "initial": "" }],
            "derived": [{ "name": "found", "value": { "filter_contains": { "of": "FRUIT", "query": "query" } } }],
            "children": [
                { "kind": "text_input", "state": "query", "placeholder": "Search", "label": "Search fruit", "test_id": "query" },
                { "kind": "reactive_text", "template": "{count} results", "with": { "count": { "len": "found" } }, "style": "caption", "test_id": "count" },
                { "kind": "show_when", "when": { "is_empty": "found" }, "child": { "kind": "text", "text": "No matches" } },
                { "kind": "rows", "of": "found" }
            ]
        }),
        "responsive_cards" => json!({
            "schema_version": 2,
            "screen": { "title": "Plans" },
            "constants": [{ "name": "PLANS", "value": ["Free", "Solo", "Team", "Studio", "Company", "Campus"] }],
            "children": [
                { "kind": "grid", "columns": [1, 2, 3], "items": "PLANS",
                  "item": { "kind": "card", "test_id": "card-$n", "children": [{ "kind": "text", "text": "$item", "style": "title" }] } }
            ]
        }),
        "score" => json!({
            "schema_version": 2,
            "screen": { "title": "Score" },
            "state": [
                { "name": "score", "type": "i32", "initial": 0 },
                { "name": "best", "type": "i32", "initial": 0 }
            ],
            "children": [
                { "kind": "reactive_text", "template": "Score {score}", "style": "title", "test_id": "score" },
                { "kind": "reactive_text", "template": "Best {best}", "test_id": "best" },
                { "kind": "button", "label": "Win", "test_id": "win", "on_tap": [
                    { "increment": { "state": "score", "by": 10 } },
                    { "keep_max": { "state": "best", "of": "score" } }
                ] },
                { "kind": "button", "label": "Lose", "variant": "Secondary", "test_id": "lose", "on_tap": [{ "set": { "state": "score", "value": 0 } }] }
            ]
        }),
        _ => return None,
    })
}
