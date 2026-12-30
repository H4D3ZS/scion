//! Every option `scion` accepts is read by the command that accepts it.
//!
//! [`help::operands`](scion_cli::help::operands) refuses an option a command does not *declare*, so
//! `scion verify --root app` can no longer audit something else and pass. It says nothing about the
//! other direction: an option in that table which the command never looks at is accepted, printed in
//! `--help`, recommended by the skills, and does nothing. At `c65eaee` one was — `scion ai test
//! --model <file.gguf>`, which `ai_tests.rs` covered and which passed only because the *value* ends
//! in `.gguf`; `--model` itself was read nowhere, and `--model qwen.bin` did nothing at all.
//!
//! Nothing here is checked by the compiler, and it cannot be: the options are strings that each
//! command looks for one at a time (`flag_value(args, "--dir")`), so there is no type whose variants
//! the compiler could make a command handle. Making that possible means giving every command a
//! parsed options type, which is a far larger change than this milestone. Until then the table of
//! [`OWNERS`] below is the whole of the enforcement, and it is exhaustive in both directions: a new
//! command in `OPTIONS` fails this test until it names the files that read its options.
//!
//! What it does not see: an option that is parsed and then ignored, one whose value is read into a
//! variable nothing uses, and whether reading it changes what the command does.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

/// The files that may read a command's options. `main.rs` dispatches, so most commands list it
/// beside their own module.
const OWNERS: &[(&str, &[&str])] = &[
    ("add", &["sdk_modules.rs"]),
    ("ai init", &["ai.rs"]),
    ("ai test", &["ai.rs"]),
    ("bench", &["bench.rs"]),
    ("build", &["main.rs", "build_cache.rs", "release.rs", "ios_deploy.rs", "android_package.rs"]),
    ("check", &["main.rs", "check.rs"]),
    ("dev", &["main.rs", "dev.rs", "hot_dev.rs"]),
    ("lock", &["lockfile.rs"]),
    ("device boot", &["main.rs"]),
    ("device list", &["main.rs"]),
    ("device screenshot", &["main.rs"]),
    ("device tap", &["main.rs"]),
    ("devices", &["main.rs"]),
    ("devtools", &["devtools.rs"]),
    ("doctor", &["main.rs", "doctor.rs"]),
    ("gc", &["main.rs", "cache.rs"]),
    ("go", &["main.rs", "go.rs"]),
    ("identity", &["main.rs", "identity.rs"]),
    ("mcp", &["main.rs", "mcp.rs"]),
    ("new", &["main.rs", "scaffold.rs"]),
    ("new feature", &["main.rs", "scaffold.rs"]),
    ("new screen", &["main.rs", "scaffold.rs"]),
    ("sdk import-ios", &["main.rs", "sdk.rs", "sdk_modules.rs"]),
    ("sdk ios-status", &["main.rs", "sdk.rs"]),
    ("sdk pin", &["main.rs", "sdk.rs"]),
    ("sdk status", &["main.rs", "sdk.rs"]),
    ("sdk verify", &["main.rs", "sdk.rs"]),
    ("ship", &["main.rs", "ship.rs", "release.rs", "signing.rs", "store_audit.rs", "release_audit.rs"]),
    ("skills install", &["main.rs", "skills.rs"]),
    ("skills list", &["main.rs", "skills.rs"]),
    ("ui eject", &["eject.rs"]),
    ("ui list", &["eject.rs"]),
    ("verify", &["main.rs", "verify.rs"]),
    ("web", &["main.rs", "web.rs"]),
];

fn crate_src() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src")
}

/// Every `.rs` under `dir`, by file name. A name that is used twice would shadow, so that fails.
fn modules(dir: &Path) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(path) = stack.pop() {
        for entry in fs::read_dir(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display())) {
            let entry = entry.expect("a directory entry").path();
            if entry.is_dir() {
                stack.push(entry);
            } else if entry.extension().is_some_and(|e| e == "rs") {
                let name = entry.file_name().expect("a file name").to_string_lossy().into_owned();
                let source = fs::read_to_string(&entry).expect("a source file");
                found.entry(name).or_insert(String::new()).push_str(&source);
            }
        }
    }
    found
}

/// The `OPTIONS` table of `help.rs`, as command -> option names without their `=` or `#`.
fn declared() -> BTreeMap<String, Vec<String>> {
    let source = fs::read_to_string(crate_src().join("help.rs")).expect("help.rs");
    let table = source
        .split_once("const OPTIONS:")
        .expect("`OPTIONS` is still in help.rs")
        .1
        .split_once("\n];")
        .expect("the table ends")
        .0;
    // On one line, so a row that is wrapped reads the same as one that is not.
    let code: Vec<&str> = table.lines().map(|line| line.split("//").next().unwrap_or("")).collect();
    let flat = code.join(" ").split_whitespace().collect::<Vec<_>>().join(" ");
    let mut found = BTreeMap::new();
    // A row is `("name", &[".."], count)`: the first string is the command, the rest are its options.
    let mut rest = flat.as_str();
    while let Some(quote) = rest.find('"') {
        let Some((command, after)) = rest[quote + 1..].split_once('"') else { break };
        let Some(block) = after.find("&[").map(|at| &after[at + 2..]) else { break };
        let end = block.find(']').expect("a row's options end");
        let options =
            block[..end].split('"').skip(1).step_by(2).map(|o| o.trim_end_matches(['=', '#']).to_owned()).collect();
        found.insert(command.to_owned(), options);
        rest = &block[end..];
    }
    found
}

#[test]
fn owners_and_the_option_table_name_the_same_commands() {
    let declared: BTreeSet<String> = declared().into_keys().collect();
    let owners: BTreeSet<String> = OWNERS.iter().map(|(command, _)| (*command).to_owned()).collect();
    assert!(declared.len() > 30, "only {} commands were read out of help.rs", declared.len());
    let unowned: Vec<&String> = declared.difference(&owners).collect();
    assert!(unowned.is_empty(), "name the files that read the options of {unowned:?}");
    let gone: Vec<&String> = owners.difference(&declared).collect();
    assert!(gone.is_empty(), "these commands declare no options any more: {gone:?}");
}

#[test]
fn every_declared_option_is_read_by_its_command() {
    let modules = modules(&crate_src());
    let mut wrong = Vec::new();
    let mut checked = 0;
    for (command, options) in declared() {
        let owners = OWNERS.iter().find(|(name, _)| *name == command).map_or(&[][..], |(_, files)| *files);
        for file in owners {
            assert!(modules.contains_key(*file), "`{command}` names {file}, which is not in src/");
        }
        for option in options {
            checked += 1;
            // Whatever a command does with an option, it has to name it to find it among the
            // arguments. A name that stands only inside a longer line of prose is not that.
            let read = owners.iter().any(|file| modules[*file].contains(&format!("\"{option}\"")));
            if !read {
                let elsewhere: Vec<&str> = modules
                    .iter()
                    .filter(|(name, source)| *name != "help.rs" && source.contains(&format!("\"{option}\"")))
                    .map(|(name, _)| name.as_str())
                    .collect();
                let elsewhere =
                    if elsewhere.is_empty() { "nowhere else either".to_owned() } else { format!("read by {elsewhere:?}") };
                wrong.push(format!(
                    "`scion {command}` accepts `{option}` and none of {owners:?} names it ({elsewhere}): \
                     wire it, or take it out of OPTIONS and out of the command's usage"
                ));
            }
        }
    }
    assert!(checked > 120, "only {checked} options were read out of help.rs");
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}
