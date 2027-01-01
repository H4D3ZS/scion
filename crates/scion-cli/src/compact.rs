//! Small default payloads for the MCP tools: what changed instead of the whole tree.

use serde_json::{Map, Value, json};

/// Removes `null`s and empty lists from every node of an `inspect_tree` payload.
#[must_use]
pub fn drop_empty(mut tree: Value) -> Value {
    for node in tree["nodes"].as_array_mut().into_iter().flatten() {
        if let Some(fields) = node.as_object_mut() {
            fields.retain(|_, v| !v.is_null() && v.as_array().is_none_or(|a| !a.is_empty()));
        }
    }
    tree
}

/// `value` without the fields that say nothing.
#[must_use]
pub fn without_nulls(mut value: Value) -> Value {
    if let Some(fields) = value.as_object_mut() {
        fields.retain(|_, v| !v.is_null());
    }
    value
}

/// Replaces the `tree` of an event tool's `result` with the nodes that differ from `before`.
#[must_use]
pub fn changes_only(before: &Value, mut result: Value) -> Value {
    let Some(tree) = result.as_object_mut().and_then(|fields| fields.remove("tree")) else {
        return result;
    };
    let old = before["nodes"].as_array().map_or(&[][..], Vec::as_slice);
    let new = tree["nodes"].as_array().map_or(&[][..], Vec::as_slice);
    let find = |nodes: &[Value], id: &Value| nodes.iter().find(|n| n["node_id"] == *id).cloned();
    let mut changed = Vec::new();
    for node in new {
        match find(old, &node["node_id"]) {
            None => changed.push(node.clone()),
            Some(previous) if previous != *node => changed.push(difference(&previous, node)),
            Some(_) => {}
        }
    }
    let removed: Vec<Value> =
        old.iter().map(|n| n["node_id"].clone()).filter(|id| find(new, id).is_none()).collect();
    result["changed"] = drop_empty(json!({ "nodes": changed }))["nodes"].take();
    result["removed"] = json!(removed);
    result
}

/// The fields of `new` that differ from `old`, with the ones that identify the node. A field that
/// went away is `""`, since `null`s are dropped.
fn difference(old: &Value, new: &Value) -> Value {
    let mut out = Map::new();
    for (key, value) in new.as_object().into_iter().flatten() {
        if matches!(key.as_str(), "node_id" | "tag") {
            out.insert(key.clone(), value.clone());
        } else if old[key.as_str()] != *value {
            out.insert(key.clone(), if value.is_null() { json!("") } else { value.clone() });
        }
    }
    Value::Object(out)
}
