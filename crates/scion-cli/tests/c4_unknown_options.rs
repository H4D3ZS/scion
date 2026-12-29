//! A command that would ignore an option refuses it: a gate that audited something else must not pass.

use std::process::{Command, Output};

use scion_cli::help::operands;

fn scion(args: &[&str]) -> Output {
    let checkout = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap();
    Command::new(env!("CARGO_BIN_EXE_scion")).args(args).current_dir(checkout).output().unwrap()
}

#[test]
fn verify_does_not_pass_an_app_it_was_not_pointed_at() {
    // In this checkout each of these used to audit the bundled reference app, and exit 0.
    for args in [&["verify", "--root", "/no/such/app"][..], &["verify", "/no/such/app"], &["verify", "--dir"]] {
        let out = scion(args);
        assert!(!out.status.success(), "{args:?}");
        let report: serde_json::Value = serde_json::from_slice(&out.stdout).expect("a report on stdout");
        assert_eq!(report["passed"], false, "{args:?}");
        assert!(report["error"].is_string(), "{args:?}");
    }
}

#[test]
fn a_password_that_ship_refuses_is_not_repeated() {
    for args in [["ship", "--ks-pass", "hunter2"], ["ship", "--nonsense", "--key-pass=hunter2"]] {
        let out = scion(&args);
        assert!(!out.status.success());
        let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(said.contains("would show the password") && !said.contains("hunter2"), "{said}");
    }
}

/// The table of options is written by hand, so what `scion --help` offers has to be in it.
#[test]
fn every_option_in_the_help_is_accepted() {
    let help = String::from_utf8(scion(&["--help"]).stdout).unwrap();
    let (_, commands) = help.split_once("COMMANDS:\n").unwrap();
    let (mut line, mut checked) = (Vec::new(), 0);
    for text in commands.lines() {
        // A command starts at column 4. Its options stand before its description, or on lines of their own.
        if text.starts_with("    ") && text[4..].starts_with(|c: char| c.is_ascii_lowercase()) {
            let words: Vec<String> = text[4..].split_whitespace().take(4).map(str::to_string).collect();
            // In `skills list | install [path] [--target ..]` the options are those of the last one.
            let action = if words.get(2).is_some_and(|w| w == "|") { 3 } else { 1 };
            line = words.first().into_iter().chain(words.get(action)).cloned().collect();
        } else if !text.trim_start().starts_with(['[', '-']) {
            continue;
        }
        let usage = text.trim_start().split("  ").next().unwrap();
        for option in usage.split(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')).filter(|w| w.starts_with("--")) {
            let action = line.iter().take(2).filter(|w| w.starts_with(|c: char| c.is_ascii_lowercase())).cloned();
            let mut args: Vec<String> = action.collect();
            args.push(option.to_string());
            if let Err(why) = operands(&args) {
                assert!(why.contains("expects a value"), "{args:?}: {why}");
            }
            checked += 1;
        }
    }
    assert!(checked > 80, "only {checked} options found in the help");
}
