//! The iOS halves of an app's plugins: the Swift and Objective-C in `native/ios/` of a plugin crate. A direct
//! build compiles each into a static archive with the selected Xcode ([`Adapters::compile`]), and Cargo links
//! it into the app's executable. The generated Xcode project compiles the same files (`adapter_target`).
//!
//! A plugin is a Swift module of its own, so two of them may name their files and their private types alike.
//! What a build cannot have is refused by name: an adapter that was left out would only show on a phone, as a
//! plugin that is blocked.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::android_adapters::{Archives, BUILT_IN};
use crate::plugin::{app_plugin_crates, has_native_half, pascal_case, sha256_hex};
use crate::release::run_logged;
use crate::xcode::packages::SwiftPackage;

/// Changes when the way an adapter is compiled does, so that no archive of the old way is used.
pub(crate) const RECIPE: &str = "2";

/// How many versions of one archive stay in the cache.
const KEPT: usize = 4;

/// What the plugins of an app have for iOS.
#[derive(Debug, Default)]
pub(crate) struct Adapters {
    pub(crate) halves: Vec<Half>,
    /// `(plugin, class)`: the class each adapter is found by, those in a pinned archive too.
    classes: Vec<(String, String)>,
    /// What a developer should know about the plugins that bring nothing to this build.
    pub notes: Vec<String>,
}

/// The iOS half of one plugin.
#[derive(Debug)]
pub(crate) struct Half {
    /// The crate, such as `scion-plugin-device-power`.
    pub plugin: String,
    /// `native/ios/` of it.
    pub dir: PathBuf,
    pub files: Sources,
    /// `[ios] frameworks` of its manifest.
    pub frameworks: Vec<String>,
    /// `[ios] swift_packages` of its manifest. Only Xcode resolves them.
    pub packages: Vec<SwiftPackage>,
}

/// Finds the iOS adapters of `package`, or says which of them this build cannot have. It runs no tool.
pub(crate) fn find(project_root: &Path, package: &str, archives: Archives) -> Result<Adapters, String> {
    let mut found = Adapters::default();
    for (dir, plugin) in app_plugin_crates(project_root, package)? {
        let half = dir.join("native/ios");
        let files = Sources::find(&half)?;
        // What SCION005 asks. Both hosts bring the native half of the built-in one.
        if !has_native_half(&dir, "ios") || plugin.name == BUILT_IN {
            crate::plugin::refuse_unnamed_half(&plugin, "ios", files.swift.first().or(files.clang.first()))?;
            continue;
        }
        if let Some(slug) = plugin.name.strip_prefix("scion-plugin-")
            && (files.is_adapter() || plugin.ios.xcframework_url.is_some())
        {
            found.classes.push((plugin.name.clone(), format!("ScionPlugin{}", pascal_case(slug))));
        }
        if plugin.ios.xcframework_url.is_some() {
            // Any source is that of the archive it pins.
            if archives == Archives::LeftOut {
                found.notes.push(format!(
                    "{}: its pinned .xcframework is not in this build, which has no Xcode; `scion ship --stage` links it",
                    plugin.name
                ));
            }
        } else if files.is_adapter() {
            let packages: Vec<SwiftPackage> = plugin.ios.swift_packages.iter().map(|line| SwiftPackage::parse(line)).collect::<Result<_, _>>()
                .map_err(|e| format!("{}: {e}", plugin.name))?;
            if let Some(package) = packages.first().filter(|_| archives == Archives::LeftOut) {
                return Err(format!(
                    "unsupported: the iOS adapter of {} uses the Swift package {}, which only Xcode resolves. Build the app \
                     with `scion open ios`, or with `scion ship --stage` and [ios] team_id",
                    plugin.name, package.url
                ));
            }
            for framework in &plugin.ios.frameworks {
                if framework.is_empty() || !framework.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    return Err(format!("`{framework}` in [ios] frameworks of {} is no framework's name", plugin.name));
                }
            }
            found.halves.push(Half {
                plugin: plugin.name,
                dir: std::path::absolute(&half).map_err(|e| e.to_string())?,
                files,
                frameworks: plugin.ios.frameworks,
                packages,
            });
        // An app that has extensions there is no plugin without an adapter.
        } else if !files.has_extensions {
            found.notes.push(format!(
                "{}: it has no iOS adapter in native/ios/, so every method of it is blocked on iOS",
                plugin.name
            ));
        }
    }
    found.notes.extend(crate::plugin::left_out_by_app(project_root, package, "ios")?);
    Ok(found)
}

/// The files of `native/ios/`, each list sorted.
#[derive(Debug, Default)]
pub(crate) struct Sources {
    pub swift: Vec<PathBuf>,
    /// Objective-C, C and C++.
    pub clang: Vec<PathBuf>,
    pub headers: Vec<PathBuf>,
    /// Every file that is there, because a source can include any of them.
    all: Vec<PathBuf>,
    /// Whether there are app extensions beside them, which are targets of their own (`xcode::extension`).
    has_extensions: bool,
}

impl Sources {
    fn find(half: &Path) -> Result<Self, String> {
        // Absolute, because the compilers run elsewhere.
        let half = &std::path::absolute(half).map_err(|e| e.to_string())?;
        let extensions = half.join("extensions");
        let mut found = Self { has_extensions: extensions.is_dir(), ..Self::default() };
        let mut pending = vec![half.clone()];
        while let Some(at) = pending.pop() {
            let entries = match fs::read_dir(&at) {
                Ok(entries) => entries,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(format!("cannot read {}: {e}", at.display())),
            };
            for entry in entries {
                let path = entry.map_err(|e| format!("cannot read {}: {e}", at.display()))?.path();
                // Not a part of the adapter, and a source of it can include what is there.
                if path == extensions {
                    found.all.extend(crate::release_audit::files_under(&path)?);
                    continue;
                }
                if path.is_dir() {
                    pending.push(path);
                    continue;
                }
                found.all.push(path.clone());
                let has = |text: &[u8], word: &[u8]| text.windows(word.len()).any(|found| found == word);
                let is_swift = path.extension().is_some_and(|extension| extension == "swift");
                if !is_swift && fs::read(&path).is_ok_and(|text| has(&text, b".incbin") || has(&text, b".include \\\"")) {
                    return Err(format!("{} takes in a file with the assembler's .incbin or .include, which no compiler lists: a change of it would not reach the app", path.display()));
                }
                match path.extension().and_then(|extension| extension.to_str()) {
                    Some("swift") => found.swift.push(path),
                    Some("m" | "mm" | "c" | "cc" | "cpp") => found.clang.push(path),
                    Some("h" | "hpp") => found.headers.push(path),
                    Some(what @ ("s" | "S" | "asm" | "metal" | "cxx" | "M" | "xib" | "storyboard" | "strings" | "mlmodel" | "java" | "kt" | "a" | "dylib")) => {
                        return Err(crate::android_adapters::not_compiled(&path, what, "Swift, Objective-C, C and C++ (.swift, .m, .mm, .c, .cc, .cpp)"));
                    }
                    _ => {}
                }
            }
        }
        found.swift.sort();
        found.clang.sort();
        found.headers.sort();
        found.all.sort();
        Ok(found)
    }

    fn is_adapter(&self) -> bool {
        !self.swift.is_empty() || !self.clang.is_empty()
    }

    /// The header through which its Swift sees its Objective-C: `<anything>-Bridging-Header.h`, Xcode's name.
    pub(crate) fn bridging_header(&self) -> Option<&PathBuf> {
        self.headers.iter().find(|path| path.to_string_lossy().ends_with("-Bridging-Header.h"))
    }

    /// Whether the linker needs the C++ library for it.
    pub(crate) fn has_cpp(&self) -> bool {
        self.clang.iter().any(|path| path.extension().is_some_and(|extension| extension != "m" && extension != "c"))
    }
}

/// One iOS build of an app.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Target<'a> {
    /// The Rust target: a phone, the Simulator or Mac Catalyst.
    pub triple: &'a str,
    /// Whether the app's Rust is optimized; the adapters then are too.
    pub optimized: bool,
    /// The oldest iOS it runs on. The adapters and Cargo get the same one: an app whose halves differ looks for
    /// Swift's concurrency library where it is not, and ends at launch.
    pub minimum: &'a str,
}

impl<'a> Target<'a> {
    pub(crate) fn new(triple: &'a str, optimized: bool) -> Self {
        Self { triple, optimized, minimum: crate::store_audit::MIN_IOS_VERSION }
    }
}

/// What Apple calls a target.
#[derive(Debug)]
struct Platform {
    arch: &'static str,
    sdk: &'static str,
    /// The directory of Swift's compatibility libraries in the toolchain.
    swift: &'static str,
    /// What follows the version in `arm64-apple-ios15.0`.
    suffix: &'static str,
}

impl Platform {
    fn of(triple: &str) -> Result<Self, String> {
        match triple {
            "aarch64-apple-ios" => Ok(Self { arch: "arm64", sdk: "iphoneos", swift: "iphoneos", suffix: "" }),
            "aarch64-apple-ios-sim" => Ok(Self { arch: "arm64", sdk: "iphonesimulator", swift: "iphonesimulator", suffix: "-simulator" }),
            "aarch64-apple-ios-macabi" => Ok(Self { arch: "arm64", sdk: "macosx", swift: "macosx", suffix: "-macabi" }),
            // A Mac with an Intel processor.
            "x86_64-apple-ios" => Ok(Self { arch: "x86_64", sdk: "iphonesimulator", swift: "iphonesimulator", suffix: "-simulator" }),
            "x86_64-apple-ios-macabi" => Ok(Self { arch: "x86_64", sdk: "macosx", swift: "macosx", suffix: "-macabi" }),
            _ => Err(format!("no adapter can be compiled for `{triple}`")),
        }
    }

    fn is_catalyst(&self) -> bool {
        self.sdk == "macosx"
    }
}

/// The compilers of the selected Xcode, for one platform.
#[derive(Debug)]
struct Toolchain {
    platform: Platform,
    sdk: PathBuf,
    /// `usr/bin` of the toolchain.
    bin: PathBuf,
    /// Its version and that of the SDK.
    version: String,
    /// In place of the selected Xcode.
    developer_dir: Option<PathBuf>,
}

impl Toolchain {
    fn find(triple: &str, developer_dir: Option<&Path>) -> Result<Self, String> {
        let platform = Platform::of(triple)?;
        let ask = |args: &[&str]| -> Result<String, String> {
            let mut xcrun = Command::new("xcrun");
            if let Some(dir) = developer_dir {
                xcrun.env("DEVELOPER_DIR", dir);
            }
            let out = xcrun.args(["--sdk", platform.sdk]).args(args).output().map_err(|e| format!("xcrun: {e}"))?;
            if out.status.success() {
                Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
            } else {
                Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
            }
        };
        let look = || -> Result<Self, String> {
            let sdk = PathBuf::from(ask(&["--show-sdk-path"])?);
            let swiftc = PathBuf::from(ask(&["--find", "swiftc"])?);
            let version = [ask(&["--show-sdk-build-version"])?, ask(&["swiftc", "--version"])?].join("\n");
            let bin = swiftc.parent().ok_or("swiftc has no directory")?.to_path_buf();
            Ok(Self { platform: Platform::of(triple)?, sdk, bin, version, developer_dir: developer_dir.map(Path::to_path_buf) })
        };
        look()
    }

    fn tool(&self, tool: &str, target: Target<'_>) -> Command {
        let mut command = Command::new("xcrun");
        if let Some(dir) = &self.developer_dir {
            command.env("DEVELOPER_DIR", dir);
        }
        command.env_remove("SDKROOT").args(["--sdk", self.platform.sdk, tool]);
        if tool == "swiftc" || tool.starts_with("clang") {
            command.arg("-target").arg(format!("{}-apple-ios{}{}", self.platform.arch, target.minimum, self.platform.suffix));
        }
        command
    }

    /// Where UIKit is for an app on macOS.
    fn ios_support(&self) -> PathBuf {
        self.sdk.join("System/iOSSupport")
    }

    fn has_framework(&self, name: &str) -> bool {
        let framework = format!("System/Library/Frameworks/{name}.framework");
        self.sdk.join(&framework).is_dir() || (self.platform.is_catalyst() && self.ios_support().join(&framework).is_dir())
    }
}

impl Half {
    /// The part of the names that is the plugin's: `DevicePower`.
    fn name(&self) -> String {
        pascal_case(self.plugin.strip_prefix("scion-plugin-").unwrap_or(&self.plugin))
    }

    /// Its Swift module, which is not called like the class in it.
    pub(crate) fn module(&self) -> String {
        format!("{}Adapter", self.name()).replace(|c: char| !c.is_ascii_alphanumeric(), "_")
    }

    /// The Objective-C class it is found by.
    pub(crate) fn class(&self) -> String {
        format!("ScionPlugin{}", self.name())
    }

    /// Its archive in `cache`, there or not. The path holds everything the archive depends on, so one that is
    /// there is right, and Cargo links again when it changes.
    fn archive(&self, cache: &Path, target: Target<'_>, tools: &Toolchain) -> Result<PathBuf, String> {
        let mut inputs = format!("{RECIPE}\n{}\n{target:?}\n", tools.version);
        // Every file, whatever it is called: a source can include `rate.inc`. One outside is refused (`refuse_outside`).
        for file in &self.files.all {
            let bytes = fs::read(file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
            // The whole path: the compilers write it into the debug information and into what `#file` says.
            inputs += &format!("{} {}\n", sha256_hex(&bytes), file.display());
        }
        let mode = if target.optimized { "release" } else { "debug" };
        let module = self.module();
        let dir = cache.join(format!("{module}-{}-{mode}", target.triple)).join(&sha256_hex(inputs.as_bytes())[..24]);
        Ok(dir.join(format!("lib{module}.a")))
    }

    /// Refuses what a compile read from outside the adapter, by the list that the compiler wrote of it: `.d` files, in `lists`. The
    /// archive would not be made again when such a file changes, and `scion check` never looked at it. What the compilers themselves
    /// bring is in `known`.
    fn refuse_outside(&self, lists: &[PathBuf], known: &[PathBuf]) -> Result<(), String> {
        let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let known: Vec<PathBuf> = known.iter().chain([&self.dir]).map(|dir| real(dir)).collect();
        for list in lists {
            let rules = fs::read_to_string(list).map_err(|e| format!("cannot read {}: {e}", list.display()))?;
            for file in depended_on(&rules) {
                if file.is_relative() {
                    return Err(format!("{}: {} names {}, and not where it is", self.plugin, list.display(), file.display()));
                }
                let file = real(&file);
                // A module that a compiler keeps for the next time is made from headers that are in the list too.
                if file.is_file() && file.extension().is_none_or(|kind| kind != "pcm") && !known.iter().any(|dir| file.starts_with(dir)) {
                    return Err(format!(
                        "{}: its iOS adapter includes {}, which is outside {}. Move it there: a change of it would not reach the app",
                        self.plugin,
                        file.display(),
                        self.dir.display()
                    ));
                }
            }
        }
        Ok(())
    }

    /// Compiles it into `archive`.
    fn compile(&self, archive: &Path, target: Target<'_>, tools: &Toolchain) -> Result<(), String> {
        let work = crate::ship::TempDirGuard::new("ios_adapter")?;
        let (work, module) = (work.path(), self.module());
        let support = tools.ios_support();
        let bridging = self.files.bridging_header();
        let (mut objects, mut lists) = (Vec::new(), Vec::new());
        if !self.files.swift.is_empty() {
            let object = work.join(format!("{module}.swift.o"));
            let mut swiftc = tools.tool("swiftc", target);
            swiftc.current_dir(work).arg("-sdk").arg(&tools.sdk);
            swiftc.args(["-swift-version", "5", "-parse-as-library", "-wmo", "-g", "-module-name", &module]);
            swiftc.args(if target.optimized { &["-O"][..] } else { &["-Onone", "-D", "DEBUG"] });
            if tools.platform.is_catalyst() {
                swiftc.arg("-Fsystem").arg(support.join("System/Library/Frameworks"));
                swiftc.arg("-I").arg(support.join("usr/lib/swift"));
            }
            if let Some(header) = bridging {
                swiftc.arg("-import-objc-header").arg(header);
            }
            if !self.files.clang.is_empty() {
                // `#import "DevicePowerAdapter-Swift.h"`, as in Xcode.
                swiftc.args(["-emit-objc-header", "-emit-objc-header-path"]).arg(work.join(format!("{module}-Swift.h")));
            }
            // Into the directory that it runs in, by the name of the module.
            swiftc.arg("-emit-dependencies");
            lists.push(work.join(format!("{module}.d")));
            swiftc.arg("-emit-object").args(&self.files.swift).arg("-o").arg(&object);
            run_logged(&mut swiftc, &format!("swiftc (the iOS adapter of {})", self.plugin))?;
            objects.push(object);
        }
        for (number, source) in self.files.clang.iter().enumerate() {
            let object = work.join(format!("{module}.{number}.o"));
            let cpp = source.extension().is_some_and(|extension| extension != "m" && extension != "c");
            let mut clang = tools.tool(if cpp { "clang++" } else { "clang" }, target);
            clang.current_dir(work).arg("-isysroot").arg(&tools.sdk);
            if tools.platform.is_catalyst() {
                clang.arg("-iframework").arg(support.join("System/Library/Frameworks"));
            }
            clang.args(["-g", if target.optimized { "-Os" } else { "-O0" }]);
            if source.extension().is_some_and(|extension| extension == "m" || extension == "mm") {
                clang.args(["-fobjc-arc", "-fmodules"]);
            }
            if cpp {
                clang.arg("-std=gnu++17");
            }
            lists.push(object.with_extension("d"));
            clang.args(["-MD", "-MF"]).arg(object.with_extension("d"));
            clang.arg("-I").arg(work).arg("-I").arg(&self.dir).arg("-c").arg(source).arg("-o").arg(&object);
            run_logged(&mut clang, &format!("clang (the iOS adapter of {})", self.plugin))?;
            objects.push(object);
        }
        let compilers = tools.bin.join("../..");
        self.refuse_outside(&lists, &[work.to_path_buf(), tools.sdk.clone(), compilers])?;
        let dir = archive.parent().ok_or("an archive has a directory")?;
        fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        // Written beside its place, so that a build that is stopped leaves no half of one.
        let partial = dir.join(format!("{}.partial", std::process::id()));
        let mut libtool = tools.tool("libtool", target);
        run_logged(libtool.args(["-static", "-D", "-o"]).arg(&partial).args(&objects), "libtool")?;
        fs::rename(&partial, archive).map_err(|e| format!("cannot write {}: {e}", archive.display()))?;
        forget_old(dir);
        Ok(())
    }
}

/// The files on the right of the rules in a `.d` file.
fn depended_on(rules: &str) -> Vec<PathBuf> {
    let text = rules.replace("\\\n", " ").replace("\\ ", "\u{0}");
    let files = text.lines().filter_map(|line| line.split_once(": ")).flat_map(|(_, files)| files.split_whitespace());
    files.map(|file| PathBuf::from(file.replace('\u{0}', " ").replace("$$", "$").replace("\\#", "#"))).collect()
}

fn no_class(plugin: &str, class: &str) -> String {
    format!("{plugin}: its adapter has no class @objc({class}), by which the host finds it, so every method of it is blocked on iOS")
}

/// Removes all but the newest versions of what is in `dir`, which are the directories beside it.
pub(crate) fn forget_old(dir: &Path) {
    let versions = dir.parent().and_then(|parent| fs::read_dir(parent).ok()).into_iter().flatten().flatten();
    let mut versions: Vec<_> = versions.filter_map(|it| Some((it.metadata().ok()?.modified().ok()?, it.path()))).collect();
    versions.sort();
    for (_, old) in versions.iter().rev().skip(KEPT).filter(|(_, path)| path != dir) {
        let _ = fs::remove_dir_all(old);
    }
}

/// How Cargo gets the adapters of an app into its executable.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Linked {
    /// Arguments for the linker driver. None when the app has no adapter.
    args: Vec<String>,
    minimum: String,
}

impl Linked {
    /// The Cargo command that builds the app. Without an adapter it is the one of any other app.
    pub(crate) fn verb(&self) -> &'static str {
        if self.args.is_empty() { "build" } else { "rustc" }
    }

    /// Completes `cargo`, which begins with [`Linked::verb`] and builds `package`. Nothing may be added to it
    /// afterwards but through [`before_compiler_args`].
    ///
    /// The arguments are those of the executable alone, so nothing else is compiled again when they change.
    pub(crate) fn finish(&self, cargo: &mut Command, package: &str) {
        if self.args.is_empty() {
            return;
        }
        if !cargo.get_args().any(|arg| arg == "--bin") {
            cargo.args(["--bin", package]);
        }
        cargo.env("IPHONEOS_DEPLOYMENT_TARGET", &self.minimum).arg("--");
        for arg in &self.args {
            cargo.arg("-C").arg(format!("link-arg={arg}"));
        }
    }
}

/// `cargo` with `arg` among Cargo's own arguments, also when some for the compiler follow them.
pub(crate) fn before_compiler_args(cargo: &Command, arg: &str) -> Command {
    let mut with = Command::new(cargo.get_program());
    let args: Vec<_> = cargo.get_args().collect();
    let split = args.iter().position(|arg| *arg == "--").unwrap_or(args.len());
    with.args(&args[..split]).arg(arg).args(&args[split..]);
    if let Some(dir) = cargo.get_current_dir() {
        with.current_dir(dir);
    }
    for (name, value) in cargo.get_envs() {
        match value {
            Some(value) => with.env(name, value),
            None => with.env_remove(name),
        };
    }
    with
}

/// Where the archives are kept.
fn cache_dir() -> PathBuf {
    crate::paths::scion_home().join("cache").join("ios-adapters")
}

impl Adapters {
    /// Refuses what [`Half::refuse_outside`] refuses, in what Xcode built below `derived`: it writes the same lists.
    pub(crate) fn refuse_outside(&self, derived: &Path) -> Result<(), String> {
        if self.halves.is_empty() {
            return Ok(());
        }
        let xcode = Toolchain::find("aarch64-apple-ios", None)?;
        let all = crate::release_audit::files_under(derived)?;
        for half in &self.halves {
            let target = format!("{}.build", half.module());
            let is_its = |file: &&PathBuf| file.extension().is_some_and(|kind| kind == "d") && file.components().any(|part| part.as_os_str() == target.as_str());
            let lists: Vec<PathBuf> = all.iter().filter(is_its).cloned().collect();
            if lists.is_empty() {
                return Err(format!("{}: Xcode left no list of what its iOS adapter was compiled from", half.plugin));
            }
            half.refuse_outside(&lists, &[derived.to_path_buf(), xcode.sdk.clone(), xcode.bin.join("../..")])?;
        }
        Ok(())
    }

    /// Says which adapters are not in `app`, a finished `.app`.
    pub(crate) fn missing_classes(&self, app: &Path) -> Result<Vec<String>, String> {
        if self.classes.is_empty() {
            return Ok(Vec::new());
        }
        let binaries = scion_ios_deploy::app_bundle_binaries(app).map_err(|e| format!("cannot look for the adapters in the app: {e}"))?;
        let mut all = Vec::new();
        for binary in &binaries {
            all.push(fs::read(binary).map_err(|e| format!("cannot read {}: {e}", binary.display()))?);
        }
        // The name as the Objective-C runtime reads it, which stripping leaves.
        let is_there = |class: &str| {
            let name = format!("{class}\0");
            all.iter().any(|bytes| bytes.windows(name.len()).any(|window| window == name.as_bytes()))
        };
        Ok(self.classes.iter().filter(|(_, class)| !is_there(class)).map(|(plugin, class)| no_class(plugin, class)).collect())
    }

    /// Compiles the adapters that have changed for `target`, and says how Cargo links all of them.
    pub(crate) fn compile(&mut self, target: Target<'_>) -> Result<Linked, String> {
        self.compile_in(&cache_dir(), target, None)
    }

    fn compile_in(&mut self, cache: &Path, target: Target<'_>, developer_dir: Option<&Path>) -> Result<Linked, String> {
        let Some(tools) = self.tools(target, developer_dir)? else { return Ok(Linked::default()) };
        for half in &self.halves {
            let archive = half.archive(cache, target, &tools)?;
            if archive.is_file() {
                // In use, so it is not one of the old ones.
                let _ = fs::File::open(archive.with_file_name("")).and_then(|dir| dir.set_modified(std::time::SystemTime::now()));
            } else {
                half.compile(&archive, target, &tools)?;
            }
            let class = format!("_OBJC_CLASS_$_{}", half.class());
            let bytes = fs::read(&archive).map_err(|e| format!("cannot read {}: {e}", archive.display()))?;
            if !bytes.windows(class.len()).any(|window| window == class.as_bytes()) {
                self.notes.push(no_class(&half.plugin, &half.class()));
            }
        }
        self.link(cache, target, &tools)
    }

    /// How Cargo links the adapters as they are now, without compiling one.
    pub(crate) fn linked(&self, target: Target<'_>) -> Result<Linked, String> {
        match self.tools(target, None)? {
            Some(tools) => self.link(&cache_dir(), target, &tools),
            None => Ok(Linked::default()),
        }
    }

    fn tools(&self, target: Target<'_>, developer_dir: Option<&Path>) -> Result<Option<Toolchain>, String> {
        if self.halves.is_empty() {
            return Ok(None);
        }
        Toolchain::find(target.triple, developer_dir).map(Some).map_err(|why| {
            let plugins: Vec<&str> = self.halves.iter().map(|half| half.plugin.as_str()).collect();
            format!(
                "blocked: Xcode on a Mac compiles the iOS adapter of {}, and none is ready here ({}). Install Xcode with \
                 the iOS platform and select it: `sudo xcode-select -s /Applications/Xcode.app`",
                plugins.join(", "),
                why.lines().next().unwrap_or("it says nothing")
            )
        })
    }

    fn link(&self, cache: &Path, target: Target<'_>, tools: &Toolchain) -> Result<Linked, String> {
        let mut args = Vec::new();
        for half in &self.halves {
            // All of it: nothing names the class of an adapter, so the linker would leave it out.
            let archive = half.archive(cache, target, tools)?.display().to_string();
            args.extend(["-Xlinker".into(), "-force_load".into(), "-Xlinker".into(), archive]);
            for framework in &half.frameworks {
                if tools.has_framework(framework) {
                    // Weak, because it may be newer than the oldest iOS the app runs on.
                    args.extend(["-weak_framework".into(), framework.clone()]);
                } else if tools.platform.sdk == "iphoneos" {
                    return Err(format!("the iOS SDK has no framework {framework}, which {} names in its scion-plugin.toml", half.plugin));
                }
            }
        }
        if self.halves.iter().any(|half| half.files.has_cpp()) {
            args.push("-lc++".into());
        }
        if self.halves.iter().any(|half| !half.files.swift.is_empty()) {
            // The libraries of the system, and the archives that bring an older one up to date.
            let mut dirs = vec![tools.sdk.join("usr/lib/swift")];
            if tools.platform.is_catalyst() {
                dirs.insert(0, tools.ios_support().join("usr/lib/swift"));
                args.push(format!("-F{}", tools.ios_support().join("System/Library/Frameworks").display()));
            }
            dirs.push(tools.bin.join("../lib/swift").join(tools.platform.swift));
            args.extend(dirs.iter().map(|dir| format!("-L{}", dir.display())));
        }
        Ok(Linked { args, minimum: target.minimum.to_string() })
    }
}

/// What the app's target of an Xcode project links beside the libraries of `halves`.
pub(super) fn xcode_link_flags(halves: &[Half]) -> String {
    let mut flags = String::new();
    for framework in halves.iter().flat_map(|half| &half.frameworks) {
        flags += &format!(" -weak_framework {framework}");
    }
    if halves.iter().any(|half| half.files.has_cpp()) {
        flags += " -lc++";
    }
    flags
}

/// Finds and compiles the iOS adapters of `package` for a direct build, and prints what `command` leaves out.
pub(crate) fn prepare(command: &str, project_root: &Path, package: &str, target: Target<'_>) -> Result<Linked, String> {
    let mut adapters = find(project_root, package, Archives::LeftOut)?;
    let linked = adapters.compile(target)?;
    for note in &adapters.notes {
        eprintln!("[{command}] {note}");
    }
    Ok(linked)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ship::TempDirGuard;

    struct App(TempDirGuard);

    impl App {
        /// An app with the plugin `name`, whose manifest ends in `manifest`.
        fn new(name: &str, manifest: &str) -> Self {
            let app = Self(TempDirGuard::new("ios_adapters").unwrap());
            app.write("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n");
            app.write("src/lib.rs", "");
            app.write("plugins/pay/Cargo.toml", &format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n"));
            app.write("plugins/pay/scion-plugin.toml", &format!("[plugin]\nname = \"{name}\"\n{manifest}\n"));
            app
        }

        fn write(&self, path: &str, text: &str) {
            let path = self.0.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        fn find(&self, archives: Archives) -> Result<Adapters, String> {
            find(self.0.path(), "app", archives)
        }

        /// Compiles its adapters for Mac Catalyst into a cache of its own.
        fn compile(&self) -> Result<(Linked, Vec<String>), String> {
            let mut adapters = self.find(Archives::LeftOut)?;
            let linked = adapters.compile_in(&self.0.path().join("cache"), CATALYST, None)?;
            Ok((linked, adapters.notes))
        }

        /// Links `main` with its adapters the way Cargo does, and returns what the program says.
        fn run(&self, linked: &Linked, main: &str) -> String {
            self.write("main.m", main);
            let (tools, program) = (Toolchain::find(CATALYST.triple, None).unwrap(), self.0.path().join("program"));
            let mut clang = tools.tool("clang", CATALYST);
            clang.arg("-isysroot").arg(&tools.sdk).arg("-iframework").arg(tools.ios_support().join("System/Library/Frameworks"));
            clang.arg(self.0.path().join("main.m")).args(&linked.args).args(["-dead_strip", "-lobjc", "-framework", "Foundation", "-o"]).arg(&program);
            run_logged(&mut clang, "clang").unwrap();
            let out = Command::new(&program).output().unwrap();
            assert!(out.status.success(), "{out:?}");
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        }

        /// Its compiled archives.
        fn archives(&self) -> Vec<PathBuf> {
            let dirs = |dir: &Path| fs::read_dir(dir).into_iter().flatten().flatten().map(|it| it.path()).collect::<Vec<_>>();
            dirs(&self.0.path().join("cache")).iter().flat_map(|it| dirs(it)).flat_map(|it| dirs(&it)).collect()
        }
    }

    const PAY: &str = "scion-plugin-pay";
    const BOTH: [Archives; 2] = [Archives::LeftOut, Archives::Linked];
    const CATALYST: Target<'static> = Target { triple: "aarch64-apple-ios-macabi", optimized: false, minimum: crate::store_audit::MIN_IOS_VERSION };

    const SWIFT: &str = "import UIKit\n\n@objc(ScionPluginPay)\npublic final class ScionPluginPay: NSObject {\n    \
                         @objc public static func total() -> Int { PayMath.twice(21) }\n}\n";

    /// Whether this machine has an Xcode with the iOS SDK. Where it has none, what needs one is not executed.
    fn has_xcode() -> bool {
        let ready = cfg!(target_os = "macos") && Toolchain::find(CATALYST.triple, None).is_ok();
        if !ready {
            assert!(std::env::var_os("SCION_REQUIRE_XCODE").is_none(), "SCION_REQUIRE_XCODE is set and there is no Xcode");
            eprintln!("not executed: no Xcode");
        }
        ready
    }

    /// Swift and Objective-C that call each other.
    fn mixed() -> App {
        let app = App::new(PAY, "native = [\"ios\"]\n[ios]\nframeworks = [\"UIKit\", \"StoreKit\"]");
        app.write("plugins/pay/native/ios/PayPlugin.swift", SWIFT);
        app.write("plugins/pay/native/ios/Pay-Bridging-Header.h", "#import \"math/PayMath.h\"\n");
        app.write("plugins/pay/native/ios/math/PayMath.h", "#import <Foundation/Foundation.h>\n@interface PayMath : NSObject\n+ (NSInteger)twice:(NSInteger)n;\n@end\n");
        app.write(
            "plugins/pay/native/ios/math/PayMath.m",
            "#import \"math/PayMath.h\"\n#import \"PayAdapter-Swift.h\"\n@implementation PayMath\n+ (NSInteger)twice:(NSInteger)n { return ScionPluginPay.class ? 2 * n : 0; }\n@end\n",
        );
        app
    }

    /// The archive goes into a program the way Cargo puts it there, and the program finds the class by name.
    #[test]
    fn an_adapter_is_compiled_linked_and_found_by_name() {
        if !has_xcode() {
            return;
        }
        let app = mixed();
        let (linked, notes) = app.compile().unwrap();
        assert_eq!((linked.verb(), notes), ("rustc", Vec::new()));

        let main =
            "#import <objc/message.h>\n#import <objc/runtime.h>\n#include <stdio.h>\nint main(void) {\n  Class it = objc_getClass(\"ScionPluginPay\");\n  \
             if (!it) return 1;\n  printf(\"%ld\\n\", ((long (*)(id, SEL))objc_msgSend)((id)it, sel_registerName(\"total\")));\n  return 0;\n}\n";
        assert_eq!(app.run(&linked, main), "42");
    }

    /// The bridge that every plugin gets, asked as the host asks it: a call that the app stopped before it began does
    /// nothing, and a stream whose event is no JSON is told to stop.
    #[test]
    fn the_bridge_stops_what_nobody_waits_for() {
        if !has_xcode() {
            return;
        }
        let app = App::new(PAY, "native = [\"ios\"]");
        let bridge = Path::new(env!("CARGO_MANIFEST_DIR")).join("../scion-plugin/src/templates/ios_bridge.swift.tmpl");
        app.write("plugins/pay/native/ios/ScionBridge.swift", &fs::read_to_string(bridge).unwrap().replace("{{PASCAL}}", "Pay").replace("{{SLUG}}", "pay"));
        app.write(
            "plugins/pay/native/ios/PayPlugin.swift",
            r#"import Foundation

@objc(ScionPluginPay)
public final class ScionPluginPay: NSObject {
    static let methods: [String: Work<ScionCall>] = [
        "delete call -> nothing": .does { call in print("deleted"); call.pass() },
        "sense stream -> level:float": .does { call in
            call.event(0.5)
            call.onStop { print("sensor off") }
            call.event(Double.nan)
            call.event(0.7)
        },
        "late stream -> level:float": .does { call in
            call.event(Double.nan)
            call.onStop { print("late sensor off") }
        },
    ]
    static let permissions: [String: (status: Work<ScionCall>, request: Work<ScionCall>)] = [:]
    static let hooks: [String: Work<[String: Any]>] = [:]
    static let views: [String: ScionView] = [:]
}
"#,
        );
        let (linked, _) = app.compile().unwrap();
        let main = r#"#import <Foundation/Foundation.h>
@protocol Bridge
+ (void)scionInvoke:(uint64_t)id method:(NSString *)method args:(NSString *)args reply:(void (^)(uint64_t, NSString *))reply;
+ (void)scionCancel:(uint64_t)id;
@end
int main(void) {
  setvbuf(stdout, NULL, _IONBF, 0);
  Class<Bridge> it = (Class<Bridge>)NSClassFromString(@"ScionPluginPay");
  if (!it) return 1;
  void (^reply)(uint64_t, NSString *) = ^(uint64_t id, NSString *said) { printf("%llu %s\n", id, said.UTF8String); };
  [it scionCancel:1];
  [it scionInvoke:1 method:@"delete" args:@"{}" reply:reply];
  [it scionInvoke:2 method:@"delete" args:@"{}" reply:reply];
  [it scionInvoke:3 method:@"sense" args:@"{}" reply:reply];
  [it scionCancel:3];
  [it scionInvoke:4 method:@"late" args:@"{}" reply:reply];
  return 0;
}
"#;
        let said = app.run(&linked, main);
        let lines: Vec<&str> = said.lines().collect();
        // The fields of an answer have no order.
        let has = |line: &str, parts: &[&str]| parts.iter().all(|part| line.contains(part));
        assert_eq!(lines.len(), 8, "{said}");
        assert!(has(lines[0], &["1 {\"not_executed\"", "\"code\":\"stopped\"", "stopped before it began"]), "{said}");
        assert_eq!(lines[1..4], ["deleted", "2 {\"passed\":null}", "3 {\"event\":0.5}"], "{said}");
        assert!(has(lines[4], &["3 {\"inconclusive\"", "unreadable_reply"]) && lines[5] == "sensor off", "{said}");
        assert!(has(lines[6], &["4 {\"inconclusive\"", "unreadable_reply"]) && lines[7] == "late sensor off", "{said}");
    }

    /// The archive is made again for every file that a source can include, and one outside is refused.
    #[test]
    fn an_included_file_is_a_part_of_the_adapter() {
        if !has_xcode() {
            return;
        }
        let app = App::new(PAY, "native = [\"ios\"]");
        app.write("plugins/pay/native/ios/PayPlugin.m", "#import <Foundation/Foundation.h>\n@interface ScionPluginPay : NSObject\n@end\n@implementation ScionPluginPay\n+ (long)total {\n#include \"rate.inc\"\n}\n@end\n");
        app.write("plugins/pay/native/ios/rate.inc", "return 1;\n");
        let (first, notes) = app.compile().unwrap();
        assert_eq!(notes, Vec::<String>::new());
        app.write("plugins/pay/native/ios/rate.inc", "return 2;\n");
        assert_ne!(app.compile().unwrap().0, first);

        app.write("shared/rate.h", "#define RATE 3\n");
        let source = app.0.path().join("plugins/pay/native/ios/PayPlugin.m");
        let text = fs::read_to_string(&source).unwrap();
        fs::write(&source, format!("#include \"../../../../shared/rate.h\"\n{text}")).unwrap();
        let refused = |app: &App| {
            let error = app.compile().unwrap_err();
            assert!(error.contains("iOS adapter includes") && error.contains("shared/rate.h, which is outside"), "{error}");
        };
        refused(&app);
        // The ways around a question that was asked with other flags than the compile has.
        for condition in ["#if __has_feature(modules)", "#ifndef __OPTIMIZE__", "#if __has_include(\"../../../../shared/rate.h\")"] {
            fs::write(&source, format!("{condition}\n#include \"../../../../shared/rate.h\"\n#endif\n{text}")).unwrap();
            refused(&app);
        }
        fs::write(&source, format!("asm(\".incbin \\\"/etc/hosts\\\"\");\n{text}")).unwrap();
        assert!(app.compile().unwrap_err().contains("the assembler's .incbin"));
        // A bridging header is read by the Swift compiler.
        fs::remove_file(&source).unwrap();
        app.write("plugins/pay/native/ios/PayPlugin.swift", &SWIFT.replace("PayMath.twice(21)", "42"));
        app.write("plugins/pay/native/ios/Pay-Bridging-Header.h", "#include \"../../../../shared/rate.h\"\n");
        refused(&app);
        app.write("plugins/pay/native/ios/Pay-Bridging-Header.h", "");
        let (before, _) = app.compile().unwrap();
        // What belongs to an app extension can be included too.
        app.write("plugins/pay/native/ios/extensions/notify/rate.h", "");
        assert_ne!(app.compile().unwrap().0, before);
    }

    /// What Xcode or anybody else built is asked too: an app without its adapter is no app to send to a store.
    #[test]
    fn a_finished_app_without_its_adapter_is_found() {
        let app = App::new(PAY, "native = [\"ios\"]");
        app.write("plugins/pay/native/ios/PayPlugin.swift", SWIFT);
        let adapters = app.find(Archives::Linked).unwrap();
        let bundle = app.0.path().join("Shop.app");
        app.write("Shop.app/Info.plist", "<?xml version=\"1.0\"?><plist version=\"1.0\"><dict><key>CFBundleExecutable</key><string>Shop</string></dict></plist>");
        let binary = |names: &str| fs::write(bundle.join("Shop"), [&[0xcf, 0xfa, 0xed, 0xfe][..], &[0; 28], names.as_bytes()].concat()).unwrap();
        // A longer name is another class.
        binary("ScionPluginPayments\0");
        let missing = adapters.missing_classes(&bundle).unwrap();
        assert!(missing.len() == 1 && missing[0].contains("no class @objc(ScionPluginPay)"), "{missing:?}");
        binary("ScionPluginPay\0");
        assert_eq!(adapters.missing_classes(&bundle), Ok(Vec::new()));
    }

    #[test]
    fn nothing_is_compiled_again_until_something_changes() {
        if !has_xcode() {
            return;
        }
        let app = App::new(PAY, "native = [\"ios\"]");
        let swift = SWIFT.replace("PayMath.twice(21)", "42");
        app.write("plugins/pay/native/ios/PayPlugin.swift", &swift);
        let (first, _) = app.compile().unwrap();
        let archives = app.archives();
        assert_eq!(archives.len(), 1);
        // A compiler would write it again.
        fs::write(&archives[0], fs::read(&archives[0]).unwrap().iter().chain(b"mark").copied().collect::<Vec<_>>()).unwrap();
        assert_eq!(app.compile().unwrap().0, first);
        assert!(fs::read(&archives[0]).unwrap().ends_with(b"mark"), "it was compiled again");

        // Cargo sees another path, and links again.
        app.write("plugins/pay/native/ios/PayPlugin.swift", &swift.replace("42", "43"));
        assert_ne!(app.compile().unwrap().0, first);
        assert_eq!(app.archives().len(), 2);
        for n in 0..5 {
            app.write("plugins/pay/native/ios/PayPlugin.swift", &swift.replace("42", &format!("10{n}")));
            app.compile().unwrap();
        }
        assert_eq!(app.archives().len(), KEPT);
    }

    #[test]
    fn a_mistake_a_missing_class_and_a_missing_tool_are_named() {
        if !has_xcode() {
            return;
        }
        let app = App::new(PAY, "native = [\"ios\"]");
        app.write("plugins/pay/native/ios/PayPlugin.swift", &SWIFT.replace("PayMath.twice(21)", "\"no number\""));
        let error = app.compile().unwrap_err();
        assert!(error.contains("swiftc (the iOS adapter of scion-plugin-pay)"), "{error}");
        assert!(error.contains("PayPlugin.swift:5:") && error.contains("error: cannot convert"), "{error}");
        assert_eq!(app.archives(), Vec::<PathBuf>::new());

        app.write("plugins/pay/native/ios/PayPlugin.swift", "");
        app.write("plugins/pay/native/ios/Pay.m", "int pay(void) { return missing; }\n");
        let error = app.compile().unwrap_err();
        assert!(error.contains("clang (the iOS adapter of") && error.contains("Pay.m:1:"), "{error}");

        app.write("plugins/pay/native/ios/Pay.m", "int pay(void) { return 1; }\n");
        let (_, notes) = app.compile().unwrap();
        assert!(notes.len() == 1 && notes[0].contains("no class @objc(ScionPluginPay)"), "{notes:?}");

        let gone = app.0.path().join("no-xcode");
        let error = app.find(Archives::LeftOut).unwrap().compile_in(&gone, CATALYST, Some(&gone)).unwrap_err();
        assert!(error.starts_with("blocked: Xcode on a Mac compiles the iOS adapter of scion-plugin-pay") && error.contains("xcode-select -s"), "{error}");
    }

    #[test]
    fn a_framework_that_is_none_is_refused() {
        let app = App::new(PAY, "native = [\"ios\"]\n[ios]\nframeworks = [\"UIKit -Wl,-x\"]");
        app.write("plugins/pay/native/ios/PayPlugin.swift", SWIFT);
        assert!(app.find(Archives::LeftOut).unwrap_err().contains("is no framework's name"));
        if !has_xcode() {
            return;
        }
        let app = App::new(PAY, "native = [\"ios\"]\n[ios]\nframeworks = [\"StoreKitt\"]");
        app.write("plugins/pay/native/ios/PayPlugin.swift", SWIFT);
        let adapters = app.find(Archives::LeftOut).unwrap();
        let error = adapters.linked(Target::new("aarch64-apple-ios", true)).unwrap_err();
        assert!(error.contains("no framework StoreKitt") && error.contains(PAY), "{error}");
    }

    /// An app without an adapter is built by the command it always was.
    #[test]
    fn cargo_gets_the_adapters_and_an_app_without_one_is_left_alone() {
        let args = |command: &Command| command.get_args().map(|arg| arg.to_string_lossy().into_owned()).collect::<Vec<_>>();
        let cargo = |linked: &Linked| {
            let mut cargo = Command::new("cargo");
            cargo.args([linked.verb(), "-p", "app"]);
            linked.finish(&mut cargo, "app");
            cargo
        };
        let none = cargo(&Linked::default());
        assert_eq!(args(&none), ["build", "-p", "app"]);
        assert_eq!(none.get_envs().count(), 0);
        // And no tool is looked for.
        let missing = Path::new("/no-xcode");
        assert_eq!(Adapters::default().compile_in(missing, CATALYST, Some(missing)), Ok(Linked::default()));

        let linked = Linked { args: vec!["-lc++".into()], minimum: crate::store_audit::MIN_IOS_VERSION.into() };
        let mut one = cargo(&linked);
        assert_eq!(args(&one), ["rustc", "-p", "app", "--bin", "app", "--", "-C", "link-arg=-lc++"]);
        one.current_dir("/").env_remove("SDKROOT");
        let one = before_compiler_args(&one, "--message-format=json");
        assert_eq!(args(&one), ["rustc", "-p", "app", "--bin", "app", "--message-format=json", "--", "-C", "link-arg=-lc++"]);
        assert_eq!(one.get_current_dir(), Some(Path::new("/")));
        let envs: Vec<_> = one.get_envs().map(|(name, value)| (name.to_str().unwrap(), value.and_then(|it| it.to_str()))).collect();
        assert_eq!(envs, [("IPHONEOS_DEPLOYMENT_TARGET", Some(crate::store_audit::MIN_IOS_VERSION)), ("SDKROOT", None)]);
    }

    /// Runs `bin` as an app on this Mac until it has said `lines` or a minute is over, and returns what it said.
    fn run_app(bin: &Path, lines: &[&str]) -> String {
        use std::io::{BufRead, BufReader};
        let dir = TempDirGuard::new("catalyst_app").unwrap();
        let contents = dir.path().join("Probe.app/Contents");
        fs::create_dir_all(contents.join("MacOS")).unwrap();
        fs::copy(bin, contents.join("MacOS/probe")).unwrap();
        let plist = [
            ("CFBundleExecutable", "probe"),
            ("CFBundleIdentifier", "dev.scion.plugin-probe"),
            ("CFBundlePackageType", "APPL"),
            ("CFBundleVersion", "1"),
            ("LSMinimumSystemVersion", "14.0"),
        ];
        let plist: String = plist.iter().map(|(key, value)| format!("<key>{key}</key><string>{value}</string>")).collect();
        fs::write(contents.join("Info.plist"), format!("<plist version=\"1.0\"><dict>{plist}</dict></plist>")).unwrap();
        run_logged(Command::new("codesign").args(["-s", "-", "--force"]).arg(dir.path().join("Probe.app")), "codesign").unwrap();
        let mut app = Command::new(contents.join("MacOS/probe")).stdout(std::process::Stdio::piped()).spawn().unwrap();
        let (send, said) = std::sync::mpsc::channel();
        let out = BufReader::new(app.stdout.take().unwrap());
        std::thread::spawn(move || out.lines().map_while(Result::ok).try_for_each(|line| send.send(line)));
        let (mut all, end) = (String::new(), std::time::Instant::now() + std::time::Duration::from_secs(60));
        while !lines.iter().all(|line| all.contains(line)) {
            let Ok(line) = said.recv_timeout(end.saturating_duration_since(std::time::Instant::now())) else { break };
            all += &format!("{line}\n");
        }
        let _ = app.kill();
        let _ = app.wait();
        // Printed, not returned, with two answers held back. The plugin tour asks this machine for its address book and
        // its calendar, and a failing test publishes whatever was printed: libtest writes the captured output of a test
        // that fails, and the gate keeps that log as evidence. The caller still gets the real text to assert on. On this
        // machine both answer `blocked (permission): not_asked` and nothing of anyone's has ever been printed, but the
        // test would pass and print the lot on a machine where the permission had been granted.
        // A named state is a verdict and says nothing about anybody; anything else is the machine's own answer.
        let reads_this_machine = |line: &str| {
            for call in ["contacts.search_contacts:", "calendar.list_events:"] {
                let Some(answer) = line.strip_prefix(call) else { continue };
                let answer = answer.trim_start();
                if !["blocked (", "failed (", "unsupported ("].iter().any(|state| answer.starts_with(state)) {
                    return Some(call);
                }
            }
            None
        };
        let shown: String = all
            .lines()
            .map(|line| match reads_this_machine(line) {
                Some(call) => format!("{call} <held back: this machine's own contacts or appointments>\n"),
                None => format!("{line}\n"),
            })
            .collect();
        println!("{shown}");
        all
    }

    /// What `scion plugin new` writes runs as it is: an app with it is made, built for this Mac and asked.
    #[test]
    #[ignore = "builds an app and opens it on this Mac"]
    fn a_new_plugin_works_on_uikit_before_a_line_of_it_is_written() {
        let app = TempDirGuard::new("new_plugin").unwrap();
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").canonicalize().unwrap();
        let write = |path: &str, text: String| {
            fs::create_dir_all(app.path().join("src")).unwrap();
            fs::write(app.path().join(path), text).unwrap();
        };
        write(
            "Cargo.toml",
            format!("[package]\nname = \"greeting\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\n\n[dependencies]\nscion = {{ package = \"scion-framework\", path = \"{}\" }}\n", crates.join("scion").display()),
        );
        let main = "use scion::prelude::*;\nuse scion_plugin_greeter::GreeterPlugin;\n\nfn main() {\n    scion::run_app(|rt: &mut Runtime| {\n        rt.build(|cx| {\n            \
                    cx.screen(|cx| {\n                match GreeterPlugin::linked() {\n                    Ok(plugin) => {\n                        cx.spawn(async move {\n                        \
                    println!(\"hello: {:?}\", plugin.hello(\"Ada\").await.map(|it| it.greeting));\n                        let mut ticks = plugin.watch();\n                        \
                    println!(\"tick: {:?}\", ticks.next().await.map(|it| it.map(|it| it.count)));\n                        });\n                    }\n                    \
                    Err(failure) => println!(\"{}\", failure.text()),\n                }\n            })\n            .id();\n        });\n    });\n}\n";
        write("src/main.rs", main.replace("plugin.watch()", "plugin.ticks()"));
        // The versions this repository locks, and not whatever is newest.
        fs::copy(crates.join("../Cargo.lock"), app.path().join("Cargo.lock")).unwrap();
        let new = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into())).args(["run", "-q", "-p", "scion-cli", "--bin", "scion", "--", "plugin", "new", "greeter", "--dir"]).arg(app.path()).current_dir(&crates).output().unwrap();
        assert!(new.status.success(), "{}", String::from_utf8_lossy(&new.stderr));

        let linked = find(app.path(), "greeting", Archives::LeftOut).unwrap().compile(CATALYST).unwrap();
        let mut cargo = Command::new("cargo");
        cargo.args([linked.verb(), "--target", CATALYST.triple, "-p", "greeting"]).current_dir(app.path());
        linked.finish(&mut cargo, "greeting");
        let bin = crate::ship::cargo_artifact(&mut cargo, "greeting", None, "the Catalyst build failed").unwrap();
        let said = run_app(&bin, &["hello: ", "tick: "]);
        crate::build_cache::forget_build_files(app.path());
        assert!(said.contains("hello: Ok(\"Hello Ada, from") && said.contains("tick: Some(Ok(1))"), "{said}");
    }

    /// `examples/plugin-probe` on UIKit, as a Mac Catalyst app: with its adapter, with one that lacks a method, and
    /// with none. It opens windows on this Mac, and it is no iPhone.
    #[test]
    #[ignore = "builds an app and opens it on this Mac"]
    fn the_probe_calls_its_swift_adapter_on_uikit() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let build = |linked: &Linked| {
            let mut cargo = Command::new("cargo");
            cargo.args([linked.verb(), "--target", CATALYST.triple, "-p", "plugin-probe"]).current_dir(&root);
            linked.finish(&mut cargo, "plugin-probe");
            let built = crate::ship::cargo_artifact(&mut cargo, "plugin-probe", None, "the Catalyst build failed").unwrap();
            // The next build replaces it.
            let kept = TempDirGuard::new("catalyst_binary").unwrap();
            fs::copy(built, kept.path().join("probe")).unwrap();
            kept
        };
        let mut adapters = find(&root, "plugin-probe", Archives::LeftOut).unwrap();
        assert_eq!((adapters.halves.len(), adapters.notes.len()), (1, 0));

        let whole = build(&adapters.compile(CATALYST).unwrap());
        let said = run_app(&whole.path().join("probe"), &["battery_state: passed", "keep_awake: passed", "watch_power_state: passed event 1"]);
        assert!(said.contains("linked: linked, 0 gaps") && said.contains("keep_awake: passed on=true"), "{said}");
        let line = |what: &str| said.lines().find_map(|line| line.split_once(what)).map(|(_, rest)| rest.to_string()).unwrap_or_default();
        let power = line("battery_state: passed ");
        assert_eq!(line("watch_power_state: passed event 1 "), power, "{said}");
        // Against what the system says, where it has a battery.
        let system = Command::new("pmset").args(["-g", "batt"]).output().unwrap();
        let system = String::from_utf8_lossy(&system.stdout).into_owned();
        println!("{system}");
        if let Some(percent) = system.split('%').next().and_then(|text| text.rsplit(['\t', ' ']).next()?.parse::<f64>().ok()) {
            let level: f64 = power.split("level=").nth(1).and_then(|text| text.split(' ').next()?.parse().ok()).unwrap();
            assert!((level * 100.0 - percent).abs() <= 1.0, "{power} against {system}");
            assert_eq!(power.contains("charging=false"), system.contains("'Battery Power'"), "{power} against {system}");
        }

        let other = TempDirGuard::new("gap_adapter").unwrap();
        for file in &adapters.halves[0].files.swift {
            let text = fs::read_to_string(file).unwrap();
            assert!(text.contains("battery_state call") || file.ends_with("ScionBridge.swift"));
            fs::write(other.path().join(file.file_name().unwrap()), text.replace("battery_state call", "battery_health call")).unwrap();
        }
        adapters.halves[0].files = Sources::find(other.path()).unwrap();
        // A source from elsewhere than its directory is refused.
        adapters.halves[0].dir = other.path().to_path_buf();
        let gap = build(&adapters.compile(CATALYST).unwrap());
        let said = run_app(&gap.path().join("probe"), &["battery_state: ", "keep_awake: passed", "watch_power_state: passed event 1"]);
        assert!(said.contains("battery_state: unsupported (method_missing)") && said.contains("keep_awake: passed on=true"), "{said}");

        let absent = build(&Linked::default());
        let said = run_app(&absent.path().join("probe"), &["linked: "]);
        assert!(said.contains("linked: blocked (adapter_missing)"), "{said}");
    }

    /// `examples/plugin-tour` on UIKit: every plugin whose native half is written, and what it must answer on any Mac.
    /// What depends on this Mac's network, settings or permissions is printed, and is for whoever reads it.
    #[test]
    #[ignore = "builds an app and opens it on this Mac"]
    fn the_tour_of_the_written_plugins_answers_on_uikit() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut adapters = find(&root, "plugin-tour", Archives::LeftOut).unwrap();
        assert_eq!((adapters.halves.len(), adapters.notes.len()), (11, 0));
        let linked = adapters.compile(CATALYST).unwrap();
        assert!(adapters.notes.is_empty(), "{:?}", adapters.notes);
        let mut cargo = Command::new("cargo");
        cargo.args([linked.verb(), "--target", CATALYST.triple, "-p", "plugin-tour"]).current_dir(&root);
        linked.finish(&mut cargo, "plugin-tour");
        let bin = crate::ship::cargo_artifact(&mut cargo, "plugin-tour", None, "the Catalyst build failed").unwrap();
        let expected = [
            "text-to-speech.speak: passed finished=true",
            "text-to-speech.speak (a voice that is not there): failed (no_voice)",
            "text-to-speech.watch_speech: passed started",
            "text-to-speech.watch_speech: passed finished",
            "text-to-speech.stop: passed",
            "text-to-speech.speak (stopped): passed finished=false",
            "text-to-speech.watch_speech: passed stopped",
            "vision-ocr.recognize_text: passed 3 lines: Corner Bakery | Bread 4.50 | TOTAL 42.00",
            "vision-ocr.recognize_text (no file): failed (no_file)",
            "pdf-kit.page_count: passed 2",
            "pdf-kit.page_text: passed Second page",
            "pdf-kit.render_page: passed 306 x 396, png=true",
            // The picture is read by another plugin: a page can have the right size and be empty.
            "pdf-kit.render_page (what is on it): passed Scion manual",
            "pdf-kit.watch_document: passed page 1 of 2",
            "pdf-kit.page_text (page 9): failed (no_page)",
            "image-editor.crop: passed 300 x 200",
            "image-editor.crop (outside): failed (outside)",
            "image-editor.resize: passed 320 x 200",
            "image-editor.rotate: passed 200 x 320",
            "image-editor.apply_filter sepia: passed 320 x 200",
            "image-editor.apply_filter vintage: unsupported (no_filter)",
            "apple-mapkit.watch_map: passed paris",
            "apple-mapkit.search: ",
            "apple-mapkit.directions: ",
            "apple-fm.availability: ",
            "apple-fm.respond: ",
            "app-tracking.tracking_access: passed",
            "app-tracking.advertising_id: passed",
            "contacts.contacts_access: passed",
            "contacts.search_contacts: ",
            "calendar.calendar_access: passed",
            "calendar.list_events: ",
            "rating-prompt.open_store_page (no number): failed (app_id)",
            // The Keychain answers a signed app and refuses another.
            "secure-storage.get (from the last start): ",
        ];
        let said = run_app(&bin, &expected);
        // Two of these calls read the address book and the calendar of whatever machine runs the test, and this suite is
        // part of the gate (`--lib xcode::adapters -- --ignored`), whose logs are kept as evidence. The expected lines
        // above are bare prefixes, so the test passed either way: on this machine both answered
        // `blocked (permission): not_asked`, and every contact and event anywhere in the evidence is planted
        // (`"Scion" "Probe"`, `+1 555 0100`, `Scion probe`) from the emulator and the fake device. But on a machine
        // where the permission had been granted, the same passing run would have printed somebody's real contacts and
        // appointments into a kept log and said nothing about it. So refuse the payload instead of accepting it, and do
        // not quote the output when refusing, because the refusal message would publish what it is refusing.
        for call in ["contacts.search_contacts", "calendar.list_events"] {
            let answer = said.lines().find_map(|line| line.strip_prefix(call)?.strip_prefix(':'));
            if let Some(answer) = answer {
                let named = [" blocked (", " failed (", " unsupported ("].iter().any(|state| answer.starts_with(state));
                assert!(named, "{call} answered with data from this machine, not one of the named states. \
                    Its answer is deliberately not printed here: it is the address book or the calendar of whoever is \
                    logged in. Revoke that permission for the test app and run it again.");
            }
        }
        let missing: Vec<&str> = expected.into_iter().filter(|line| !said.contains(line)).collect();
        assert!(missing.is_empty(), "{missing:#?} is not in\n{said}");
    }

    #[test]
    fn a_plugin_that_brings_nothing_is_named() {
        let nothing = App::new(PAY, "native = [\"ios\"]");
        for archives in BOTH {
            let said = nothing.find(archives).unwrap().notes;
            assert!(said.len() == 1 && said[0].contains("scion-plugin-pay: it has no iOS adapter"), "{said:?}");
        }
        // The archive is the adapter, and only Xcode links it.
        let pinned = format!("native = [\"ios\"]\n[ios]\nxcframework_url = \"https://pay.dev/Pay.zip\"\nxcframework_sha256 = \"{}\"", "a".repeat(64));
        let pinned = App::new(PAY, &pinned);
        pinned.write("plugins/pay/native/ios/PayPlugin.swift", "");
        assert!(pinned.find(Archives::LeftOut).unwrap().notes[0].contains("its pinned .xcframework is not in this build"));
        for archives in BOTH {
            assert!(pinned.find(archives).unwrap().halves.is_empty());
        }
        assert_eq!(pinned.find(Archives::Linked).unwrap().notes, Vec::<String>::new());
    }

    #[test]
    fn what_is_no_adapter_is_left_alone() {
        let none = App::new(PAY, "native = [\"android\"]");
        // The hosts bring this one.
        let built_in = App::new(BUILT_IN, "native = [\"ios\", \"android\"]");
        // An app extension is a target of its own, and other code refuses or builds it.
        let extension = App::new(PAY, "native = [\"ios\"]");
        extension.write("plugins/pay/native/ios/extensions/notify/NotificationService.swift", "");
        for app in [none, built_in, extension] {
            let found = app.find(Archives::LeftOut).unwrap();
            assert!(found.halves.is_empty() && found.notes.is_empty(), "{found:?}");
        }
    }

    /// Nobody would hear of it before a phone does.
    #[test]
    fn what_no_build_would_take_is_refused_by_name() {
        let silent = App::new(PAY, "native = [\"android\"]");
        silent.write("plugins/pay/native/ios/PayPlugin.swift", SWIFT);
        let error = silent.find(Archives::Linked).unwrap_err();
        assert!(error.contains(PAY) && error.contains("PayPlugin.swift") && error.contains("native"), "{error}");
        for file in ["Blur.metal", "fast.s", "Pay.xib", "deep/Pay.cxx"] {
            let app = App::new(PAY, "native = [\"ios\"]");
            app.write("plugins/pay/native/ios/PayPlugin.swift", SWIFT);
            app.write(&format!("plugins/pay/native/ios/{file}"), "");
            let error = app.find(Archives::Linked).unwrap_err();
            assert!(error.contains(file) && error.contains("would be left out"), "{error}");
        }
    }
}
