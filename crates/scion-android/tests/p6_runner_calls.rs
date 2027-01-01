//! Every method Rust calls on the Java runner exists there, with the signature Rust uses.
//!
//! The calls are read out of `crates/scion-android/src`, not listed here, because a list rots: at
//! `c65eaee` Rust called 37 `scion*` methods that no test named, each one a `sdk::*` backend
//! (audio, camera, the clipboard, files, location, the network, notifications, photos, the document
//! picker, the system UI, the vibrator, video). A call to a method the runner does not have raises
//! `NoSuchMethodError`, and every one of those sites was written `let _ = with_host(..)`, which
//! threw the error away — the capability answered as if it had done the work. The error is in logcat
//! now, where nobody may look. That is the shape this file exists to stop: a `sdk::*` call that compiles, is documented, and reaches nothing.
//!
//! [`runner_contract_tests`](../runner_contract_tests.rs) checks the opcode table, the motion
//! protocol and four of these calls by hand. This one covers all of them and needs no edit when a
//! call is added.
//!
//! What it does not see: whether the Java body does anything, whether the runner's `.aar` and
//! `classes.dex` were built from these sources (`bundled_dex_was_built_from_these_sources` does
//! that), and a call whose name is built at run time instead of written as a literal.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

/// Calls that go to a class of the Android SDK rather than to the runner, with the class that has
/// the method. They cannot be checked against these sources; they are checked against the platform
/// by the compiler of the Java side, which never sees them, so each one is a deliberate entry.
const FRAMEWORK: &[(&str, &str, &str)] = &[
    ("getApplicationContext", "()Landroid/content/Context;", "android.content.Context"),
    ("getAbsolutePath", "()Ljava/lang/String;", "java.io.File"),
    ("getCacheDir", "()Ljava/io/File;", "android.content.Context"),
    ("getChildAt", "(I)Landroid/view/View;", "android.view.ViewGroup"),
    ("getDisplay", "()Landroid/view/Display;", "android.view.View"),
    ("getDisplayMetrics", "()Landroid/util/DisplayMetrics;", "android.content.res.Resources"),
    ("getFilesDir", "()Ljava/io/File;", "android.content.Context"),
    ("getGlobalVisibleRect", "(Landroid/graphics/Rect;)Z", "android.view.View"),
    ("getHeight", "()I", "android.view.View"),
    ("getLayout", "()Landroid/text/Layout;", "android.widget.TextView"),
    ("getLineCount", "()I", "android.text.Layout"),
    ("getLineMax", "(I)F", "android.text.Layout"),
    ("getLocationOnScreen", "([I)V", "android.view.View"),
    ("getMainLooper", "()Landroid/os/Looper;", "android.os.Looper"),
    ("getNoBackupFilesDir", "()Ljava/io/File;", "android.content.Context"),
    ("getRefreshRate", "()F", "android.view.Display"),
    ("getResources", "()Landroid/content/res/Resources;", "android.view.View"),
    ("getTextSize", "()F", "android.widget.TextView"),
    ("i", "(Ljava/lang/String;Ljava/lang/String;)I", "android.util.Log"),
    ("isCurrentThread", "()Z", "android.os.Looper"),
    ("isShown", "()Z", "android.view.View"),
    ("size", "()I", "java.util.List"),
];

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every file under `dir` with this extension, including those in its subdirectories.
fn sources(dir: &Path, extension: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(path) = stack.pop() {
        for entry in fs::read_dir(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display())) {
            let entry = entry.expect("a directory entry").path();
            if entry.is_dir() {
                stack.push(entry);
            } else if entry.extension().is_some_and(|e| e == extension) {
                found.push(fs::read_to_string(&entry).expect("a source file"));
            }
        }
    }
    assert!(!found.is_empty(), "no .{extension} under {}", dir.display());
    found
}

/// The source on one line, so a call or a declaration that is wrapped reads the same as one that is
/// not. Comments go, so that a name in prose is not taken for a call.
fn flat(source: &str) -> String {
    let code: String = source.lines().map(|line| line.split("//").next().unwrap_or("")).collect::<Vec<_>>().join(" ");
    code.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The text between `open` and the matching `close`, from `at`.
fn between(text: &str, at: usize, open: char, close: char) -> Option<&str> {
    let start = text[at..].find(open)? + at + 1;
    let end = text[start..].find(close)? + start;
    Some(&text[start..end])
}

/// The arguments of the call whose `(` stands at `at`, split where a comma is in none of its nested
/// brackets or strings.
fn arguments(code: &str, at: usize) -> Vec<&str> {
    let (bytes, mut depth, mut quoted, mut start) = (code.as_bytes(), 0i32, false, at + 1);
    let mut found = Vec::new();
    for i in at..bytes.len() {
        let byte = bytes[i];
        if quoted {
            quoted = byte != b'"' || bytes[i - 1] == b'\\';
            continue;
        }
        match byte {
            b'"' => quoted = true,
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth -= 1;
                if depth == 0 {
                    found.push(code[start..i].trim());
                    return found;
                }
            }
            b',' if depth == 1 => {
                found.push(code[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    found
}

/// Every `env.call_method(object, name, signature, ..)` and `env.call_static_method(class, name, signature, ..)` Rust makes, as
/// `name` -> signatures. The name and the signature are the second and third arguments, however they are written; one built at
/// run time has no string there and is left out.
fn calls() -> BTreeMap<String, BTreeSet<String>> {
    let mut found: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for source in sources(&repo().join("crates/scion-android/src"), "rs") {
        let code = flat(&source);
        let (of_objects, of_classes) = (code.match_indices("call_method("), code.match_indices("call_static_method("));
        for (at, call) in of_objects.chain(of_classes) {
            let arguments = arguments(&code, at + call.len() - 1);
            let [_, name, signature, ..] = arguments.as_slice() else { continue };
            let name = between(name, 0, '"', '"');
            let signature = between(signature, 0, '"', '"');
            if let (Some(name), Some(signature)) = (name, signature)
                && signature.starts_with('(')
            {
                found.entry(name.to_owned()).or_default().insert(signature.to_owned());
            }
        }
    }
    found
}

/// The Java types a JNI signature means: the return type, then the parameters.
fn java_types(signature: &str) -> (String, Vec<String>) {
    let mut parameters = Vec::new();
    let bytes: Vec<char> = signature.chars().collect();
    let mut i = signature.find('(').expect("a signature starts with `(`") + 1;
    while bytes[i] != ')' {
        let (parameter, next) = one_type(&bytes, i);
        parameters.push(parameter);
        i = next;
    }
    (one_type(&bytes, i + 1).0, parameters)
}

/// The type at `i` and where the one after it starts.
fn one_type(bytes: &[char], mut i: usize) -> (String, usize) {
    let mut arrays = 0;
    while bytes[i] == '[' {
        arrays += 1;
        i += 1;
    }
    let (name, next) = match bytes[i] {
        'L' => {
            let end = bytes[i..].iter().position(|c| *c == ';').expect("a class name ends with `;`") + i;
            let class: String = bytes[i + 1..end].iter().collect();
            (class.rsplit('/').next().expect("a class name").replace('$', "."), end + 1)
        }
        'V' => ("void".to_owned(), i + 1),
        'Z' => ("boolean".to_owned(), i + 1),
        'B' => ("byte".to_owned(), i + 1),
        'C' => ("char".to_owned(), i + 1),
        'S' => ("short".to_owned(), i + 1),
        'I' => ("int".to_owned(), i + 1),
        'J' => ("long".to_owned(), i + 1),
        'F' => ("float".to_owned(), i + 1),
        'D' => ("double".to_owned(), i + 1),
        other => panic!("`{other}` is no JNI type"),
    };
    (name + &"[]".repeat(arrays), next)
}

/// The types of every method named `name` the Java sources declare: the return type, then the
/// parameters, as they are written.
fn declarations(java: &[String], name: &str) -> Vec<(String, Vec<String>)> {
    let mut found = Vec::new();
    for source in java {
        let code = flat(source);
        for (at, _) in code.match_indices(&format!(" {name}(")) {
            let Some(parameters) = between(&code, at, '(', ')') else { continue };
            // A declaration has a body, after what it throws; a call has `;` or an operator after it.
            let is_body = |rest: &str| rest.trim_start().starts_with('{') || rest.trim_start().starts_with("throws ");
            if !code[at + name.len() + 1..].split(')').nth(1).is_some_and(is_body) {
                continue;
            }
            let Some(returns) = code[..at].split_whitespace().last() else { continue };
            let parameters = parameters
                .split(',')
                .filter(|parameter| !parameter.trim().is_empty())
                .filter_map(|parameter| {
                    // `final String text` -> `String`; a generic argument is not part of the type.
                    let words: Vec<&str> = parameter.split_whitespace().filter(|w| *w != "final").collect();
                    Some(words.first()?.split('<').next()?.to_owned())
                })
                .collect();
            found.push((returns.split('<').next().unwrap_or(returns).to_owned(), parameters));
        }
    }
    found
}

#[test]
fn the_runner_has_every_method_rust_calls_on_it() {
    let java = sources(&repo().join("templates/android-runner"), "java");
    let calls = calls();
    // A parser that stopped matching would otherwise pass with nothing to check.
    assert!(calls.len() > 60, "only {} calls were read out of scion-android", calls.len());

    let mut wrong = Vec::new();
    for (name, signatures) in &calls {
        for signature in signatures {
            if let Some((.., class)) = FRAMEWORK.iter().find(|(m, s, _)| m == name && s == signature) {
                assert!(!class.is_empty(), "{name} needs the class it is called on");
                continue;
            }
            let (returns, parameters) = java_types(signature);
            let declared = declarations(&java, name);
            if declared.is_empty() {
                wrong.push(format!(
                    "`{name}{signature}` is called, and the runner has no `{name}`: either the Java is \
                     missing, or the call goes to the Android SDK and belongs in FRAMEWORK"
                ));
            } else if !declared.contains(&(returns.clone(), parameters.clone())) {
                wrong.push(format!(
                    "`{name}{signature}` asks for `{returns} {name}({})`; the runner declares {declared:?}",
                    parameters.join(", ")
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

/// Some calls go through a helper that is given the name and keeps the signature, so the pair above
/// never sees them (`probe.rs` reads a view that way). The name alone is still checked, which is what
/// decides whether the method is there at all.
#[test]
fn the_runner_has_every_method_rust_names() {
    let java = sources(&repo().join("templates/android-runner"), "java");
    let mut missing = BTreeSet::new();
    let mut count = 0;
    for source in sources(&repo().join("crates/scion-android/src"), "rs") {
        let code = flat(&source);
        for (at, _) in code.match_indices('"') {
            let Some(name) = between(&code, at, '"', '"') else { continue };
            if !(name.starts_with("scion") || name.starts_with("hot")) || !name.chars().all(char::is_alphanumeric) {
                continue;
            }
            count += 1;
            if declarations(&java, name).is_empty() {
                missing.insert(name.to_owned());
            }
        }
    }
    assert!(count > 60, "only {count} names were read out of scion-android");
    assert!(missing.is_empty(), "Rust names these, and the runner declares none of them: {missing:?}");
}

#[test]
fn every_framework_call_is_one_rust_still_makes() {
    let calls = calls();
    let stale: Vec<&str> = FRAMEWORK
        .iter()
        .filter(|(name, signature, _)| !calls.get(*name).is_some_and(|found| found.contains(*signature)))
        .map(|(name, ..)| *name)
        .collect();
    assert!(stale.is_empty(), "FRAMEWORK names calls that are gone: {stale:?}");
}

/// A method of the runner that Rust never names is one nothing reaches: it was added for a call that
/// was never written, or the call was removed and the Java stayed.
#[test]
fn the_runner_has_no_method_rust_never_names() {
    let mut named = String::new();
    for source in sources(&repo().join("crates/scion-android/src"), "rs") {
        named.push_str(&flat(&source));
    }
    let mut dead = Vec::new();
    let mut count = 0;
    for source in sources(&repo().join("templates/android-runner"), "java") {
        let code = flat(&source);
        for (at, _) in code.match_indices('(') {
            let Some(name) = code[..at].split_whitespace().last() else { continue };
            let starts = name.starts_with("scion") || name.starts_with("hot");
            if !starts || !code[at..].split(')').nth(1).is_some_and(|rest| rest.trim_start().starts_with('{')) {
                continue;
            }
            count += 1;
            if !named.contains(&format!("\"{name}\"")) {
                dead.push(name.to_owned());
            }
        }
    }
    assert!(count > 60, "only {count} `scion*` methods were read out of the runner");
    dead.sort_unstable();
    dead.dedup();
    assert!(dead.is_empty(), "the runner declares these and Rust never names them: {dead:?}");
}

#[test]
#[ignore = "prints the calls this file reads, for an audit"]
fn print_the_calls() {
    for (name, signatures) in calls() {
        for signature in signatures {
            println!("{name}{signature}");
        }
    }
}
