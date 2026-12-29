//! What `scion mcp` may never say: what was typed into a masked field, a credential in a file or in a
//! store, and the passwords in its own environment.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use scion_cli::knowledge::{KnowledgeBase, validate_structure};
use scion_cli::mcp::McpServer;
use scion_cli::workspace::Workspace;
use scion_core::{Bloc, Effect};
use scion_net::{Request, Response};
use serde_json::{Value, json};

const SECRET: &str = "hunter2-correct-horse";

fn tool_call(name: &str, args: &Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": args } })
}

/// The whole answer as text, whether it is a result or an error.
fn ask(server: &mut McpServer, name: &str, args: Value) -> String {
    server.handle_request(&tool_call(name, &args)).unwrap().to_string()
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("scion-mcp-secrets-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).unwrap();
    dir
}

fn sign_in() -> McpServer {
    McpServer::with_builder(|rt| {
        rt.build(|cx| {
            let secret = cx.create_signal(String::new());
            let name = cx.create_signal(String::new());
            cx.screen(|cx| {
                cx.text_input(secret).font_family("scion:secure").tag("password");
                cx.text_input(name).tag("name");
                cx.text("Sign in").tag("title");
            });
        });
    })
}

#[test]
fn what_is_typed_into_a_masked_field_is_in_no_answer() {
    let mut server = sign_in();
    let typed = |tag: &str, text: &str| json!({ "tag": tag, "text": text, "tree": true });
    let mut answers = vec![
        ask(&mut server, "type_text", typed("password", SECRET)),
        ask(&mut server, "type_text", json!({ "tag": "password", "text": SECRET })),
        // Typing where nothing can be typed is an error, and it does not repeat the text either.
        ask(&mut server, "type_text", typed("title", SECRET)),
    ];
    answers.push(ask(&mut server, "type_text", typed("name", "ada")));
    assert!(answers[3].contains("ada"), "an open field is shown: {}", answers[3]);
    for tool in ["inspect_tree", "get_signals"] {
        let answer = ask(&mut server, tool, json!({}));
        assert!(answer.contains("[REDACTED]") && answer.contains("ada"), "{tool}: {answer}");
        answers.push(answer);
    }
    answers.push(ask(&mut server, "focus_node", json!({ "tag": "password", "tree": true })));
    for answer in answers {
        assert!(!answer.contains("hunter2"), "{answer}");
    }
}

/// The user may look at a password. An agent that reads the tree at that moment does not get it: a field
/// that was ever masked stays one for everybody but the screen.
#[test]
fn a_password_the_user_has_shown_is_still_in_no_answer() {
    let mut server = McpServer::with_builder(|rt| {
        rt.build(|cx| {
            let (secret, shown) = (cx.create_signal(String::new()), cx.create_signal(false));
            cx.screen(|cx| {
                cx.text_input(secret).tag("password").font_family("scion:secure").reactive(move |patch| {
                    let family = (!shown.get()).then(|| "scion:secure".to_string());
                    patch.set_text_style(scion_core::ResolvedTextStyle {
                        font_family: family,
                        ..scion_core::ResolvedTextStyle::default()
                    });
                });
                cx.button("Show").tag("eye").on_tap(move || shown.set(true));
            });
        });
    });
    let mut answers = vec![ask(&mut server, "type_text", json!({ "tag": "password", "text": SECRET, "tree": true }))];
    answers.push(ask(&mut server, "tap_node", json!({ "tag": "eye", "tree": true })));
    // The field is open on the screen now.
    for tool in ["inspect_tree", "get_signals"] {
        let answer = ask(&mut server, tool, json!({}));
        assert!(answer.contains("[REDACTED]"), "{tool}: {answer}");
        answers.push(answer);
    }
    answers.push(ask(&mut server, "focus_node", json!({ "tag": "password", "tree": true })));
    for answer in answers {
        assert!(!answer.contains("hunter2"), "{answer}");
    }
}

struct SignIn;

#[derive(Debug, Default)]
struct Draft {
    user: String,
    password: String,
}

#[derive(Debug)]
enum Typed {
    User(String),
    PasswordChanged(String),
}

impl Bloc for SignIn {
    type State = Draft;
    type Event = Typed;

    fn reduce(state: &mut Draft, event: Typed) -> Effect<Typed> {
        match event {
            Typed::User(text) => state.user = text,
            Typed::PasswordChanged(text) => state.password = text,
        }
        Effect::none()
    }
}

#[test]
fn a_store_shows_its_state_and_history_without_the_password() {
    let mut server = McpServer::with_builder(|rt| {
        let store = rt.create_debug_store::<SignIn>(Draft::default());
        store.dispatch(Typed::User("ada".to_string()));
        store.dispatch(Typed::PasswordChanged(SECRET.to_string()));
        rt.build(|cx| {
            cx.screen(|cx| {
                cx.text("Sign in");
            });
        });
        // The app itself still has it.
        assert!(store.with_state(|draft| draft.user == "ada" && draft.password == SECRET));
    });
    let answer = ask(&mut server, "get_stores", json!({}));
    assert!(answer.contains("ada") && answer.contains("PasswordChanged([REDACTED])"), "{answer}");
    assert!(!answer.contains("hunter2"), "{answer}");
}

struct Sync;

/// What an app keeps when it tries a request again later: the request itself, and the last answer.
#[derive(Debug, Default)]
struct Outbox {
    waiting: Vec<Request>,
    last: Option<Response>,
}

impl Bloc for Sync {
    type State = Outbox;
    type Event = Request;

    fn reduce(state: &mut Outbox, request: Request) -> Effect<Request> {
        state.waiting.push(request);
        state.last = Some(Response {
            status: 200,
            headers: vec![("set-cookie".to_string(), format!("session={SECRET}"))],
            body: SECRET.as_bytes().to_vec(),
        });
        Effect::none()
    }
}

/// `Request` and `Response` print what they hold. Whether or not they stop doing so, the answer does not.
#[test]
fn a_request_in_a_store_is_shown_without_its_session() {
    let mut server = McpServer::with_builder(|rt| {
        let store = rt.create_debug_store::<Sync>(Outbox::default());
        store.dispatch(
            Request::post(format!("https://api.example.com/orders?ticket={SECRET}"))
                .header("Authorization", format!("Bearer {SECRET}"))
                .header("X-Session", SECRET)
                .body(SECRET.as_bytes().to_vec()),
        );
        rt.build(|cx| {
            cx.screen(|cx| {
                cx.text("Orders");
            });
        });
        assert!(store.with_state(|outbox| outbox.waiting.len() == 1 && outbox.last.is_some()));
    });
    let answer = ask(&mut server, "get_stores", json!({}));
    assert!(answer.contains("https://api.example.com/orders") && answer.contains("X-Session"), "{answer}");
    // `Debug` prints a body as numbers.
    let as_numbers = format!("{:?}", &SECRET.as_bytes()[..6]);
    assert!(!answer.contains("hunter2") && !answer.contains(as_numbers.trim_matches(['[', ']'])), "{answer}");
}

fn server_at(root: &Path) -> McpServer {
    McpServer::new_hello_lippie().with_workspace(Workspace::open(root, true).unwrap())
}

#[test]
fn a_search_shows_the_line_and_not_the_credential_in_it() {
    let root = temp("search");
    fs::write(root.join(".env"), format!("NEEDLE_ANYTHING={SECRET}\n")).unwrap();
    fs::write(root.join("key.properties"), format!("storePassword={SECRET} NEEDLE\n")).unwrap();
    fs::write(root.join("AuthKey.p8"), "NEEDLE\n").unwrap();
    let code = "fn sign_in(password: &str, token: Token) {} // NEEDLE";
    fs::write(root.join("src/lib.rs"), format!("{code}\nconst C: C = C {{ password: \"{SECRET}\" }}; // NEEDLE\n")).unwrap();
    let mut server = server_at(&root);
    let mut find = |extensions: Value| ask(&mut server, "search", json!({ "query": "NEEDLE", "extensions": extensions }));
    let answer = find(json!(["", "properties", "rs"]));
    for path in [".env", "key.properties", "src/lib.rs"] {
        assert!(answer.contains(path), "{path}: {answer}");
    }
    assert!(answer.contains(code), "a line without a credential is unchanged: {answer}");
    assert!(!answer.contains("hunter2"), "{answer}");
    assert!(find(json!(["p8"])).contains("does not open .p8 files"));
    let _ = fs::remove_dir_all(&root);
}

/// Whether a line is found would otherwise say whether a guess at its password is right, one letter at a time.
#[test]
fn a_search_does_not_say_whether_a_guess_at_a_masked_value_is_right() {
    let root = temp("oracle");
    let token = format!("ghp_{}", "hunter2".repeat(5));
    let padding = "x".repeat(390);
    let key = "-----BEGIN PRIVATE KEY-----\nMIIhunter2AAAA\nhunter2BBBB==\n-----END PRIVATE KEY-----\n";
    for (file, text) in [
        ("settings.toml", format!("password = \"{SECRET}\"\n")),
        ("src/lib.rs", format!("const C: C = C {{ password: \"{SECRET}\" }}; // sign in\n")),
        (".env", format!("ANYTHING={SECRET}\n# password: {SECRET}\n")),
        // The token starts where the line is cut off.
        ("long.md", format!("{padding} {token}\n")),
        ("notes.md", format!("The deploy key:\n{key}after it\n")),
    ] {
        fs::write(root.join(file), text).unwrap();
    }
    let mut server = server_at(&root);
    let mut find = |query: &str| {
        let mut answer = server.handle_request(&tool_call("search", &json!({ "query": query, "extensions": ["", "toml", "rs", "md"] }))).unwrap();
        let found = answer["result"]["structuredContent"].as_object_mut().unwrap();
        // The question is in the answer, and is the only thing that may differ.
        assert_eq!(found.remove("query").unwrap(), query);
        Value::Object(found.clone())
    };
    for (before, right, wrong) in [
        ("password = \"", "h", "x"),
        ("password = \"", SECRET, "hunter3-correct-horse"),
        ("password: \"", "h", "x"),
        ("password: ", "h", "x"),
        ("ANYTHING=", "h", "x"),
        ("", "hunter2", "hunter3"),
        ("", "ghp_h", "ghp_x"),
        ("", "MIIh", "MIIx"),
        ("", "BBBB==", "CCCC=="),
    ] {
        assert_eq!(find(&format!("{before}{right}")), find(&format!("{before}{wrong}")), "{before}{right}");
    }
    // What is not masked still finds its line, and the line is shown without the value.
    for (query, file, hits) in [("password", "settings.toml", 3), ("// sign in", "src/lib.rs", 1), ("ANYTHING", ".env", 1), ("xxx ", "long.md", 1), ("deploy key", "notes.md", 1), ("after it", "notes.md", 1)] {
        let answer = find(query);
        assert_eq!(answer["hits"].as_array().unwrap().len(), hits, "{query}: {answer}");
        let answer = answer.to_string();
        assert!(answer.contains(file) && !answer.contains("hunter2") && !answer.contains("ghp_h"), "{query}: {answer}");
    }
    let _ = fs::remove_dir_all(&root);
}

/// The other tools that read a file of the project, or compare one with what the agent sends.
#[test]
fn no_other_tool_shows_or_confirms_a_credential_in_a_file() {
    let root = temp("tools");
    let lib = format!("const C: C = C {{ password: \"{SECRET}\" }};\n");
    fs::create_dir_all(root.join("crates/app/src")).unwrap();
    fs::write(root.join("crates/app/src/home.rs"), &lib).unwrap();
    fs::write(root.join(".env"), format!("ANYTHING=error: {SECRET}\n")).unwrap();
    fs::create_dir_all(root.join("ai/knowledge")).unwrap();
    let mut entry = KnowledgeBase::load(None).find("0012").unwrap().value.clone();
    entry["id"] = json!("9001-by-hand");
    entry["title"] = json!("Zanzibar");
    entry["symptoms"] = json!([format!("password: {SECRET}")]);
    fs::write(root.join("ai/knowledge/9001-by-hand.json"), entry.to_string()).unwrap();
    let mut server = McpServer::new_hello_lippie().with_workspace(Workspace::open(&root, false).unwrap());

    // The plan's diff against the file that is there.
    let plan: Value = {
        let example = server.handle_request(&tool_call("scion_compose", &json!({ "example": "counter" }))).unwrap();
        example["result"]["structuredContent"].clone()
    };
    let diff = ask(&mut server, "scion_compose", json!({ "plan": plan, "write_to": "crates/app/src/home.rs", "dry_run": true }));
    assert!(diff.contains("-const C: C = C { password: "), "the line is in the diff: {diff}");
    let log = ask(&mut server, "scion_diagnose", json!({ "path": ".env", "full": true }));
    let shown = ask(&mut server, "scion_knowledge_show", json!({ "id": "9001-by-hand" }));
    assert!(shown.contains("Zanzibar"), "{shown}");
    for answer in [&diff, &log, &shown] {
        assert!(!answer.contains("hunter2"), "{answer}");
    }
    // An entry is found by the words that are shown of it.
    let mut found = |words: &str| ask(&mut server, "scion_knowledge_search", json!({ "query": words })).contains("9001-by-hand");
    assert!(found("Zanzibar") && !found("hunter2") && !found("hunter3"));

    // A patch has to give the whole line, so a refusal says nothing about a part of the value, and it quotes nothing.
    let mut patch = |line: &str| ask(&mut server, "patch_apply", json!({ "diff": format!("--- a/crates/app/src/home.rs\n+++ b/crates/app/src/home.rs\n@@ -1,1 +1,1 @@\n-{line}\n+x\n") }));
    let refused = patch("const C: C = C { password: \"h");
    assert_eq!(refused, patch("const C: C = C { password: \"x"));
    assert!(refused.contains("does not match the file") && !refused.contains("hunter2"), "{refused}");
    assert_eq!(fs::read_to_string(root.join("crates/app/src/home.rs")).unwrap(), lib);
    let _ = fs::remove_dir_all(&root);
}

/// The server is started as a developer's machine starts it: with the signing password set.
#[test]
fn a_password_in_the_environment_is_in_no_answer() {
    let root = temp("environment");
    let from_file = "correct-hunter2-from-a-file";
    fs::write(root.join("notes.md"), format!("NEEDLE {SECRET} and {from_file}\n")).unwrap();
    fs::write(root.join("pass.txt"), format!("{from_file}\n")).unwrap();
    let mut mcp = Command::new(env!("CARGO_BIN_EXE_scion"))
        .args(["mcp", "--read-only", "--root"])
        .arg(&root)
        .env("SCION_IOS_P12_PASSWORD", SECRET)
        .env("SCION_ANDROID_KEYSTORE_PASS_FILE", root.join("pass.txt"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let ask = tool_call("search", &json!({ "query": "NEEDLE" }));
    let refused = tool_call(&format!("no-such-tool-{SECRET}"), &json!({}));
    writeln!(mcp.stdin.take().unwrap(), "{ask}\n{refused}").unwrap();
    let out = mcp.wait_with_output().unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    assert_eq!((text.lines().count(), text.matches("[REDACTED]").count()), (2, 5), "{text}");
    assert!(text.contains("NEEDLE") && !text.contains("hunter2"), "{text}");
    let _ = fs::remove_dir_all(&root);
}

/// Such a password is masked wherever it stands, so nothing in the file says so: `NEEDLE h` must not find it.
#[test]
fn a_password_in_the_environment_cannot_be_searched_for() {
    let root = temp("environment-search");
    fs::write(root.join("notes.md"), format!("NEEDLE {SECRET}\n")).unwrap();
    let mut mcp = Command::new(env!("CARGO_BIN_EXE_scion"))
        .args(["mcp", "--read-only", "--root"])
        .arg(&root)
        .env("SCION_IOS_P12_PASSWORD", SECRET)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let asked: Vec<String> = ["NEEDLE h", "NEEDLE x", "NEEDLE"].map(|query| tool_call("search", &json!({ "query": query })).to_string()).into();
    writeln!(mcp.stdin.take().unwrap(), "{}", asked.join("\n")).unwrap();
    let out = mcp.wait_with_output().unwrap();
    let answers: Vec<Value> = String::from_utf8(out.stdout).unwrap().lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    let hits = |at: usize| &answers[at]["result"]["structuredContent"]["hits"];
    assert_eq!((hits(0), hits(1)), (&json!([]), &json!([])));
    assert_eq!(hits(2)[0]["text"], "NEEDLE [REDACTED]", "{answers:?}");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_knowledge_entry_written_by_hand_cannot_hold_a_credential() {
    let good = KnowledgeBase::load(None).find("0012").unwrap().value.clone();
    assert!(validate_structure(&good).errors.is_empty());
    for symptom in ["apksigner --ks-pass pass:hunter2", "Authorization: Bearer hunter2-hunter2-hunter2", "PRIVATE_KEY=hunter2"] {
        let mut entry = good.clone();
        entry["symptoms"] = json!([symptom]);
        let errors = validate_structure(&entry).errors;
        assert!(errors.iter().any(|e| e.contains("a credential")), "{symptom}: {errors:?}");
    }
}
