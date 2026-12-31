//! The Android halves of an app's plugins, the files in `native/android/` of a plugin crate.
//!
//! Java that needs nothing but the platform and the runner is compiled here with `javac` and `d8`, and packaged as
//! the app's second dex: no Gradle. An adapter in Kotlin, or one that uses a Maven library or a pinned archive, is
//! compiled by Gradle, which also resolves the library and merges its manifest and resources ([`crate::gradle`]).
//! An app without such a plugin never comes to Gradle.
//!
//! What a build cannot have stops it by name. An adapter that was left out would only show on a phone, as a
//! plugin that is blocked.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::android_package::runner_aar;
use crate::paths::find_jdk_tool;
use crate::plugin::{app_plugin_crates, pascal_case};
use crate::release::run_logged;
use crate::ship::apply_jdk_env;
use crate::store_audit::MIN_ANDROID_SDK;

/// The plugin whose native half both hosts bring.
pub(crate) const BUILT_IN: &str = "scion-plugin-secure-storage";

/// Whether an iOS build links the `.xcframework` archives that plugins pin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Archives {
    /// The one with Xcode's project.
    Linked,
    /// Every other.
    LeftOut,
}

/// What the plugins of an app have for Android.
#[derive(Debug, Default)]
pub(crate) struct Adapters {
    /// The Java files, each once.
    sources: Vec<PathBuf>,
    /// The Kotlin files, each once.
    kotlin: Vec<PathBuf>,
    /// `native/android/` of each plugin that has some of either.
    dirs: Vec<PathBuf>,
    /// `(plugin, class)`: the class each of them is found by.
    classes: Vec<(String, String)>,
    /// `(plugin, group:name:version)` of each Maven library they use.
    libraries: Vec<(String, String)>,
    /// `(plugin, url)` of each `.aar` they pin.
    archives: Vec<(String, String)>,
    /// The lowest Android that the libraries run on, when one needs a newer one than Scion.
    min_sdk: Option<u32>,
    /// What a developer should know about the plugins that bring nothing.
    pub notes: Vec<String>,
}

/// Finds the Android adapters of `package`, or says what is wrong with them. It runs no tool.
pub(crate) fn find(project_root: &Path, package: &str) -> Result<Adapters, String> {
    let mut found = Adapters::default();
    for (dir, plugin) in app_plugin_crates(project_root, package)? {
        let half = std::path::absolute(dir.join("native/android")).map_err(|e| e.to_string())?;
        let (java, kotlin) = sources(&half)?;
        // What SCION005 asks, so that nothing is compiled that `scion check` refuses.
        if !crate::plugin::has_native_half(&dir, "android") {
            crate::plugin::refuse_unnamed_half(&plugin, "android", java.first().or(kotlin.first()))?;
            continue;
        }
        let android = plugin.android;
        // The adapter can be in the archive.
        found.archives.extend(android.aar_url.iter().map(|url| (plugin.name.clone(), url.clone())));
        if let Some(slug) = plugin.name.strip_prefix("scion-plugin-")
            && !(java.is_empty() && kotlin.is_empty() && android.aar_url.is_none())
        {
            let class = format!("dev/scion/plugin/{}/{}Plugin", slug.replace('-', "_"), pascal_case(slug));
            found.classes.push((plugin.name.clone(), class));
        }
        if java.is_empty() && kotlin.is_empty() {
            // A library that no adapter uses stays out of the app.
            if android.aar_url.is_none() && plugin.name != BUILT_IN {
                found.notes.push(format!(
                    "{}: it has no Android adapter in native/android/, so every method of it is blocked on Android",
                    plugin.name
                ));
            }
            continue;
        }
        if let Some(sdk) = android.min_sdk.filter(|sdk| *sdk > MIN_ANDROID_SDK) {
            if android.maven.is_empty() && android.aar_url.is_none() {
                return Err(format!(
                    "{}: min_sdk = {sdk} is for a library that needs it, and there is none. Say missing(.., \"needs a newer \
                     Android\") in the adapter instead, and the app runs on older phones without that method",
                    plugin.name
                ));
            }
            found.min_sdk = found.min_sdk.max(Some(sdk));
        }
        for library in android.maven {
            let module = check_coordinate(&library).map_err(|why| format!("{}: maven has \"{library}\": {why}", plugin.name))?;
            let other = found.libraries.iter().find(|(_, known)| known.starts_with(&format!("{module}:")) && *known != library);
            if let Some((who, known)) = other {
                return Err(format!("two plugins of this app need {module} in different versions: {who} has {known}, and {} {library}", plugin.name));
            }
            found.libraries.push((plugin.name.clone(), library));
        }
        found.sources.extend(java);
        found.kotlin.extend(kotlin);
        // Gradle takes `..` away by the letters of a path. Behind a link that is another place: once the whole disk was a source.
        found.dirs.push(if cfg!(windows) { half } else { half.canonicalize().unwrap_or(half) });
    }
    found.notes.extend(crate::plugin::left_out_by_app(project_root, package, "android")?);
    Ok(found)
}

/// Checks that `library` is `group:name:version` with one exact version, and returns `group:name`.
fn check_coordinate(library: &str) -> Result<&str, String> {
    let parts: Vec<&str> = library.split(':').collect();
    let is_word = |part: &&str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
    if parts.len() != 3 || !parts[..2].iter().all(is_word) {
        return Err("it has to be group:name:version".to_string());
    }
    let version = parts[2];
    if !is_word(&version) || !version.starts_with(|c: char| c.is_ascii_digit()) || version.ends_with("-SNAPSHOT") {
        return Err("the version has to be one exact version, such as 1.8.0".to_string());
    }
    Ok(&library[..library.len() - version.len() - 1])
}

/// The Java and the Kotlin files under `dir`, sorted.
fn sources(dir: &Path) -> Result<(Vec<PathBuf>, Vec<PathBuf>), String> {
    let (mut java, mut kotlin) = (Vec::new(), Vec::new());
    let mut pending = vec![dir.to_path_buf()];
    while let Some(at) = pending.pop() {
        let entries = match fs::read_dir(&at) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("cannot read {}: {e}", at.display())),
        };
        for entry in entries {
            let path = entry.map_err(|e| format!("cannot read {}: {e}", at.display()))?.path();
            if path.is_dir() {
                pending.push(path);
                continue;
            }
            match path.extension().and_then(|extension| extension.to_str()) {
                Some("java") => java.push(path),
                Some("kt") => kotlin.push(path),
                Some(what @ ("kts" | "gradle" | "c" | "cc" | "cpp" | "rs" | "so" | "jar" | "aar" | "aidl" | "xml")) => {
                    return Err(not_compiled(&path, what, "Java and Kotlin"));
                }
                _ => {}
            }
        }
    }
    java.sort();
    kotlin.sort();
    Ok((java, kotlin))
}

/// What a file that no build would take is refused with. Left out, it would be missed on a phone.
pub(crate) fn not_compiled(path: &Path, what: &str, instead: &str) -> String {
    format!("{} would be left out of the app: no build of Scion takes a .{what} file there, only {instead}", path.display())
}

impl Adapters {
    /// Those of an app that has one Kotlin file, `source`, and nothing else.
    pub(crate) fn of_kotlin(source: PathBuf) -> Self {
        Self { dirs: source.parent().map(Path::to_path_buf).into_iter().collect(), kotlin: vec![source], ..Self::default() }
    }

    /// Why Gradle has to package the app: the vendor code in it, and whose it is. Empty when it need not.
    pub(crate) fn vendor_code(&self) -> Vec<String> {
        let libraries = self.libraries.iter().chain(&self.archives).map(|(plugin, what)| format!("{what} ({plugin})"));
        let kotlin = (!self.kotlin.is_empty()).then(|| {
            let files: Vec<_> = self.kotlin.iter().filter_map(|file| file.file_name()).map(|name| name.to_string_lossy()).collect();
            format!("Kotlin and its library ({})", files.join(", "))
        });
        libraries.chain(kotlin).collect()
    }

    pub(crate) fn needs_gradle(&self) -> bool {
        !(self.libraries.is_empty() && self.archives.is_empty() && self.kotlin.is_empty())
    }

    /// Whether the app's libraries come from Maven, so that the app has to pin what they bring. Kotlin's own library is
    /// on Scion's list.
    pub(crate) fn needs_lock(&self) -> bool {
        !self.libraries.is_empty()
    }

    pub(crate) fn has_kotlin(&self) -> bool {
        !self.kotlin.is_empty()
    }

    /// The coordinates of the Maven libraries, each once.
    pub(crate) fn coordinates(&self) -> BTreeSet<&str> {
        self.libraries.iter().map(|(_, library)| library.as_str()).collect()
    }

    /// The lowest Android an app with these adapters runs on.
    pub(crate) fn min_sdk(&self) -> u32 {
        self.min_sdk.unwrap_or(MIN_ANDROID_SDK)
    }

    /// The directories that Gradle compiles.
    pub(crate) fn source_dirs(&self) -> &[PathBuf] {
        &self.dirs
    }

    /// A digest of every source.
    pub(crate) fn digest(&self) -> Result<String, String> {
        let digests: Result<Vec<String>, String> = self.dirs.iter().map(|dir| crate::plugin::sha256_path_recursive(dir)).collect();
        Ok(crate::plugin::sha256_hex(digests?.join("\n").as_bytes()))
    }

    /// Says which adapters are not in `unpacked`, an unzipped `.apk` or `.aab`.
    pub(crate) fn missing_classes(&self, unpacked: &Path) -> Result<Vec<String>, String> {
        if self.classes.is_empty() {
            return Ok(Vec::new());
        }
        let mut dexes = Vec::new();
        for file in crate::release_audit::files_under(unpacked)?.iter().filter(|file| file.extension().is_some_and(|it| it == "dex")) {
            dexes.push(fs::read(file).map_err(|e| format!("cannot read {}: {e}", file.display()))?);
        }
        let is_there = |class: &str| {
            let name = format!("L{class};");
            dexes.iter().any(|dex| dex.windows(name.len()).any(|window| window == name.as_bytes()))
        };
        Ok(self.classes.iter().filter(|(_, class)| !is_there(class)).map(|(plugin, class)| no_class(plugin, class)).collect())
    }

    /// Compiles them to `.class` files in `work` and returns the directory, or `None` when there are none.
    fn compile(&mut self, sdk: &Path, project_root: &Path, work: &Path) -> Result<Option<Classes>, String> {
        if self.sources.is_empty() {
            return Ok(None);
        }
        let platform = crate::android_sdk::platform_jar(sdk)?;
        let runner = work.join("scion-runner.jar");
        crate::gradle::copy_runner(&runner, &runner_aar(project_root)?)?;
        let dir = work.join("adapter-classes");
        fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;

        let classpath = std::env::join_paths([&platform, &runner]).map_err(|e| e.to_string())?;
        let mut javac = jdk_command("javac", work)?;
        // As `scripts/build-android-runner.sh` compiles the runner.
        javac.args(["--release", "11", "-encoding", "UTF-8", "-proc:none", "-classpath"]).arg(classpath);
        for source in &self.sources {
            javac.arg(std::path::absolute(source).map_err(|e| e.to_string())?);
        }
        run_logged(javac.arg("-d").arg(&dir), "javac (the Android adapters of the plugins)")?;

        for (plugin, class) in &self.classes {
            if !dir.join(format!("{class}.class")).is_file() {
                self.notes.push(no_class(plugin, class));
            }
        }
        Ok(Some(Classes { dir, platform, runner }))
    }

    /// Compiles them into the dex files that follow the runner's `classes.dex`: none, or nearly always one.
    pub(crate) fn dex(&mut self, sdk: &Path, project_root: &Path, work: &Path) -> Result<Vec<PathBuf>, String> {
        let Some(classes) = self.compile(sdk, project_root, work)? else { return Ok(Vec::new()) };
        let d8 = crate::android_sdk::tool(sdk, "d8")?;
        let out = work.join("adapter-dex");
        fs::create_dir_all(&out).map_err(|e| format!("cannot create {}: {e}", out.display()))?;
        let mut command = Command::new(d8);
        apply_jdk_env(&mut command);
        command.current_dir(work).args(["--min-api", &MIN_ANDROID_SDK.to_string(), "--lib"]).arg(&classes.platform);
        command.arg("--classpath").arg(&classes.runner).arg("--output").arg(&out).args(class_files(&classes.dir)?);
        run_logged(&mut command, "d8 (the Android adapters of the plugins)")?;
        // `classes.dex`, then `classes2.dex` and so on, as the app counts them too.
        let numbered = (1..).map(|n| out.join(dex_name(n))).take_while(|dex| dex.is_file());
        let dexes: Vec<PathBuf> = numbered.collect();
        if dexes.is_empty() { Err("d8 wrote no classes.dex for the Android adapters".to_string()) } else { Ok(dexes) }
    }
}

fn no_class(plugin: &str, class: &str) -> String {
    format!(
        "{plugin}: its adapter has no class {}, by which the runner finds it, so every method of it is blocked on Android",
        class.replace('/', ".")
    )
}

/// Compiled adapters and what they were compiled against.
struct Classes {
    dir: PathBuf,
    platform: PathBuf,
    runner: PathBuf,
}

/// What the `n`th dex of an app is called, from 1.
pub(crate) fn dex_name(n: usize) -> String {
    if n == 1 { "classes.dex".to_string() } else { format!("classes{n}.dex") }
}

/// A tool of the JDK, run in `work`: one that crashes leaves its report where it stands.
fn jdk_command(tool: &str, work: &Path) -> Result<Command, String> {
    let path = find_jdk_tool(tool).ok_or_else(|| {
        format!("{tool} not found: a plugin of this app has an Android adapter in Java, which a JDK compiles ({})", crate::doctor::JDK_FIX)
    })?;
    let mut command = Command::new(path);
    command.current_dir(work);
    Ok(command)
}

fn class_files(dir: &Path) -> Result<BTreeSet<PathBuf>, String> {
    let mut found = BTreeSet::new();
    for entry in fs::read_dir(dir).map_err(|e| format!("cannot read {}: {e}", dir.display()))?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(class_files(&path)?);
        } else if path.extension().is_some_and(|extension| extension == "class") {
            found.insert(path);
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::android_package::{ApkContents, assemble_apk, runner_dex};
    use crate::paths::find_android_sdk;
    use crate::ship::{AndroidReleaseSpec, TempDirGuard, generate_android_release_manifest, inspect_zip_entries};
    use scion_plugin::generator::{AndroidLanguage, ScionSource, generate, written_android};
    use scion_plugin::{PluginCatalog, PluginTier};

    const PAY: &str = "package dev.scion.plugin.pay;\nimport dev.scion.runner.ScionPlugin;\npublic final class PayPlugin \
                       extends ScionPlugin {\n    public PayPlugin() {\n        super(\"pay\");\n        \
                       method(\"pay call\", call -> call.pass());\n    }\n}\n";

    struct App(TempDirGuard);

    impl App {
        /// An app with the plugin `pay`, whose manifest has `android` under `[android]`.
        fn new(android: &str) -> Self {
            let app = Self(TempDirGuard::new("android_adapters").unwrap());
            app.write("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n");
            app.write("src/lib.rs", "");
            app.write("plugins/pay/Cargo.toml", "[package]\nname = \"scion-plugin-pay\"\nversion = \"0.1.0\"\nedition = \"2024\"\n");
            app.write("plugins/pay/scion-plugin.toml", &format!("[plugin]\nname = \"scion-plugin-pay\"\nnative = [\"android\"]\n[android]\n{android}\n"));
            app
        }

        fn write(&self, path: &str, text: &str) {
            let path = self.0.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        fn find(&self) -> Result<Adapters, String> {
            find(self.0.path(), "app")
        }
    }

    /// The SDK, and a JDK to use it with. Without them what needs both is not executed, and the gate, which sets
    /// `SCION_REQUIRE_JVM`, fails.
    fn tools() -> Option<PathBuf> {
        let sdk = find_android_sdk().filter(|sdk| {
            crate::android_sdk::tool(sdk, "d8").is_ok() && crate::android_sdk::platform_jar(sdk).is_ok() && find_jdk_tool("javac").is_some()
        });
        if sdk.is_none() {
            assert!(std::env::var_os("SCION_REQUIRE_JVM").is_none(), "SCION_REQUIRE_JVM is set and there is no Android SDK with a JDK");
            eprintln!("not executed: no Android SDK with d8 and a platform, or no JDK");
        }
        sdk
    }

    fn holds(dex: &Path, class: &str) -> bool {
        let (bytes, name) = (fs::read(dex).unwrap(), format!("L{class};"));
        bytes.windows(name.len()).any(|window| window == name.as_bytes())
    }

    /// `/var` is a link to `/private/var`, and a path of a plugin that goes up from there went up too far.
    #[cfg(unix)]
    #[test]
    fn gradle_gets_a_directory_that_nobody_can_read_otherwise() {
        let app = App::new("");
        app.write("plugins/pay/native/android/PayPlugin.java", PAY);
        app.write("deep/down/shop/Cargo.toml", "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2024\"\n");
        app.write("deep/down/shop/src/lib.rs", "");
        app.write("deep/down/shop/scion.toml", "[plugins.pay]\npath = \"../../../plugins/pay\"\n");
        let link = app.0.path().join("link");
        std::os::unix::fs::symlink(app.0.path().join("deep/down"), &link).unwrap();
        let found = find(&link.join("shop"), "shop").unwrap();
        assert_eq!(found.source_dirs(), [app.0.path().join("plugins/pay/native/android").canonicalize().unwrap()]);
    }

    #[test]
    fn what_takes_gradle_is_named_and_nothing_else_comes_to_it() {
        let java = "plugins/pay/native/android/PayPlugin.java";
        let kotlin = "plugins/pay/native/android/PayPlugin.kt";
        let maven = "maven = [\"com.pay:sdk:1.0\"]";
        let archive = format!("aar_url = \"https://pay.dev/pay.aar\"\naar_sha256 = \"{}\"", "a".repeat(64));
        for (android, files, vendor, lock) in [
            ("", &[java][..], &[][..], false),
            ("", &[kotlin], &["Kotlin and its library (PayPlugin.kt)"], false),
            ("", &[java, kotlin], &["Kotlin and its library (PayPlugin.kt)"], false),
            (maven, &[java], &["com.pay:sdk:1.0 (scion-plugin-pay)"], true),
            (&archive, &[java], &["https://pay.dev/pay.aar (scion-plugin-pay)"], false),
            (&archive, &[], &["https://pay.dev/pay.aar (scion-plugin-pay)"], false),
            // A library that no adapter uses stays out, and the audit is as strict as ever.
            (maven, &[], &[], false),
        ] {
            let app = App::new(android);
            for file in files {
                app.write(file, PAY);
            }
            let found = app.find().unwrap();
            assert_eq!(found.vendor_code(), vendor, "{android} {files:?}");
            assert_eq!((found.needs_gradle(), found.needs_lock()), (!vendor.is_empty(), lock), "{android} {files:?}");
        }
    }

    #[test]
    fn a_library_has_one_exact_version() {
        for (library, why) in [
            ("com.pay:sdk", "group:name:version"),
            ("com.pay:sdk:1.0:sources", "group:name:version"),
            ("com.pay:sdk\\\"):1.0", "group:name:version"),
            ("com.pay:sdk:1.+", "one exact version"),
            ("com.pay:sdk:[1.0,2.0)", "one exact version"),
            ("com.pay:sdk:latest.release", "one exact version"),
            ("com.pay:sdk:1.0-SNAPSHOT", "one exact version"),
        ] {
            let app = App::new(&format!("maven = [\"{library}\"]"));
            app.write("plugins/pay/native/android/PayPlugin.java", PAY);
            let error = app.find().unwrap_err();
            assert!(error.contains(why) && error.starts_with("scion-plugin-pay: maven has"), "{library}: {error}");
        }
        let app = App::new("maven = [\"com.pay:sdk:1.0\"]");
        app.write("plugins/pay/native/android/PayPlugin.java", PAY);
        app.write("plugins/tip/Cargo.toml", "[package]\nname = \"scion-plugin-tip\"\nversion = \"0.1.0\"\nedition = \"2024\"\n");
        app.write("plugins/tip/native/android/TipPlugin.java", "class TipPlugin {}\n");
        let tip = |version: &str| app.write("plugins/tip/scion-plugin.toml", &format!("[plugin]\nname = \"scion-plugin-tip\"\nnative = [\"android\"]\n[android]\nmaven = [\"com.pay:sdk:{version}\"]\n"));
        tip("1.1");
        let error = app.find().unwrap_err();
        assert!(error.contains("com.pay:sdk in different versions") && error.contains("scion-plugin-tip com.pay:sdk:1.1"), "{error}");
        tip("1.0");
        assert_eq!(app.find().unwrap().coordinates().into_iter().collect::<Vec<_>>(), ["com.pay:sdk:1.0"]);
    }

    #[test]
    fn a_library_can_ask_for_a_newer_android_and_an_adapter_alone_cannot() {
        let app = App::new("maven = [\"com.pay:sdk:1.0\"]\nmin_sdk = 26");
        app.write("plugins/pay/native/android/PayPlugin.java", PAY);
        assert_eq!(app.find().unwrap().min_sdk(), 26);
        app.write("plugins/pay/scion-plugin.toml", "[plugin]\nname = \"scion-plugin-pay\"\nnative = [\"android\"]\n[android]\nmin_sdk = 26\n");
        assert!(app.find().unwrap_err().contains("missing(.., \"needs a newer Android\")"));
    }

    #[test]
    fn a_plugin_that_brings_nothing_is_named() {
        let nothing = App::new("maven = [\"com.pay:sdk:1.0\"]").find().unwrap();
        assert!(nothing.notes.len() == 1 && nothing.notes[0].contains("scion-plugin-pay: it has no Android adapter"), "{:?}", nothing.notes);

        // Without a word in the manifest the adapter would be left out, and nobody would know before a phone does.
        let silent = App::new("");
        silent.write("plugins/pay/scion-plugin.toml", "[plugin]\nname = \"scion-plugin-pay\"\nnative = [\"ios\"]\n");
        silent.write("plugins/pay/native/android/PayPlugin.java", PAY);
        let error = silent.find().unwrap_err();
        assert!(error.contains("scion-plugin-pay") && error.contains("PayPlugin.java") && error.contains("native"), "{error}");
        fs::remove_dir_all(silent.0.path().join("plugins/pay/native")).unwrap();
        assert!(silent.find().unwrap().notes.is_empty());

        for (file, why) in [("pay.cpp", "a .cpp file"), ("libs/pay.jar", "a .jar file"), ("res/pay.xml", "a .xml file")] {
            let app = App::new("");
            app.write("plugins/pay/native/android/PayPlugin.java", PAY);
            app.write(&format!("plugins/pay/native/android/{file}"), "");
            let error = app.find().unwrap_err();
            assert!(error.contains("would be left out") && error.contains(why), "{error}");
        }
    }

    /// The runner's dex stays the pinned one, byte for byte, and the adapters are in the next.
    #[test]
    fn a_java_adapter_is_the_second_dex_of_the_apk() {
        let Some(sdk) = tools() else { return };
        let app = App::new("maven = []");
        app.write("plugins/pay/native/android/PayPlugin.java", PAY);
        app.write("plugins/pay/native/android/dev/scion/pay/Help.java", "package dev.scion.pay;\npublic class Help {}\n");
        let work = TempDirGuard::new("adapter_apk").unwrap();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let runner_dex = runner_dex(&root).unwrap();
        let mut adapters = app.find().unwrap();
        let dexes = adapters.dex(&sdk, &root, work.path()).unwrap();
        assert_eq!((dexes.len(), adapters.notes.len()), (1, 0));
        for class in ["dev/scion/plugin/pay/PayPlugin", "dev/scion/pay/Help"] {
            assert!(holds(&dexes[0], class), "{class}");
        }
        assert!(!holds(&dexes[0], "dev/scion/runner/ScionViewMounter"), "the runner is in it again");

        let (manifest, res) = (work.path().join("AndroidManifest.xml"), work.path().join("res"));
        let spec = AndroidReleaseSpec {
            package_id: "com.scion.app".into(), app_label: "App".into(), native_lib: "app".into(),
            version_name: "0.1.0".into(), version_code: 1,
        };
        fs::write(&manifest, generate_android_release_manifest(&spec)).unwrap();
        let opts = crate::ship::ShipOptions::new(crate::ship::ShipPlatform::Android, "app", app.0.path().to_path_buf());
        crate::app_icon::write_android_resources(&res, &crate::app_icon::source(&opts).unwrap(), None).unwrap();
        let apk = |adapters: &[PathBuf], name: &str| {
            let work = work.path().join(name);
            fs::create_dir_all(&work).unwrap();
            let contents = ApkContents {
                manifest: &manifest, res: &res, runner_dex: &runner_dex, adapters, libraries: &[], lib_name: "app", shell: None,
                project_root: app.0.path(), guest: None,
            };
            let apk = assemble_apk(&sdk, &contents, &work).unwrap();
            let staged = work.join("apk_staging");
            assert_eq!(fs::read(staged.join("classes.dex")).unwrap(), fs::read(&runner_dex).unwrap());
            let mut dexes: Vec<_> = inspect_zip_entries(&apk).unwrap().into_iter().filter(|entry| entry.ends_with(".dex")).collect();
            // `zip` takes them as the directory has them.
            dexes.sort();
            dexes
        };
        assert_eq!(apk(&dexes, "with"), ["classes.dex", "classes2.dex"]);
        assert_eq!(apk(&[], "without"), ["classes.dex"]);

        // And the finished package is asked, wherever in it a dex is: an `.aab` has them in `base/dex`.
        let adapters = app.find().unwrap();
        let package = work.path().join("package");
        fs::create_dir_all(package.join("base/dex")).unwrap();
        fs::copy(&runner_dex, package.join("base/dex/classes.dex")).unwrap();
        let missing = adapters.missing_classes(&package).unwrap();
        assert!(missing.len() == 1 && missing[0].contains("no class dev.scion.plugin.pay.PayPlugin"), "{missing:?}");
        fs::copy(&dexes[0], package.join("base/dex/classes2.dex")).unwrap();
        assert_eq!(adapters.missing_classes(&package), Ok(Vec::new()));
    }

    #[test]
    fn a_class_the_runner_would_not_find_is_named() {
        let Some(sdk) = tools() else { return };
        let app = App::new("");
        app.write("plugins/pay/native/android/PayPlugin.java", &PAY.replace("plugin.pay;", "plugin.payment;"));
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let work = TempDirGuard::new("adapter_name").unwrap();
        let mut adapters = app.find().unwrap();
        adapters.dex(&sdk, &root, work.path()).unwrap();
        assert!(adapters.notes.len() == 1 && adapters.notes[0].contains("no class dev.scion.plugin.pay.PayPlugin"), "{:?}", adapters.notes);

        // What the compiler says of a mistake reaches whoever made it.
        app.write("plugins/pay/native/android/PayPlugin.java", &PAY.replace("call.pass()", "call.passes()"));
        let again = TempDirGuard::new("adapter_mistake").unwrap();
        let error = app.find().unwrap().dex(&sdk, &root, again.path()).unwrap_err();
        assert!(error.contains("javac") && error.contains("PayPlugin.java:6") && error.contains("passes"), "{error}");
    }

    /// Every table the generator writes in Java compiles against the runner, the one with a body among them.
    #[test]
    fn every_generated_adapter_compiles() {
        let Some(sdk) = tools() else { return };
        let work = TempDirGuard::new("adapter_catalog").unwrap();
        let mut adapters = Adapters::default();
        let source = ScionSource::Spec("version = \"0.1\"".into());
        let catalog = PluginCatalog::builtin().unwrap();
        for entry in catalog.entries().iter().filter(|e| e.tier != PluginTier::TierA && e.platforms.android) {
            // Written, over a library that only Gradle brings.
            if written_android(entry).is_some() && !entry.android_maven_deps.is_empty() {
                continue;
            }
            let files = generate(entry, &source);
            let java = written_android(entry).map_or_else(|| scion_plugin::generator::android_adapter(entry, AndroidLanguage::Java), str::to_string);
            assert!(files.values().any(|text| *text == java), "{}", entry.slug);
            let name = pascal_case(&entry.slug);
            let dir = work.path().join("src").join(&entry.slug);
            fs::create_dir_all(&dir).unwrap();
            let file = dir.join(format!("{name}Plugin.java"));
            fs::write(&file, java).unwrap();
            adapters.sources.push(file);
            adapters.classes.push((entry.crate_name(), format!("dev/scion/plugin/{}/{name}Plugin", entry.slug.replace('-', "_"))));
        }
        let count = adapters.sources.len();
        assert_eq!(count, 97, "every native entry of the catalogue that is for Android, but the two over a Maven library");
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let dexes = adapters.dex(&sdk, &root, work.path()).unwrap();
        assert_eq!((dexes.len(), adapters.notes.len()), (1, 0), "{:?}", adapters.notes);
        assert!(adapters.classes.iter().all(|(_, class)| holds(&dexes[0], class)));
    }
}
