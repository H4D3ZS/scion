//! `native/android/MaterialExpressivePlugin.java` compiled against the real library, version 1.14.0, over the runner's own sources.
//! Tier: compiled. It shows that every class, method and resource the adapter names is there, and not what one looks like.
//!
//! `cargo test -p scion-plugin-material-expressive --test jvm -- --ignored`. It fetches ten archives of 6 MB together, each held
//! to its SHA-256, and needs a JDK 17 or later and an Android platform.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const GOOGLE: &str = "https://dl.google.com/android/maven2/";
/// The library, and those of androidx that its public classes are made of.
const ARCHIVES: [(&str, &str); 10] = [
    ("com/google/android/material/material/1.14.0/material-1.14.0.aar", "19e8fab43df6870f8e4322059624384be0279da56dc910529ff591dc674008cd"),
    ("androidx/appcompat/appcompat/1.7.0/appcompat-1.7.0.aar", "67189713b30a3fab6971713cc5fab1cb7f022bcf648a257563715c91d719d584"),
    ("androidx/core/core/1.16.0/core-1.16.0.aar", "6bf03d39dbe3744acce227d3b697374c3625aae1025fbec8ad9fd7bd58bce431"),
    ("androidx/customview/customview/1.2.0/customview-1.2.0.aar", "40e98bb388cdf5c53a52699b1f78a5abdcf22de1e7c1be43b2c12fd6eadc6f9d"),
    ("androidx/coordinatorlayout/coordinatorlayout/1.1.0/coordinatorlayout-1.1.0.aar", "44a9e30abf56af1025c52a0af506fee9c4131aa55efda52f9fd9451211c5e8cb"),
    ("androidx/activity/activity/1.8.0/activity-1.8.0.aar", "d3a676709dea04f2a8506e2ae85052fff763db526ac7f16b04de50fdd05b0720"),
    ("androidx/fragment/fragment/1.5.4/fragment-1.5.4.aar", "bc3c2431dda42e94bb9511c587eae890d276e4aafe393a8da7b00169186dafde"),
    ("androidx/annotation/annotation-jvm/1.8.1/annotation-jvm-1.8.1.jar", "9aab326d9492800991854360ac248f493ce7f7c3183519309b78ace9e240f6f6"),
    ("androidx/lifecycle/lifecycle-common-jvm/2.8.7/lifecycle-common-jvm-2.8.7.jar", "61c873a7327c946ec033c310bb98f3f92eeabcede0e1a5200ab8a1896483c7bf"),
    ("androidx/savedstate/savedstate/1.2.1/savedstate-1.2.1.aar", "21a7d4bcf6bdb94ad7b9283801529300b4fbb8808ca4f191e0cdce6fd8e4705a"),
];

fn run(command: &mut Command) -> String {
    let output = command.output().unwrap_or_else(|e| panic!("{command:?}: {e}"));
    let text = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    assert!(output.status.success(), "{command:?} ended with {}:\n{text}", output.status);
    text
}

/// The archive, from an earlier run if it is the one that is meant.
fn fetched(path: &str, sha256: &str, dir: &Path) -> PathBuf {
    let file = dir.join(path.rsplit('/').next().unwrap());
    let is_good = |file: &Path| file.is_file() && run(Command::new("shasum").args(["-a", "256"]).arg(file)).starts_with(sha256);
    if !is_good(&file) {
        run(Command::new("curl").args(["-sSfL", "--max-time", "120", "-o"]).arg(&file).arg(format!("{GOOGLE}{path}")));
        assert!(is_good(&file), "{path} is not the archive that was read when this was written");
    }
    file
}

fn android_jar() -> PathBuf {
    let home = std::env::var("ANDROID_HOME").or_else(|_| std::env::var("ANDROID_SDK_ROOT"));
    let sdk = home.map_or_else(|_| PathBuf::from(std::env::var("HOME").unwrap()).join("Library/Android/sdk"), PathBuf::from);
    let platforms = fs::read_dir(sdk.join("platforms")).expect("an Android platform");
    let mut jars: Vec<PathBuf> = platforms.flatten().map(|dir| dir.path().join("android.jar")).filter(|jar| jar.is_file()).collect();
    jars.sort();
    jars.pop().expect("an Android platform")
}

fn jdk(tool: &str) -> Command {
    Command::new(std::env::var("JAVA_HOME").map_or_else(|_| PathBuf::from(tool), |home| Path::new(&home).join("bin").join(tool)))
}

/// `R.attr.x` and `R.style.y` in the adapter.
fn resources(adapter: &str) -> BTreeSet<(String, String)> {
    let mut found = BTreeSet::new();
    for (at, _) in adapter.match_indices("R.") {
        if adapter[..at].ends_with(|before: char| before.is_alphanumeric() || before == '.') {
            continue;
        }
        let name: String = adapter[at + 2..].chars().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '.').collect();
        if let Some((kind, name)) = name.split_once('.') {
            found.insert((kind.to_owned(), name.to_owned()));
        }
    }
    found
}

#[test]
#[ignore = "fetches the library; needs a JDK and an Android platform"]
fn the_adapter_compiles_over_the_library_and_names_what_is_in_it() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join("material-expressive");
    fs::create_dir_all(&work).unwrap();
    let mut class_path = vec![android_jar()];
    for (path, sha256) in ARCHIVES {
        let file = fetched(path, sha256, &work);
        if path.ends_with(".jar") {
            class_path.push(file);
            continue;
        }
        let open = work.join(file.file_stem().unwrap());
        fs::create_dir_all(&open).unwrap();
        run(Command::new("unzip").arg("-qo").arg(&file).args(["classes.jar", "R.txt"]).current_dir(&open));
        class_path.push(open.join("classes.jar"));
    }

    // Gradle makes this class of the library's list. Here it has what the adapter names, once that is found in the list.
    let adapter = here.join("native/android/MaterialExpressivePlugin.java");
    let named = resources(&fs::read_to_string(&adapter).unwrap());
    assert!(named.len() >= 4, "{named:?}");
    let list = fs::read_to_string(work.join("material-1.14.0/R.txt")).unwrap();
    let mut made = String::from("package com.google.android.material;\npublic final class R {\n");
    for kind in named.iter().map(|(kind, _)| kind).collect::<BTreeSet<_>>() {
        made += &format!("    public static final class {kind} {{\n");
        for (_, name) in named.iter().filter(|(of, _)| of == kind) {
            assert!(list.contains(&format!("int {kind} {name} ")), "the library has no R.{kind}.{name}");
            made += &format!("        public static int {name};\n");
        }
        made += "    }\n";
    }
    let stub = work.join("R.java");
    fs::write(&stub, made + "}\n").unwrap();

    let runner = here.join("../../templates/android-runner/src/dev/scion/runner");
    let sources = fs::read_dir(runner).unwrap().map(|entry| entry.unwrap().path());
    let class_path = std::env::join_paths(class_path).unwrap();
    run(jdk("javac").args(["--release", "11", "-nowarn", "-d"]).arg(work.join("classes")).arg("-classpath").arg(class_path)
        .arg(&stub).arg(&adapter).args(sources));
    assert!(work.join("classes/dev/scion/plugin/material_expressive/MaterialExpressivePlugin.class").is_file());
}
