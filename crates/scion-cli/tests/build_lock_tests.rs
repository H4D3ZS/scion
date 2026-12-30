//! The build lock as other processes see it: `scion build-lock`, cleanup commands and the MCP server.
#![cfg(unix)]

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const SIGHUP: i32 = 1;
const SIGINT: i32 = 2;
const SIGKILL: i32 = 9;
const SIGTERM: i32 = 15;

/// A home directory and a project, so no test touches the real locks.
struct Sandbox(PathBuf);

impl Sandbox {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!("scion-lock-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let root = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&root);
        for dir in ["home", "app/src", "bin"] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        let root = fs::canonicalize(root).unwrap();
        // Metadata alone: `cargo` answers it without compiling anything.
        fs::write(root.join("app/Cargo.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[workspace]\n").unwrap();
        fs::write(root.join("app/src/lib.rs"), "").unwrap();
        Self(root)
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.0.join(rel)
    }

    /// `scion` run in the project, with stand-ins in `bin` first on `PATH`.
    fn scion(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_scion"));
        let path = std::env::var("PATH").unwrap_or_default();
        command
            .args(args)
            .current_dir(self.path("app"))
            .env("HOME", self.path("home"))
            .env("PATH", format!("{}:{path}", self.path("bin").display()))
            .env("SCION_CACHE_MAX_GB", "0")
            .env_remove("SCION_BUILD_LOCK_TOKEN")
            .env_remove("SCION_BUILD_LOCK_TIMEOUT")
            .env_remove("CARGO_BUILD_GC_ENABLED")
            .stdin(Stdio::null());
        command
    }

    /// `scion build-lock run <flags> -- sh -c <script>`.
    fn locked(&self, flags: &[&str], script: &str) -> Command {
        let mut args = vec!["build-lock", "run"];
        args.extend(flags);
        args.extend(["--", "sh", "-c", script]);
        self.scion(&args)
    }

    /// Starts a holder and waits until its command runs. The command writes its pid to `pid`.
    fn holder(&self) -> Child {
        let script = format!("echo $$ > {0}.new; mv {0}.new {0}; sleep 60; :", self.path("pid").display());
        let child = self.locked(&[], &script).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        self.wait_for("pid");
        child
    }

    fn wait_for(&self, rel: &str) -> String {
        eventually(rel, || self.path(rel).is_file());
        fs::read_to_string(self.path(rel)).unwrap().trim().to_string()
    }

    fn tool(&self, name: &str, script: &str) {
        let path = self.path("bin").join(name);
        fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// A `cargo` that describes the project and leaves everything else to `script`.
    fn cargo(&self, script: &str) {
        let app = self.path("app").display().to_string();
        let metadata = json!({"workspace_root": app, "target_directory": format!("{app}/target")});
        self.tool(
            "cargo",
            &format!("[ \"$1\" = --locked ] && shift\nif [ \"$1\" = metadata ]; then echo '{metadata}'; exit; fi\n{script}"),
        );
    }

    /// A `cargo` that starts a "rustc" and compiles for ever. Their pids go to `pids`.
    fn endless_cargo(&self) {
        let pids = self.path("pids").display().to_string();
        self.cargo(&format!("[ \"$1\" = check ] || exit 1\nsleep 60 &\necho $$ $! > {pids}.new; mv {pids}.new {pids}\nwait"));
    }

    fn status(&self) -> Value {
        let out = self.scion(&["build-lock", "status", "--json"]).output().unwrap();
        serde_json::from_slice(&out.stdout).unwrap()
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn eventually(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn signal(target: &str, signal: i32) {
    let sent = Command::new("kill").args([&format!("-{signal}"), "--", target]).status().unwrap();
    assert!(sent.success(), "kill -{signal} {target}");
}

fn alive(pid: &str) -> bool {
    let state = Command::new("ps").args(["-o", "stat=", "-p", pid]).output().unwrap();
    let state = String::from_utf8_lossy(&state.stdout).trim().to_string();
    !state.is_empty() && !state.starts_with('Z')
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn many_processes_never_overlap() {
    let sandbox = Sandbox::new();
    let (busy, log) = (sandbox.path("busy"), sandbox.path("log"));
    // `mkdir` is atomic, so it fails exactly when two commands run at once.
    let script = format!(
        "mkdir {0} || echo overlap >> {1}; sleep 0.03; rmdir {0}; echo done >> {1}",
        busy.display(),
        log.display()
    );
    let children: Vec<Child> = (0..16)
        .map(|_| sandbox.locked(&[], &script).stderr(Stdio::null()).spawn().unwrap())
        .collect();
    for mut child in children {
        assert!(child.wait().unwrap().success());
    }
    assert_eq!(fs::read_to_string(log).unwrap(), "done\n".repeat(16));
    assert_eq!(sandbox.status()["locks"], json!([]));
}

#[test]
fn every_member_of_a_workspace_shares_a_lock_and_other_projects_do_not() {
    let sandbox = Sandbox::new();
    fs::write(sandbox.path("app/Cargo.toml"), "[workspace]\nmembers = [\"one\"]\n").unwrap();
    fs::create_dir_all(sandbox.path("app/one/src")).unwrap();
    fs::write(sandbox.path("app/one/Cargo.toml"), "[package]\nname = \"one\"\nversion = \"0.1.0\"\nedition = \"2024\"\n").unwrap();
    fs::write(sandbox.path("app/one/src/lib.rs"), "").unwrap();
    std::os::unix::fs::symlink(sandbox.path("app"), sandbox.path("link")).unwrap();
    fs::create_dir_all(sandbox.path("other")).unwrap();
    let mut holder = sandbox.holder();

    let code = |dir: &str| {
        let dir = sandbox.path(dir).display().to_string();
        sandbox.locked(&["--no-wait", "--dir", &dir], ":").output().unwrap().status.code()
    };
    assert_eq!(code("app/one"), Some(75));
    assert_eq!(code("link"), Some(75));
    assert_eq!(code("other"), Some(0));

    // A shared target directory conflicts on its own, whatever the workspace.
    let target = sandbox.path("app/target").display().to_string();
    let other = sandbox.path("other").display().to_string();
    let args = ["build-lock", "run", "--no-wait", "--dir", &other, "--", "true", "--target-dir", &target];
    assert_eq!(sandbox.scion(&args).output().unwrap().status.code(), Some(75));

    signal(&holder.id().to_string(), SIGTERM);
    holder.wait().unwrap();
}

#[test]
fn contention_names_the_holder_and_exits_75() {
    let sandbox = Sandbox::new();
    let mut holder = sandbox.holder();

    let out = sandbox.locked(&["--no-wait", "--json"], "echo ran").output().unwrap();
    assert_eq!(out.status.code(), Some(75));
    assert!(out.stdout.is_empty(), "the command must not run");
    let busy: Value = serde_json::from_str(stderr(&out).trim()).unwrap();
    assert_eq!(busy["error"], "build-lock-contention");
    assert_eq!(busy["holder"]["pid"], holder.id());
    assert_eq!(busy["orphaned_process_group"], Value::Null);
    assert_eq!(busy["root"], sandbox.path("app").display().to_string());
    assert!(busy["holder"]["command"].as_str().unwrap().starts_with("sh -c ..."));
    assert!(busy["holder"]["acquired_unix_ms"].as_u64().unwrap() > 1_700_000_000_000);

    let start = Instant::now();
    let out = sandbox.locked(&["--timeout", "1"], ":").output().unwrap();
    assert_eq!(out.status.code(), Some(75));
    assert!(start.elapsed() >= Duration::from_secs(1));
    let text = stderr(&out);
    assert!(text.contains("waiting for the build lock") && text.contains(&format!("pid {}", holder.id())), "{text}");

    let status = sandbox.status();
    assert_eq!(status["locks"][0]["state"], "held", "{status}");
    assert_eq!(status["locks"][0]["pid"], holder.id());

    signal(&holder.id().to_string(), SIGTERM);
    holder.wait().unwrap();
    assert_eq!(sandbox.status()["locks"], json!([]));
}

#[test]
fn a_killed_holder_is_recovered_once_its_build_is_gone() {
    let sandbox = Sandbox::new();
    let mut holder = sandbox.holder();
    let build = sandbox.wait_for("pid");
    signal(&holder.id().to_string(), SIGKILL);
    holder.wait().unwrap();

    // The compiler lives on, and still writes to the target directory.
    assert!(alive(&build));
    assert_eq!(sandbox.status()["locks"][0]["state"], "orphaned");
    let out = sandbox.locked(&["--no-wait", "--json"], ":").output().unwrap();
    assert_eq!(out.status.code(), Some(75));
    let busy: Value = serde_json::from_str(stderr(&out).trim()).unwrap();
    assert_eq!(busy["orphaned_process_group"].to_string(), build);

    signal(&format!("-{build}"), SIGKILL);
    eventually("the build to die", || !alive(&build));
    assert_eq!(sandbox.status()["locks"][0]["state"], "stale");
    let out = sandbox.locked(&["--no-wait"], ":").output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert!(stderr(&out).contains(&format!("recovered the build lock on {}", sandbox.path("app").display())));
    let out = sandbox.locked(&["--no-wait"], ":").output().unwrap();
    assert_eq!(stderr(&out), "", "it is reported once");
}

#[test]
fn cleanup_cannot_run_during_a_build() {
    let sandbox = Sandbox::new();
    fs::create_dir_all(sandbox.path("app/target/debug/deps")).unwrap();
    fs::write(sandbox.path("app/target/CACHEDIR.TAG"), "# This file is a cache directory tag created by cargo.\n").unwrap();
    fs::write(sandbox.path("app/target/debug/deps/app"), "test binary").unwrap();
    // The build of another project: `scion clean` has no way to know what it shares.
    fs::create_dir_all(sandbox.path("other")).unwrap();
    let mut holder = sandbox.holder();
    let other = sandbox.path("other").display().to_string();

    for args in [
        &["clean"][..],
        &["clean", &other],
        &["cache", "prune", "--all"],
        &["storage", "clean", "--all", "--cargo"],
        &["gc"],
    ] {
        let out = sandbox.scion(args).env("SCION_BUILD_LOCK_TIMEOUT", "0").output().unwrap();
        assert_eq!(out.status.code(), Some(75), "{args:?}: {}", stderr(&out));
        assert!(stderr(&out).contains(&format!("pid {}", holder.id())), "{}", stderr(&out));
    }
    assert!(sandbox.path("app/target/debug/deps/app").is_file());
    let out = sandbox.scion(&["cache", "prune", "--dry-run"]).env("SCION_BUILD_LOCK_TIMEOUT", "0").output().unwrap();
    assert!(out.status.success(), "a dry run deletes nothing");

    signal(&holder.id().to_string(), SIGTERM);
    holder.wait().unwrap();
    assert!(sandbox.scion(&["clean"]).output().unwrap().status.success());
    assert!(!sandbox.path("app/target").exists());
}

#[test]
fn nested_scion_commands_reuse_the_lock_and_forged_tokens_do_not() {
    let sandbox = Sandbox::new();
    let scion = env!("CARGO_BIN_EXE_scion");
    let nested = format!("'{scion}' build-lock run --no-wait -- '{scion}' build-lock run --no-wait -- echo inside");
    let out = sandbox.locked(&[], &nested).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "inside\n", "{}", stderr(&out));

    let clean = sandbox.locked(&[], &format!("'{scion}' clean")).output().unwrap();
    assert_eq!(clean.status.code(), Some(1));
    assert!(stderr(&clean).contains("cannot clean from inside"), "{}", stderr(&clean));

    // The nonce of a finished build must not open the lock of a running one.
    let token = sandbox.locked(&[], "echo $SCION_BUILD_LOCK_TOKEN").output().unwrap();
    let token = String::from_utf8(token.stdout).unwrap().trim().to_string();
    assert_eq!(token.len(), 16, "{token}");
    let mut holder = sandbox.holder();
    for forged in [token.as_str(), "", ",", "deadbeef"] {
        let out = sandbox.locked(&["--no-wait"], ":").env("SCION_BUILD_LOCK_TOKEN", forged).output().unwrap();
        assert_eq!(out.status.code(), Some(75), "{forged:?}");
    }
    signal(&holder.id().to_string(), SIGTERM);
    holder.wait().unwrap();
}

/// The parent holds every root, so only the group record tells others that the build goes on.
#[test]
fn a_nested_build_that_outlives_both_scions_keeps_the_lock() {
    let sandbox = Sandbox::new();
    let scion = env!("CARGO_BIN_EXE_scion");
    let script = format!(
        "'{scion}' build-lock run --no-wait -- sh -c 'echo $$ > {0}.new; mv {0}.new {0}; sleep 60; :' & \
         echo $! > {1}.new; mv {1}.new {1}; wait",
        sandbox.path("pid").display(),
        sandbox.path("nested").display()
    );
    let mut outer = sandbox.locked(&[], &script).stderr(Stdio::null()).spawn().unwrap();
    let build = sandbox.wait_for("pid");
    let nested = sandbox.wait_for("nested");
    signal(nested.trim(), SIGKILL);
    outer.wait().unwrap();

    let out = sandbox.locked(&["--no-wait", "--json"], ":").output().unwrap();
    assert_eq!(out.status.code(), Some(75), "{}", stderr(&out));
    let busy: Value = serde_json::from_str(stderr(&out).trim()).unwrap();
    assert_eq!(busy["orphaned_process_group"].to_string(), build.trim());
    signal(&format!("-{}", build.trim()), SIGKILL);
    eventually("the lock", || sandbox.locked(&["--no-wait"], ":").output().unwrap().status.success());
}

#[test]
fn a_timeout_that_is_not_a_number_is_an_error() {
    let sandbox = Sandbox::new();
    let out = sandbox.locked(&[], "echo ran").env("SCION_BUILD_LOCK_TIMEOUT", "30s").output().unwrap();
    assert!(!out.status.success() && out.stdout.is_empty());
    assert!(stderr(&out).contains("whole seconds"), "{}", stderr(&out));
}

#[test]
fn output_input_and_exit_status_pass_through() {
    let sandbox = Sandbox::new();
    let out = sandbox.locked(&[], "echo out; echo err >&2; exit 42").output().unwrap();
    assert_eq!(out.status.code(), Some(42));
    assert_eq!((out.stdout.as_slice(), out.stderr.as_slice()), (&b"out\n"[..], &b"err\n"[..]));

    let out = sandbox.locked(&[], "kill -TERM $$").output().unwrap();
    assert_eq!((out.status.code(), out.status.signal()), (None, Some(SIGTERM)));

    let mut cat = sandbox.locked(&[], "cat").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    cat.stdin.take().unwrap().write_all(b"piped").unwrap();
    assert_eq!(cat.wait_with_output().unwrap().stdout, b"piped");

    let missing = sandbox.scion(&["build-lock", "run", "--", "no-such-program"]).output().unwrap();
    assert_eq!(missing.status.code(), Some(127));
    let usage = sandbox.scion(&["build-lock", "run", "--no-wait"]).output().unwrap();
    assert_eq!(usage.status.code(), Some(2));
}

/// The Cargo fork's collector deletes other projects' artifacts, whatever those projects configure.
#[test]
fn builds_run_with_cargos_automatic_cleanup_off() {
    let sandbox = Sandbox::new();
    let print = "printf %s \"$CARGO_BUILD_GC_ENABLED\"";
    assert_eq!(sandbox.locked(&[], print).output().unwrap().stdout, b"false");
    let chosen = sandbox.locked(&[], print).env("CARGO_BUILD_GC_ENABLED", "true").output().unwrap();
    assert_eq!(chosen.stdout, b"true");
}

#[test]
fn cancelling_scion_ends_the_whole_build() {
    let sandbox = Sandbox::new();
    let pids = sandbox.path("pids");
    for (number, trap) in [(SIGTERM, ""), (SIGINT, ""), (SIGTERM, "trap '' TERM;")] {
        let _ = fs::remove_file(&pids);
        // `sh` starts background jobs with SIGINT ignored, so that one needs the final SIGKILL.
        let script = format!("{trap} sleep 60 & echo $$ $! > {0}.new; mv {0}.new {0}; wait; sleep 60", pids.display());
        let mut child = sandbox.locked(&[], &script).spawn().unwrap();
        let build = sandbox.wait_for("pids");
        signal(&child.id().to_string(), number);
        assert_eq!(child.wait().unwrap().signal(), Some(number));
        for pid in build.split(' ') {
            assert!(!alive(pid), "{pid} survived signal {number}");
        }
        assert_eq!(sandbox.status()["locks"], json!([]));
    }
}

#[test]
fn a_daemon_left_behind_neither_keeps_the_lock_nor_passes_for_its_holder() {
    let sandbox = Sandbox::new();
    let scion = env!("CARGO_BIN_EXE_scion");
    let (go, result) = (sandbox.path("go").display().to_string(), sandbox.path("result").display().to_string());
    // Outlives the build with its environment, and tries to use the lock later.
    let daemon = format!(
        "while ! [ -f {go} ]; do sleep 0.05; done; '{scion}' build-lock run --no-wait -- true; \
         echo $? > {result}.new; mv {result}.new {result}"
    );
    sandbox.tool("daemon", &daemon);
    // Like any daemon, it leaves the process group it was started in.
    let script = "perl -e 'setpgrp(0, 0); exec @ARGV' daemon </dev/null >/dev/null 2>&1 & echo $!";
    let out = sandbox.locked(&[], script).output().unwrap();
    let daemon = String::from_utf8(out.stdout).unwrap().trim().to_string();
    assert!(alive(&daemon));

    let mut holder = sandbox.holder();
    fs::write(sandbox.path("go"), "").unwrap();
    assert_eq!(sandbox.wait_for("result"), "75");
    signal(&holder.id().to_string(), SIGTERM);
    holder.wait().unwrap();
}

#[test]
fn work_left_running_by_a_finished_command_keeps_the_lock() {
    let sandbox = Sandbox::new();
    // The shell leads the group, and ends while its background job still could write artifacts.
    let out = sandbox
        .locked(&[], "sleep 60 </dev/null >/dev/null 2>&1 & echo $$")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    let group = String::from_utf8(out.stdout).unwrap().trim().to_string();

    let out = sandbox
        .locked(&["--no-wait", "--json"], "echo ran")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(75), "{}", stderr(&out));
    assert!(out.stdout.is_empty(), "the command must not run");
    let busy: Value = serde_json::from_str(stderr(&out).trim()).unwrap();
    assert_eq!(busy["orphaned_process_group"].to_string(), group);
    let status = sandbox.status();
    assert_eq!(status["locks"][0]["state"], "orphaned", "{status}");

    signal(&format!("-{group}"), SIGKILL);
    eventually("the lock", || {
        sandbox
            .locked(&["--no-wait"], ":")
            .output()
            .unwrap()
            .status
            .success()
    });
    assert_eq!(sandbox.status()["locks"], json!([]));
}

/// `nohup scion build-lock run -- ...` must outlive its terminal.
#[test]
fn an_ignored_hangup_stays_ignored() {
    let sandbox = Sandbox::new();
    let go = sandbox.path("go");
    let script = format!(
        "echo $$ > {0}.new; mv {0}.new {0}; while ! [ -f {1} ]; do sleep 0.05; done; exit 3",
        sandbox.path("pid").display(),
        go.display()
    );
    let locked = sandbox.locked(&[], &script);
    let mut child = Command::new("sh")
        .args(["-c", "trap '' HUP; exec \"$0\" \"$@\""])
        .arg(locked.get_program())
        .args(locked.get_args())
        .envs(
            locked
                .get_envs()
                .filter_map(|(name, value)| Some((name, value?))),
        )
        .current_dir(sandbox.path("app"))
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    sandbox.wait_for("pid");
    signal(&child.id().to_string(), SIGHUP);
    std::thread::sleep(Duration::from_millis(300));
    fs::write(go, "").unwrap();
    assert_eq!(child.wait().unwrap().code(), Some(3));
}

#[test]
fn a_project_that_cannot_be_described_is_not_built() {
    let sandbox = Sandbox::new();
    let missing = sandbox
        .locked(&["--dir", "no-such-directory"], "echo ran")
        .output()
        .unwrap();
    assert_eq!(
        (missing.status.code(), missing.stdout.as_slice()),
        (Some(1), &b""[..])
    );
    assert!(
        stderr(&missing).contains("no-such-directory is not a directory"),
        "{}",
        stderr(&missing)
    );

    fs::write(sandbox.path("app/Cargo.toml"), "[package\n").unwrap();
    let broken = sandbox.locked(&[], "echo ran").output().unwrap();
    assert_eq!(
        (broken.status.code(), broken.stdout.as_slice()),
        (Some(1), &b""[..])
    );
    assert!(
        stderr(&broken).contains("cannot tell where a build of"),
        "{}",
        stderr(&broken)
    );
}

/// `build.build-dir` can point several workspaces at one directory.
#[test]
fn workspaces_with_one_build_directory_share_a_lock() {
    let sandbox = Sandbox::new();
    fs::create_dir_all(sandbox.path("other")).unwrap();
    fs::write(sandbox.path("other/Cargo.toml"), "").unwrap();
    let shared = sandbox.path("shared").display().to_string();
    sandbox.tool("cargo", &format!(
        "here=$(pwd -P)\nprintf '{{\"workspace_root\":\"%s\",\"target_directory\":\"%s/target\",\"build_directory\":\"{shared}\"}}' \"$here\" \"$here\""
    ));
    let mut holder = sandbox.holder();
    let other = sandbox.path("other").display().to_string();
    let out = sandbox
        .locked(&["--no-wait", "--json", "--dir", &other], ":")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(75), "{}", stderr(&out));
    let busy: Value = serde_json::from_str(stderr(&out).trim()).unwrap();
    assert_eq!(busy["root"], shared);
    signal(&holder.id().to_string(), SIGTERM);
    holder.wait().unwrap();
}

// MCP

const CHECK: &str = r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"scion_check","arguments":{"cargo":true,"strict":false}}}"#;

fn assert_build_ends(sandbox: &Sandbox, build: &str) {
    for pid in build.split(' ') {
        eventually("the build to end", || !alive(pid));
    }
    eventually("the lock to be free", || sandbox.status()["locks"] == json!([]));
}

fn mcp(sandbox: &Sandbox) -> Child {
    let mut command = sandbox.scion(&["mcp"]);
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap()
}

#[test]
fn cancelling_an_mcp_request_ends_its_build_and_nothing_else() {
    let sandbox = Sandbox::new();
    sandbox.endless_cargo();
    let mut server = mcp(&sandbox);
    let mut input = server.stdin.take().unwrap();
    let mut output = BufReader::new(server.stdout.take().unwrap()).lines();
    writeln!(input, "{CHECK}").unwrap();
    let build = sandbox.wait_for("pids");
    assert_eq!(sandbox.status()["locks"][0]["pid"], server.id());

    let cancel = |id: u32| json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": id}});
    writeln!(input, "{}", cancel(6)).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(build.split(' ').all(alive), "another request was cancelled");
    writeln!(input, "{}", cancel(7)).unwrap();
    let answer: Value = serde_json::from_str(&output.next().unwrap().unwrap()).unwrap();
    assert_eq!(answer["id"], 7);
    assert!(answer.to_string().contains("build cancelled"), "{answer}");
    assert_build_ends(&sandbox, &build);

    // The server lives on.
    writeln!(input, r#"{{"jsonrpc":"2.0","id":8,"method":"ping"}}"#).unwrap();
    let answer: Value = serde_json::from_str(&output.next().unwrap().unwrap()).unwrap();
    assert_eq!(answer["id"], 8);
    drop(input);
    assert!(server.wait().unwrap().success());
}

#[test]
fn an_mcp_client_that_disconnects_ends_its_build() {
    let sandbox = Sandbox::new();
    sandbox.endless_cargo();
    let mut server = mcp(&sandbox);
    writeln!(server.stdin.as_mut().unwrap(), "{CHECK}").unwrap();
    let build = sandbox.wait_for("pids");
    drop((server.stdin.take(), server.stdout.take()));
    assert_build_ends(&sandbox, &build);
    server.wait().unwrap();

    // Over HTTP the connection stands for the client.
    fs::remove_file(sandbox.path("pids")).unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let mut server = sandbox
        .scion(&["mcp", "--host", "127.0.0.1", "--port", &port.to_string()])
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let connect = || {
        let mut stream = None;
        eventually("the server", || {
            stream = TcpStream::connect(("127.0.0.1", port)).ok();
            stream.is_some()
        });
        stream.unwrap()
    };
    let post = |stream: &mut TcpStream, body: &str| {
        write!(stream, "POST / HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
    };
    let mut stream = connect();
    post(&mut stream, CHECK);
    let build = sandbox.wait_for("pids");
    drop(stream);
    assert_build_ends(&sandbox, &build);

    let mut stream = connect();
    post(&mut stream, r#"{"jsonrpc":"2.0","id":8,"method":"ping"}"#);
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    assert!(answer.contains("\"id\":8"), "{answer}");
    server.kill().unwrap();
    server.wait().unwrap();
}

#[test]
fn an_mcp_build_waits_for_a_build_from_the_command_line() {
    let sandbox = Sandbox::new();
    sandbox.cargo("[ \"$1\" = check ]");
    let mut holder = sandbox.holder();
    let ask = |timeout: &str| {
        let mut command = sandbox.scion(&["mcp"]);
        command.env("SCION_BUILD_LOCK_TIMEOUT", timeout);
        let mut server = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        writeln!(server.stdin.take().unwrap(), "{CHECK}").unwrap();
        String::from_utf8(server.wait_with_output().unwrap().stdout).unwrap()
    };
    let busy = ask("0");
    assert!(busy.contains("is in use by pid"), "{busy}");
    signal(&holder.id().to_string(), SIGTERM);
    holder.wait().unwrap();
    let free = ask("0");
    assert!(!free.contains("is in use by pid") && free.contains("\"id\":7"), "{free}");
}

/// Every place that starts Cargo either holds the lock or is listed here as writing no artifacts.
#[test]
fn no_cargo_call_bypasses_the_lock() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut unlocked = Vec::new();
    for entry in fs::read_dir(src).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if name == "build_cache.rs" || name == "build_lock.rs" || path.is_dir() {
            continue;
        }
        let text = fs::read_to_string(&path).unwrap();
        for (at, _) in text.match_indices("Command::new(\"cargo\")").chain(text.match_indices(".command()")).chain(text.match_indices("lockfile::cargo()")) {
            let call = &text[at..text.len().min(at + 200)];
            // `update` writes a lockfile and compiles nothing. The last makes the command that is looked for here.
            let harmless = ["\"metadata\"", "\"--version\"", "\"audit\"", "\"update\"", "\"locate-project\"", "command.arg(\"--locked\");"].iter().any(|arg| call.contains(arg));
            let function = text[..at].rfind("\nfn ").max(text[..at].rfind("\npub"));
            let end = text[at..].find("\n}\n").map_or(text.len(), |end| at + end);
            let body = &text[function.unwrap_or(0)..end];
            if !harmless && !(body.contains("build_lock::hold(") && body.contains("build_lock::")) {
                unlocked.push(format!("{name}: {}", call.lines().next().unwrap_or_default()));
            }
        }
    }
    assert_eq!(unlocked, Vec::<String>::new());
}
