//! A virtual iPhone is blocked, and "nothing was started" is a fact here and not a sentence: the program
//! runs beside a listener and two clients that it used to reach, and none of them is touched.
//!
//! R1 to R3 of `docs/evidence/framework-09/windows-ios/rax-vphone/RAX_VPHONE_INTEGRATION_CONTRACT.md`, §7.
//! R4 to R6 need a policy that no program can have, and are beside it in `scion-ios-deploy`.
#![cfg(unix)]

use std::fs;
use std::io::ErrorKind;
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Value, json};

const REASON: &str = "virtual-ios-not-authorized";

/// What Scion used to look for: a daemon on a port, and clients that a listing alone started.
struct Bait {
    dir: PathBuf,
    listeners: Vec<TcpListener>,
    addr: String,
}

impl Bait {
    fn lay(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("scion_virtual_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("X.app")).unwrap();
        fs::create_dir_all(dir.join("vphone")).unwrap();
        // Python never runs it as such: `PATH` leads to a `python3` that leaves the same mark.
        let mark = format!("#!/bin/sh\ntouch '{}'\n", dir.join("started").display());
        fs::create_dir_all(dir.join("bin")).unwrap();
        for client in ["client", "vphone/vphoned.py", "bin/python3"] {
            fs::write(dir.join(client), &mark).unwrap();
            fs::set_permissions(dir.join(client), fs::Permissions::from_mode(0o755)).unwrap();
        }
        fs::write(dir.join("scion.toml"), "[ios]\nallow_virtual = true\nvirtual_ios = \"permitted\"\ntarget = \"vphone\"\n").unwrap();
        let named = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = named.local_addr().unwrap().to_string();
        let mut listeners = vec![named];
        // The port that was probed when nothing was configured.
        match TcpListener::bind("127.0.0.1:1339") {
            Ok(default) => listeners.push(default),
            Err(why) => eprintln!("not executed for port 1339, which is in use: {why}"),
        }
        for listener in &listeners {
            listener.set_nonblocking(true).unwrap();
        }
        Self { dir, listeners, addr }
    }

    /// `scion <args>`, with every variable that ever pointed at a virtual iPhone when `configured`.
    fn command(&self, configured: bool, args: &[&str]) -> Command {
        let mut scion = Command::new(env!("CARGO_BIN_EXE_scion"));
        scion.args(args).current_dir(&self.dir).env("PATH", self.dir.join("bin")).env("HOME", &self.dir);
        if configured {
            scion
                .env("SCION_VPHONE_ADDR", &self.addr)
                .env("SCION_VPHONE_HOME", self.dir.join("vphone"))
                .env("SCION_VPHONE_CLIENT", self.dir.join("client"))
                .env("SCION_VPHONE_CID", "3")
                .env("SCION_VPHONE_SSH", "root@127.0.0.1:22")
                .env("SCION_ALLOW_VIRTUAL_IOS", "1")
                .env("SCION_IOS_PHONYCODE", "1");
        }
        scion
    }

    fn scion(&self, configured: bool, args: &[&str]) -> Output {
        self.command(configured, args).output().unwrap()
    }

    fn assert_untouched(&self, by: &str) {
        for listener in &self.listeners {
            let seen = listener.accept().map(|(_, from)| from);
            assert!(seen.as_ref().is_err_and(|e| e.kind() == ErrorKind::WouldBlock), "{by} connected: {seen:?}");
        }
        assert!(!self.dir.join("started").exists(), "{by} started a client");
    }
}

impl Drop for Bait {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn text(run: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr))
}

#[test]
fn every_operation_on_a_virtual_iphone_is_blocked_and_nothing_is_tried() {
    let bait = Bait::lay("operations");
    for configured in [false, true] {
        for args in [
            &["deploy", "--ios", "--target", "vphone", "--app", "X.app"][..],
            &["deploy", "--ios", "--target", "vphone", "--package", "x", "--launch", "--logs"],
            &["deploy", "--ios", "--target", "vphone", "--no-install", "--launch", "--bundle-id", "a.b"],
            &["deploy", "--ios", "--target", "vphone:127.0.0.1:1339", "--no-install", "--logs"],
            &["run", "--ios", "--target", "virtual", "--package", "x"],
            &["phonycode", "run", "--target", "vphone", "--app", "X.app", "--logs"],
            &["phonycode", "build", "--target", "vphone", "--package", "x"],
            &["phonycode", "screenshot", "--target", "vphone", "--out", "shot.png"],
        ] {
            let run = bait.scion(configured, args);
            let said = text(&run);
            assert!(!run.status.success(), "{args:?} exited 0: {said}");
            assert!(said.contains("blocked: ") && said.contains(REASON), "{args:?}: {said}");
            bait.assert_untouched(&args.join(" "));
        }
        assert!(!bait.dir.join("shot.png").exists());
    }
}

/// Merely listing devices opened a socket to the port, and with `SCION_VPHONE_HOME` set it ran a script.
#[test]
fn a_listing_and_the_doctor_name_the_class_blocked_and_do_not_look_for_one() {
    let bait = Bait::lay("listing");
    for configured in [false, true] {
        let listed = bait.scion(configured, &["devices", "--ios", "--json"]);
        assert!(listed.status.success(), "{}", text(&listed));
        let targets: Value = serde_json::from_slice(&listed.stdout).unwrap();
        assert!(targets.as_array().unwrap().iter().all(|target| target["kind"] != "v_phone"), "{targets}");
        for args in [&["devices", "--ios"][..], &["phonycode", "devices"], &["phonycode", "doctor"]] {
            let said = text(&bait.scion(configured, args));
            assert!(said.contains("virtual iOS execution is not authorized") && said.contains(REASON), "{args:?}: {said}");
        }

        let doctor: Value = serde_json::from_slice(&bait.scion(configured, &["phonycode", "doctor", "--json"]).stdout).unwrap();
        let class = doctor["providers"].as_array().unwrap().iter().find(|p| p["provider"] == "vphone").unwrap();
        assert_eq!((&class["state"], &class["reason"]), (&json!("blocked"), &json!(REASON)));
        assert_eq!((&class["ok"], &class["count"]), (&json!(false), &json!(0)), "an absent provider passed with 0 targets");
        bait.assert_untouched("a listing");
    }
}

#[test]
fn an_agent_is_told_the_same() {
    let bait = Bait::lay("agent");
    let calls = [
        ("scion_ios_deploy", json!({ "app_path": "X.app", "target": "vphone" })),
        ("scion_ios_devices", json!({})),
        ("scion_ios_doctor", json!({})),
    ];
    let requests: String = calls
        .iter()
        .enumerate()
        .map(|(id, (name, arguments))| {
            let params = json!({ "name": name, "arguments": arguments });
            format!("{}\n", json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": params }))
        })
        .collect();
    fs::write(bait.dir.join("requests"), requests).unwrap();
    let mut server = bait.command(true, &["mcp", "--root", "."]);
    let run = server.stdin(fs::File::open(bait.dir.join("requests")).unwrap()).output().unwrap();
    // One answer a line and nothing else, or the client loses the thread.
    let answers: Vec<Value> =
        String::from_utf8_lossy(&run.stdout).lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    assert_eq!(answers.len(), calls.len(), "{answers:?}");
    for (answer, (name, _)) in answers.iter().zip(&calls) {
        let said = answer["result"].to_string();
        assert_eq!(answer["result"]["isError"], json!(*name == "scion_ios_deploy"), "{name}: {said}");
        assert!(said.contains(REASON) && !said.contains("v_phone"), "{name}: {said}");
    }
    bait.assert_untouched("an MCP tool");
}

/// R3 beside what the runs above set: a second policy exists for tests only, so there is nothing that a
/// flag, a variable or a key could choose.
#[test]
fn the_one_policy_of_the_program_is_a_constant() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../scion-ios-deploy/src/target.rs");
    let source = fs::read_to_string(source).unwrap();
    let permitted: Vec<&str> = source.split("permits_virtual: true").collect();
    assert_eq!(permitted.len(), 2, "one policy permits it");
    let declared = permitted[0].rsplit("\n\n").next().unwrap();
    assert!(declared.contains("#[cfg(test)]\n    pub(crate) const PERMITTED"), "{declared}");
    assert!(source.contains("    permits_virtual: bool,") && !source.contains("pub permits_virtual"));
}
