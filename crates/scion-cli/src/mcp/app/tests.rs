//! The app's half in this process, and the server's half against programs that answer badly. The whole way, with a scaffolded
//! app that is built, driven, changed and built again, is `cli_tests::mcp_drives_a_scaffolded_app_to_a_verified_change`.

use scion_router::{Route, RouteFixture, Router};
use scion_ui::prelude::*;

use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Screen {
    Home,
    Product(u32),
    Scanner,
}

impl Route for Screen {
    fn route_id(&self) -> String {
        match self {
            Self::Home => "home".into(),
            Self::Product(id) => format!("product/{id}"),
            Self::Scanner => "scanner".into(),
        }
    }

    fn from_route_id(id: &str) -> Option<Self> {
        match id {
            "home" => Some(Self::Home),
            other => other.strip_prefix("product/")?.parse().ok().map(Self::Product),
        }
    }

    fn parse_deep_link(url: &str) -> Option<Self> {
        Self::from_route_id(url.strip_prefix("shop://")?)
    }

    fn every_route() -> Vec<RouteFixture<Self>> {
        vec![Self::Home.into(), Self::Product(7).into(), RouteFixture::new(Self::Scanner).unsupported("needs a camera")]
    }
}

fn shop(rt: &mut Runtime) {
    let theme = Theme::for_mode(rt.viewport().dark_mode);
    let mode = if rt.viewport().dark_mode { "dark" } else { "light" };
    rt.build(move |cx| {
        let router = Router::create(cx, Screen::Home);
        RouterHost::new(router).mount(cx, move |cx, screen| match screen {
            Screen::Home => {
                let (name, password, open) = (cx.use_state(String::new()), cx.use_state(String::new()), cx.use_state(false));
                cx.vstack(move |cx| {
                    cx.text(format!("It is {mode}")).test_id("mode");
                    cx.text_input(name).test_id("name").a11y_label("Name").min_height(44.0);
                    cx.text_input(password).test_id("password").font_family("scion:secure").a11y_label("Password").min_height(44.0);
                    cx.hstack(|cx| {
                        cx.text("Open it");
                    })
                    .min_height(44.0)
                    .a11y_label("Opens the panel")
                    .on_tap(move || open.set(true));
                    cx.text("The panel").test_id("panel").reactive(move |patch| patch.set_hidden(!open.get()));
                    cx.text("Too small to hit").on_tap(|| {});
                });
            }
            Screen::Product(id) => {
                cx.text(format!("Product {id}")).text_style(TextStyle::title(theme));
            }
            Screen::Scanner => {}
        });
    });
}

fn call(server: &mut McpServer, name: &str, args: Value) -> Result<Value, String> {
    let request = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": args } });
    let result = server.handle_request(&request).unwrap()["result"].take();
    let text = result["content"][0]["text"].as_str().unwrap().to_owned();
    if result["isError"] == true { Err(text) } else { Ok(serde_json::from_str(&text).unwrap()) }
}

fn texts(server: &mut McpServer) -> Vec<String> {
    let tree = call(server, "inspect_tree", json!({})).unwrap();
    tree["nodes"].as_array().unwrap().iter().filter_map(|node| node["text"].as_str().map(str::to_owned)).collect()
}

#[test]
fn a_route_is_opened_by_its_id_or_a_link_and_the_tree_is_what_can_be_seen() {
    let mut server = McpServer::for_app(shop);
    let opened = call(&mut server, OPEN, json!({})).unwrap();
    assert_eq!(opened["shown"], json!(["home"]), "{opened}");
    assert_eq!(opened["routes"], json!(["home", "product/7", "scanner"]));
    let tree = call(&mut server, "inspect_tree", json!({})).unwrap();
    assert!(tree["hidden_nodes"].as_u64().unwrap() >= 1 && !tree.to_string().contains("The panel"), "{tree}");
    assert!(call(&mut server, "inspect_tree", json!({ "all": true })).unwrap().to_string().contains("The panel"));

    // A finger on the text of a row taps the row, and what comes up is in the answer.
    let tapped = call(&mut server, "tap_node", json!({ "tag": "Open it" })).unwrap();
    let up = tapped["changed"].as_array().unwrap().iter().find(|node| node["test_id"] == "panel").cloned().unwrap();
    assert!(up["text"] == "The panel" && up["hidden"].is_null(), "{tapped}");
    assert!(texts(&mut server).contains(&"The panel".to_owned()));

    for (route, text) in [("product/7", "Product 7"), ("product/12", "Product 12"), ("shop://product/42", "Product 42")] {
        let opened = call(&mut server, OPEN, json!({ "route": route })).unwrap();
        assert!(opened["shown"][0].as_str().unwrap().starts_with("product/") && texts(&mut server).contains(&text.to_owned()), "{route}: {opened}");
    }
    assert!(call(&mut server, OPEN, json!({ "route": "nowhere" })).unwrap_err().contains("home, product/7, scanner"));
    assert!(call(&mut server, OPEN, json!({ "route": "scanner" })).unwrap_err().contains("needs a camera"));
}

#[test]
fn what_nobody_can_see_cannot_be_tapped() {
    let mut server = McpServer::for_app(shop);
    let error = call(&mut server, "tap_node", json!({ "tag": "panel" })).unwrap_err();
    assert!(error.contains("hidden"), "{error}");
    assert!(call(&mut server, "tap_node", json!({ "tag": "mode" })).unwrap_err().contains("neither is anything around it"));
}

/// The new build of an app begins where the old one was left. A password is not taken along, and is in no answer.
#[test]
fn a_new_build_goes_on_where_the_old_one_was() {
    let mut old = McpServer::for_app(shop);
    call(&mut old, "type_text", json!({ "tag": "name", "text": "Ada" })).unwrap();
    call(&mut old, "type_text", json!({ "tag": "password", "text": "hunter2-correct" })).unwrap();
    let left = call(&mut old, LEAVE, json!({})).unwrap();
    assert!(!left.to_string().contains("hunter2"), "{left}");
    let mut new = McpServer::for_app(shop);
    call(&mut new, OPEN, left).unwrap();
    let shown = texts(&mut new);
    assert!(shown.contains(&"Ada".to_owned()) && !shown.join(" ").contains("hunter2"), "{shown:?}");
}

/// An app reads the appearance when it is built, so a host builds it again when that changes.
#[test]
fn a_change_of_the_appearance_builds_the_app_again_and_keeps_what_was_typed() {
    let mut server = McpServer::for_app(shop);
    call(&mut server, "type_text", json!({ "tag": "name", "text": "Ada" })).unwrap();
    assert!(texts(&mut server).contains(&"It is light".to_owned()));
    call(&mut server, "set_viewport", json!({ "dark_mode": true })).unwrap();
    let shown = texts(&mut server);
    assert!(shown.contains(&"It is dark".to_owned()) && shown.contains(&"Ada".to_owned()), "{shown:?}");
}

#[test]
fn a_finding_says_where_it_is_written_and_no_password() {
    let mut server = McpServer::for_app(shop);
    call(&mut server, "type_text", json!({ "tag": "password", "text": "hunter2-correct" })).unwrap();
    let mut audit = call(&mut server, AUDIT, json!({})).unwrap();
    assert!(!audit.to_string().contains("hunter2"), "{audit}");
    assert_eq!(audit["passed"], false);
    let small = |audit: &Value| audit["findings"].as_array().unwrap().iter().find(|f| f["kind"] == "touch_target_too_small").cloned().unwrap();
    assert_eq!(small(&audit)["look_for"][0], "Too small to hit", "{audit}");

    let dir = TempDirGuard::new("written_at").unwrap();
    for (path, text) in [("src/home.rs", "fn home() {\n    cx.text(\"Too small to hit\");\n}\n"), ("tests/app.rs", "shows(\"Too small to hit\");\n")] {
        fs::create_dir_all(dir.path().join(path).parent().unwrap()).unwrap();
        fs::write(dir.path().join(path), text).unwrap();
    }
    point_at_source(&mut audit, &Workspace::open(dir.path(), false).unwrap());
    let small = small(&audit);
    assert_eq!(small["written_at"], json!(["src/home.rs:2"]), "{small}");
    assert!(small["look_for"].is_null() && !audit.to_string().contains("look_for"));
}

#[cfg(unix)]
fn program(text: &str) -> Result<Running, String> {
    let mut command = std::process::Command::new("sh");
    command.args(["-c", text]);
    Running::start(command, Source::default())
}

/// The app an agent drives is the real one: a tap on "Pay" is a request to the real server.
#[cfg(target_os = "macos")]
#[test]
fn the_app_reaches_this_computer_and_no_other_until_the_developer_says_so() {
    let here = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = here.local_addr().unwrap().port();
    let dir = TempDirGuard::new("reach").unwrap();
    let connect = |reach: Reach, to: &str| {
        let mut app = std::process::Command::new("/bin/bash");
        app.args(["-c", &format!("exec 3<>/dev/tcp/{to} && echo \"$KEPT in $PWD\"")]).env("KEPT", "kept").current_dir(dir.path());
        let ran = reach.hold(app).output().unwrap();
        (ran.status.success(), String::from_utf8_lossy(&ran.stdout).into_owned() + &String::from_utf8_lossy(&ran.stderr))
    };
    let held = Reach::of(false);
    assert_eq!((held, Reach::of(true)), (Reach::ThisComputer, Reach::Allowed));
    // An address that belongs to nobody, so that nothing is sent to anybody when this fails.
    let (reached, why) = connect(held, "192.0.2.1/443");
    assert!(!reached && why.contains("Operation not permitted"), "{why}");
    for this in ["127.0.0.1", "localhost"] {
        let (reached, said) = connect(held, &format!("{this}/{port}"));
        assert!(reached && said.starts_with("kept in ") && said.contains("reach"), "{this}: {said}");
    }
    // Nor does a name get out. With the look-up free it is found, and then the connection is refused in other words. A Mac without a
    // network finds no name either way, and there this line proves nothing.
    let (reached, why) = connect(held, "example.com/80");
    assert!(!reached && why.contains("nodename nor servname provided"), "{why}");

}

/// Whatever an app prints is not taken for an answer, and an app that ends says what it said last.
#[cfg(unix)]
#[test]
fn an_app_that_ends_leaves_its_last_words_and_what_it_prints_is_a_log() {
    let answer = r#"{"id":1,"jsonrpc":"2.0","result":{"isError":false,"structuredContent":{"ok":true}}}"#;
    let mut running = program(&format!("read q; echo 'hello api_key=abcdefgh12345678'; printf 'no end'; printf '\\n%s\\n' '{answer}'; read q; echo 'panicked at src/lib.rs:7' >&2; exit 101")).unwrap();
    assert_eq!(running.call("inspect_tree", &json!({})), Ok(Ok(json!({ "ok": true }))));
    let log = running.log();
    assert_eq!(log.len(), 2, "{log:?}");
    assert!(log[0].starts_with("hello") && !log[0].contains("abcdefgh12345678"), "{log:?}");
    assert_eq!(running.call("inspect_tree", &json!({})), Err(None));
    let why = running.obituary(None);
    assert!(why.contains("101") && why.contains("panicked at src/lib.rs:7") && why.contains(OPEN), "{why}");
}

#[test]
fn a_change_of_a_source_file_is_seen_and_one_of_what_is_built_is_not() {
    let dir = TempDirGuard::new("source_of").unwrap();
    let write = |path: &str, text: &str| {
        fs::create_dir_all(dir.path().join(path).parent().unwrap()).unwrap();
        fs::write(dir.path().join(path), text).unwrap();
    };
    write("src/lib.rs", "one");
    write("target/debug/app", "one");
    let source_of = || state_of(&[dir.path().to_path_buf()]);
    let first = source_of();
    write("target/debug/app", "another");
    write(".git/index", "x");
    assert_eq!(source_of(), first);
    write("src/lib.rs", "another");
    assert_ne!(source_of(), first);
}

/// An app in a workspace is built with crates that do not lie below it, and an edit of one was not seen.
#[test]
fn a_crate_beside_the_app_is_source_of_the_app() {
    let dir = TempDirGuard::new("beside").unwrap();
    let write = |path: &str, text: &str| {
        fs::create_dir_all(dir.path().join(path).parent().unwrap()).unwrap();
        fs::write(dir.path().join(path), text).unwrap();
    };
    let krate = |name: &str, needs: &str| format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\n{needs}");
    write("Cargo.toml", "[workspace]\nmembers = [\"apps/shop\", \"crates/shared\", \"crates/other\"]\nresolver = \"3\"\n");
    write("apps/shop/Cargo.toml", &krate("shop", "shared = { path = \"../../crates/shared\" }\n"));
    write("crates/shared/Cargo.toml", &krate("shared", ""));
    write("crates/other/Cargo.toml", &krate("other", ""));
    for file in ["apps/shop/src/lib.rs", "crates/shared/src/lib.rs", "crates/other/src/lib.rs"] {
        write(file, "");
    }
    // Written here: no Cargo that Scion starts may make one. Were it wrong, every member would count, and the edit of `other` be seen.
    let locked = |name: &str, needs: &str| format!("\n[[package]]\nname = \"{name}\"\nversion = \"0.1.0\"\n{needs}");
    let packages = [locked("other", ""), locked("shared", ""), locked("shop", "dependencies = [\n \"shared\",\n]\n")];
    write("Cargo.lock", &format!("version = 4\n{}", packages.concat()));
    let source = Source::of(&dir.path().join("apps/shop"));
    write("crates/other/src/lib.rs", "// of another app");
    assert!(!source.has_changed(), "{:?}", source.places);
    for file in ["apps/shop/src/lib.rs", "crates/shared/src/lib.rs", "Cargo.toml"] {
        let source = Source::of(&dir.path().join("apps/shop"));
        assert!(!source.has_changed(), "before the edit of {file}");
        let text = fs::read_to_string(dir.path().join(file)).unwrap();
        write(file, &(text + "\n# edited"));
        assert!(source.has_changed(), "an edit of {file} is not seen: {:?}", source.places);
        write(file, "");
        write("Cargo.toml", "[workspace]\nmembers = [\"apps/shop\", \"crates/shared\", \"crates/other\"]\nresolver = \"3\"\n");
    }
    // Where Cargo cannot resolve the project, more is looked at and not less.
    fs::remove_file(dir.path().join("Cargo.lock")).unwrap();
    let source = Source::of(&dir.path().join("apps/shop"));
    write("crates/shared/src/lib.rs", "// edited");
    assert!(source.has_changed(), "{:?}", source.places);
}

#[test]
fn the_tools_are_those_of_the_project_and_a_read_only_server_has_none_that_run_it() {
    let dir = TempDirGuard::new("tools_of").unwrap();
    fs::create_dir_all(dir.path().join("src")).unwrap();
    fs::write(dir.path().join("src/lib.rs"), "").unwrap();
    fs::write(dir.path().join("Cargo.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n").unwrap();
    let names = |read_only: bool| {
        let mut server = McpServer::new_hello_lippie().with_workspace(Workspace::open(dir.path(), read_only).unwrap());
        let refused = call(&mut server, "inspect_tree", json!({})).unwrap_err();
        let list = server.handle_request(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" })).unwrap()["result"]["tools"].take();
        let bytes = list.to_string().len();
        let names: Vec<String> = list.as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_owned()).collect();
        (names, refused, bytes)
    };
    let (all, refused, bytes) = names(false);
    assert!([OPEN, AUDIT, PICTURE, "inspect_tree"].iter().all(|tool| all.iter().any(|name| name == tool)) && !all.iter().any(|name| name == "run_verify"), "{all:?}");
    assert!(refused.contains("does not depend on `scion`"), "{refused}");
    // The list is in every request. It has three tools more than that of the reference app, and one less.
    assert!(bytes < 13_800, "{bytes} bytes");
    // Whoever asks for nothing is held where something can hold, an open one says what can happen, and one that runs nothing says nothing.
    let network = |read_only: bool, allowed: bool| {
        McpServer::new_hello_lippie().with_workspace(Workspace::open(dir.path(), read_only).unwrap()).allow_network(allowed).network()
    };
    assert!(network(false, false).unwrap().starts_with(if cfg!(target_os = "macos") { "held" } else { "OPEN" }));
    assert!(network(false, true).unwrap().starts_with("OPEN") && network(false, true).unwrap().contains("pay"));
    assert_eq!((network(true, false), McpServer::new_hello_lippie().network()), (None, None));
    let (reading, refused, _) = names(true);
    assert!(refused.contains("read-only") && !reading.iter().any(|name| handles(name)), "{refused} {reading:?}");
}

#[test]
fn a_picture_is_written_as_mcp_wants_it() {
    assert_eq!([&b"M"[..], b"Ma", b"Man", b"\xfb\xff"].map(base64), ["TQ==", "TWE=", "TWFu", "+/8="]);
}
