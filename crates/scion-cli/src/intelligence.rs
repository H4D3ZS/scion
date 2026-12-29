//! MCP surface of [`crate::diagnose`] and [`crate::knowledge`].
//!
//! Every tool returns the same structured value as the CLI's `--json`. Files are read only through
//! [`Workspace`], so `--root` confinement applies, and the one tool that writes
//! (`scion_knowledge_record`) is refused under `--read-only`.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use serde_json::{Value, json};

use crate::diagnose::{diagnose, link_knowledge};
use crate::knowledge::{self, KnowledgeBase, Query};
use crate::workspace::Workspace;

/// Whether `name` is one of this module's tools.
pub fn handles(name: &str) -> bool {
    matches!(
        name,
        "scion_diagnose" | "scion_knowledge_search" | "scion_knowledge_show" | "scion_knowledge_record" | "scion_compose"
    )
}

/// Runs one tool. Without a workspace only the bundled knowledge and inline logs are available.
///
/// # Errors
/// On invalid arguments, a path outside the workspace, or a refused record.
pub fn call(name: &str, args: &Value, ws: Option<&Workspace>) -> Result<Value, String> {
    let text = |key: &str| args.get(key).and_then(Value::as_str);
    let flag = |key: &str| args.get(key).and_then(Value::as_bool).unwrap_or(false);
    let need_ws = || ws.ok_or_else(|| "no workspace root: start `scion mcp --root <dir>`".to_string());
    // The project's own entries are files like any other: what is searched is what may be shown.
    let kb = || {
        let mut kb = KnowledgeBase::load(ws.map(Workspace::root));
        if let Some(ws) = ws {
            kb.entries.iter_mut().filter(|entry| entry.source != "bundled").for_each(|entry| ws.mask_value(&mut entry.value));
        }
        kb
    };
    match name {
        "scion_diagnose" => {
            let log = match (text("log"), text("path")) {
                (Some(log), None) => log.to_string(),
                (None, Some(path)) => {
                    let ws = need_ws()?;
                    ws.masked(path, &ws.read_text(path)?)
                }
                _ => return Err("pass exactly one of `log` or `path`".to_string()),
            };
            let mut report = diagnose(&log);
            let kb = kb();
            link_knowledge(&mut report, &kb);
            let ids: Vec<String> = report.diagnoses.iter().flat_map(|d| d.knowledge.iter().cloned()).collect();
            let cards = kb.cards_for(&ids);
            let report = if flag("full") { report } else { report.compact() };
            let mut value = serde_json::to_value(report).map_err(|e| e.to_string())?;
            value["knowledge_cards"] = serde_json::to_value(cards).map_err(|e| e.to_string())?;
            Ok(value)
        }
        "scion_knowledge_search" => {
            let limit = args.get("limit").and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok());
            let query = Query {
                text: text("query").unwrap_or_default().to_string(),
                area: text("area").map(str::to_string),
                diagnostic: text("diagnostic").map(str::to_string),
                limit: limit.unwrap_or(Query::default().limit),
            };
            if query.text.trim().is_empty() && query.area.is_none() && query.diagnostic.is_none() {
                return Err("pass at least one of `query`, `area` or `diagnostic`".to_string());
            }
            Ok(knowledge::search_json(&kb(), &query))
        }
        "scion_knowledge_show" => match text("id") {
            None => Ok(knowledge::list_json(&kb())),
            Some(id) => {
                kb().find(id).map(knowledge::show_json).ok_or_else(|| format!("no knowledge entry `{id}`"))
            }
        },
        "scion_knowledge_record" => {
            let entry = args.get("entry").ok_or("`entry` is required: the knowledge entry as an object")?;
            let recorded = knowledge::record(need_ws()?, entry, flag("dry_run"))?;
            serde_json::to_value(recorded).map_err(|e| e.to_string())
        }
        "scion_compose" => {
            let v2 = flag("v2");
            if flag("schema") {
                let schema = if v2 { crate::semantic::guide() } else { crate::compose::schema() };
                return Ok(json!({ "schema": schema, "examples": crate::compose::EXAMPLES }));
            }
            if let Some(name) = text("example") {
                return crate::compose::example_value(name, v2);
            }
            let plan = args.get("plan").ok_or("`plan` is required: the screen plan as an object (`schema: true` describes it)")?;
            let write_to = text("write_to");
            let dry_run = flag("dry_run");
            let root = match write_to {
                Some(_) => {
                    let ws = need_ws()?;
                    if ws.is_read_only() && !dry_run {
                        return Err("workspace is read-only: scion_compose cannot write (pass dry_run)".to_string());
                    }
                    Some(ws.root())
                }
                None => None,
            };
            let options = crate::compose::Options { root, write_to, force: flag("force"), dry_run };
            // A defective plan is an answer, not a transport error: the problems come back structured.
            match crate::compose::compose(plan, &options) {
                Ok(composed) => serde_json::to_value(composed).map_err(|e| e.to_string()),
                Err(e @ crate::compose::ComposeError::Write { .. }) => Err(e.to_string()),
                Err(e) => {
                    let known = match &e {
                        crate::compose::ComposeError::Invalid { problems } => crate::compose::knowledge_for(problems),
                        _ => Vec::new(),
                    };
                    let mut value = serde_json::to_value(e).map_err(|e| e.to_string())?;
                    if !known.is_empty() {
                        value["knowledge"] = json!(known);
                    }
                    Ok(value)
                }
            }
        }
        other => Err(format!("unknown MCP tool '{other}'")),
    }
}

/// `tools/list` entries for this module.
pub fn tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "scion_compose",
            "description": "Render a screen from a validated plan. `schema: true` gives the format, `example: <name>` a valid plan (`v2: true`: typed operations), `plan` (+ `write_to`, `dry_run`, `force`) renders. Defects have codes.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "plan": { "type": "object" },
                    "write_to": { "type": "string" },
                    "dry_run": { "type": "boolean" },
                    "force": { "type": "boolean" },
                    "schema": { "type": "boolean" },
                    "v2": { "type": "boolean" },
                    "example": { "type": "string", "enum": crate::compose::EXAMPLES }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "scion_diagnose",
            "description": "Classify a failed build, test, deploy or run from its log. Deterministic: returns a stable id, root-cause class, the exact matched lines, a fix, matching knowledge entries, and a status. `verified` means the evidence proves the cause, `probable` means confirm it first, `unknown` means no cause is claimed.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "log": { "type": "string", "description": "The captured output: plain text, cargo --message-format=json, or the JSON of scion check / doctor / verify." },
                    "path": { "type": "string", "description": "Workspace-relative path of a captured log, instead of `log`." },
                    "full": { "type": "boolean", "description": "Return every diagnosis and evidence line (default: three of each)." }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "scion_knowledge_search",
            "description": "Search verified past investigations by symptom text, diagnostic id or area. Each hit says which section matched and why. Search before investigating a build, storage, toolchain or motion problem.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Symptom text, e.g. a line from the log." },
                    "diagnostic": { "type": "string", "description": "A diagnostic id from scion_diagnose, e.g. `build.cargo-race`." },
                    "area": { "type": "string", "description": "Only entries in this area, e.g. `build` or `motion`." },
                    "limit": { "type": "integer", "minimum": 1, "description": "Maximum hits (default 3)." }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "scion_knowledge_show",
            "description": "Return one whole knowledge entry, or list all entries when `id` is omitted.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "Entry id or its four-digit number." }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "scion_knowledge_record",
            "description": "Validate a new knowledge entry and write it as one new file under ai/knowledge/ for review. Refused under --read-only, and without a reproduction, evidence in the project and an existing regression test; `resolved` needs a `scion knowledge receipt` per cited test on this commit, else use `open`. Never overwrites or edits anything else.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "entry": { "type": "object", "description": "The entry. Omit `id` to have one assigned. Use an existing entry as the model." },
                    "dry_run": { "type": "boolean", "description": "Validate only; write nothing." }
                },
                "required": ["entry"],
                "additionalProperties": false
            }
        }),
    ]
}
