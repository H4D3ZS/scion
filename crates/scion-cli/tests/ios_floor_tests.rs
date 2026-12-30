//! There is one oldest iOS version, `store_audit::MIN_IOS_VERSION`. What a build targets, what its
//! `Info.plist` says and what the audit accepts once were 16.0, 15.0 and 13.0.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use scion_cli::ios_deploy::prepare_phonycode_env;
use scion_cli::ship::{ShipOptions, ShipPlatform, run_preflight};
use scion_cli::store_audit::{MIN_IOS_VERSION, audit_info_plist};

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn shell_plist() -> String {
    fs::read_to_string(crate_dir().join("../../templates/ios-shell.app/Info.plist")).unwrap()
}

fn minimum_os(plist: &str) -> String {
    let info = plist::Value::from_reader_xml(plist.as_bytes()).unwrap();
    info.as_dictionary().unwrap()["MinimumOSVersion"].as_string().unwrap().to_string()
}

#[test]
fn the_shell_template_asks_for_the_floor() {
    assert_eq!(minimum_os(&shell_plist()), MIN_IOS_VERSION, "templates/ios-shell.app/Info.plist");
}

#[test]
fn the_audit_accepts_the_floor_and_nothing_older() {
    let problems = |version: &str| {
        let asks = format!("<string>{version}</string>");
        let plist = shell_plist().replace(&format!("<string>{MIN_IOS_VERSION}</string>"), &asks);
        assert_eq!(minimum_os(&plist), version);
        audit_info_plist(&plist).errors.into_iter().filter(|e| e.contains("MinimumOSVersion")).count()
    };
    let major: u32 = MIN_IOS_VERSION.split('.').next().unwrap().parse().unwrap();
    assert_eq!(problems(MIN_IOS_VERSION), 0);
    assert_eq!(problems(&format!("{}.9", major - 1)), 1);
}

#[test]
fn a_device_build_targets_the_floor() {
    let name = "IPHONEOS_DEPLOYMENT_TARGET";
    assert!(std::env::var_os(name).is_none(), "unset {name} to run this test");
    let target = |min_ios| {
        prepare_phonycode_env(false, min_ios).map(|env| env.into_iter().find(|(key, _)| key == name).unwrap().1)
    };
    // Elsewhere a build needs an imported iPhoneOS.sdk; the version is chosen by the same function.
    if cfg!(target_os = "macos") && std::env::var_os("SCION_IOS_PHONYCODE").is_none() {
        assert_eq!(target(None).as_deref(), Ok(MIN_IOS_VERSION));
        assert_eq!(target(Some("18.0")).as_deref(), Ok("18.0"));
    }
    assert!(target(Some("13.0")).unwrap_err().contains(MIN_IOS_VERSION));
}

#[test]
fn a_shipped_plist_passes_the_audit() {
    let mut opts = ShipOptions::new(ShipPlatform::Ios, "hello-lippie", crate_dir().join("../.."));
    (opts.dry_run, opts.ad_hoc, opts.static_check_only) = (true, true, true);
    let report = run_preflight(&opts).unwrap();
    assert!(report.doctor.iter().any(|check| check.name == "store:ios-info-plist" && check.ok));
}

/// Keeps a second number from being written down next to the first.
#[test]
fn no_other_source_line_states_a_floor() {
    fn visit(dir: &Path, found: &mut Vec<String>) {
        for path in fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().path()) {
            if path.is_dir() {
                visit(&path, found);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                let source = fs::read_to_string(&path).unwrap();
                for (index, line) in source.lines().enumerate().filter(|(_, line)| states_a_floor(line)) {
                    found.push(format!("{}:{}: {}", path.display(), index + 1, line.trim()));
                }
            }
        }
    }
    fn states_a_floor(line: &str) -> bool {
        let names_it = ["MIN_IOS_VERSION: &str", "DEPLOYMENT_TARGET", "resolve_deployment_target(", "--minimum-deployment-target"];
        let version = line.split('"').skip(1).step_by(2).any(|text| {
            text.split_once('.').is_some_and(|(major, minor)| major.parse::<u32>().is_ok() && minor.parse::<u32>().is_ok())
        });
        !line.trim_start().starts_with("//") && version && names_it.iter().any(|name| line.contains(name))
    }
    assert!(states_a_floor("let deployment = resolve_deployment_target(\"16.0\", min_ios);"));
    let mut found = Vec::new();
    visit(&crate_dir().join("src"), &mut found);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(found[0].contains("store_audit.rs"), "{found:#?}");
}

// ---- Methods that an older system does not have ----

/// A debug build ends in a panic when a class of ours implements a method of a protocol that the system does not know
/// (`objc2` looks each one up when the class is made). That stopped every native bar on iOS 15 to 17, and no such system is
/// here to show it. Apple's headers say since when each method exists.
#[test]
fn every_protocol_method_the_host_implements_is_as_old_as_the_oldest_ios() {
    let sdk = Command::new("xcrun").args(["--sdk", "iphoneos", "--show-sdk-path"]).output();
    let Some(sdk) = sdk.ok().filter(|out| out.status.success()).map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string()) else {
        assert!(std::env::var_os("SCION_REQUIRE_IOS").is_none(), "SCION_REQUIRE_IOS is set, and there is no iOS SDK");
        eprintln!("not executed: no iOS SDK on this machine");
        return;
    };
    let floor = version(MIN_IOS_VERSION);
    let mut headers = String::new();
    for framework in ["UIKit", "Foundation", "UserNotifications", "CoreLocation", "WebKit", "AVFoundation", "PhotosUI"] {
        let dir = Path::new(&sdk).join(format!("System/Library/Frameworks/{framework}.framework/Headers"));
        for header in fs::read_dir(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())).flatten() {
            headers.push_str(&without_comments(&fs::read_to_string(header.path()).unwrap_or_default()));
        }
    }

    let (mut read, mut wrong) = (0, Vec::new());
    for (file, source) in sources("crates/scion-ios/src") {
        for (protocol, class, body) in implemented(&source) {
            let Some(declared) = declaration(&headers, protocol) else {
                wrong.push(format!("{file}: {class}: no header declares `{protocol}`"));
                continue;
            };
            for selector in selectors(body) {
                read += 1;
                match since(declared, &selector) {
                    None => wrong.push(format!("{file}: {class}: `{protocol}` has no `{selector}`")),
                    Some(since) if since > floor && !made_only_on_newer_systems(class) => {
                        wrong.push(format!("{file}: {class}: `{selector}` came with iOS {}.{}, and we run from {MIN_IOS_VERSION}", since.0, since.1));
                    }
                    Some(_) => {}
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(read >= 40, "only {read} methods were found: does this still read the sources?");
}

/// Classes that are only made where the methods exist, each with the test in the code that sees to it.
fn made_only_on_newer_systems(class: &str) -> bool {
    let guarded = [("ScionTabsTarget", "crates/scion-ios/src/mounter/native.rs", "if searches && TabChrome::is_available(mtm)")];
    guarded.iter().any(|(known, file, guard)| {
        let source = fs::read_to_string(crate_dir().join("../..").join(file)).unwrap();
        let made = source.matches(&format!("{known}::new(")).count();
        *known == class && made == 1 && source.find(guard).is_some_and(|at| source[at..at + 400].contains(&format!("{known}::new(")))
    })
}

fn version(text: &str) -> (u32, u32) {
    let mut parts = text.split(['.', '_']).map(|part| part.parse().unwrap_or(0));
    (parts.next().unwrap_or(0), parts.next().unwrap_or(0))
}

fn without_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("/*") {
        out.push_str(&rest[..at]);
        rest = rest[at..].find("*/").map_or("", |end| &rest[at + end + 2..]);
    }
    out.push_str(rest);
    out.lines().map(|line| line.split("//").next().unwrap_or_default()).collect::<Vec<_>>().join("\n")
}

/// The Rust sources under `dir`, by their names.
fn sources(dir: &str) -> Vec<(String, String)> {
    let root = crate_dir().join("../..");
    let mut found = Vec::new();
    let mut open = vec![root.join(dir)];
    while let Some(dir) = open.pop() {
        for entry in fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                open.push(path);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                let name = path.strip_prefix(&root).unwrap().display().to_string();
                found.push((name, fs::read_to_string(&path).unwrap()));
            }
        }
    }
    found
}

/// Each `unsafe impl Protocol for Class { .. }` in `source`, with what is between its braces.
fn implemented(source: &str) -> Vec<(&str, &str, &str)> {
    let mut found = Vec::new();
    for (at, head) in source.match_indices("unsafe impl ") {
        let rest = &source[at + head.len()..];
        let Some((names, body)) = rest.split_once('{') else { continue };
        let Some((protocol, class)) = names.split_once(" for ") else { continue };
        let (protocol, class) = (protocol.trim(), class.trim());
        // Not of UIKit, and without a method: every class has the first, and the others are Rust's own.
        if ["NSObjectProtocol", "Send", "Sync", "Encode", "RefEncode"].contains(&protocol) || class.contains(['<', '\n']) {
            continue;
        }
        found.push((protocol, class, &body[..closing(body)]));
    }
    found
}

/// Where the brace that was open before `text` is closed.
fn closing(text: &str) -> usize {
    let mut depth = 1;
    for (at, c) in text.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return at;
        }
    }
    text.len()
}

fn selectors(body: &str) -> Vec<String> {
    let marks = ["#[unsafe(method(", "#[unsafe(method_id("];
    let starts = marks.iter().flat_map(|mark| body.match_indices(mark).map(|(at, mark)| at + mark.len()));
    starts.filter_map(|at| Some(body[at..].split_once(')')?.0.split_whitespace().collect())).collect()
}

/// `@protocol name .. @end` in `headers`, and not a mere mention of it.
fn declaration<'a>(headers: &'a str, name: &str) -> Option<&'a str> {
    headers.match_indices("@protocol ").find_map(|(at, head)| {
        let rest = headers[at + head.len()..].strip_prefix(name)?;
        let starts = rest.trim_start().starts_with(['<', '\n', '-', '@']) || rest.starts_with('\n');
        starts.then(|| rest.split("@end").next().unwrap_or_default())
    })
}

/// The iOS in which the method `selector` of a protocol came, or `(0, 0)` where its declaration does not say.
fn since(protocol: &str, selector: &str) -> Option<(u32, u32)> {
    protocol.split(';').find_map(|declared| {
        // What the method needs may stand before it or after it.
        let method = declared.find("- (").or_else(|| declared.find("-(")).map(|at| spelled(&declared[at..]));
        let found = method.is_some_and(|method| method == selector) || accessors(declared).iter().any(|one| one == selector);
        found.then(|| {
            let said = ["ios(", "AVAILABLE_IOS("].iter().find_map(|mark| declared.split_once(mark));
            said.map_or((0, 0), |(_, version_on)| version(version_on.split([',', ')']).next().unwrap_or_default().trim()))
        })
    })
}

/// The selectors a `@property` stands for: the one that reads it and the one that writes it.
fn accessors(declared: &str) -> Vec<String> {
    let Some((_, property)) = declared.split_once("@property") else { return Vec::new() };
    let property = property.trim_start();
    let (options, rest) = property.strip_prefix('(').and_then(|rest| rest.split_once(')')).unwrap_or(("", property));
    // What follows the name is about the systems that have it.
    let words = rest.split_whitespace().take_while(|word| !["API_", "NS_", "UIKIT_"].iter().any(|mark| word.starts_with(mark)));
    let Some(name) = words.last().map(|name| name.trim_start_matches('*')) else { return Vec::new() };
    let (first, others) = name.split_at(name.chars().next().map_or(0, char::len_utf8));
    let reads = options.split(',').find_map(|option| option.trim().strip_prefix("getter=")).unwrap_or(name);
    vec![reads.to_string(), format!("set{}{others}:", first.to_uppercase())]
}

/// The selector of an Objective-C declaration: what is outside its parentheses and ends in a colon, or else its one name.
fn spelled(declared: &str) -> String {
    let (mut depth, mut outside) = (0, String::new());
    for c in declared.trim_start_matches('-').chars() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                outside.push(' ');
            }
            _ if depth == 0 => outside.push(c),
            _ => {}
        }
    }
    let outside = outside.replace(':', ": ");
    let parts: String = outside.split_whitespace().filter(|word| word.ends_with(':')).collect();
    if parts.is_empty() { outside.split_whitespace().next().unwrap_or_default().to_string() } else { parts }
}

/// The reader of the headers, on what they look like.
#[test]
fn an_objective_c_declaration_gives_its_selector_and_its_age() {
    let protocol = "
        - (BOOL)tabs:(UITabs *)tabs shouldSelect:(UITab *)tab NS_SWIFT_NAME(tabs(_:shouldSelect:)) API_AVAILABLE(ios(18.0), tvos(18.0));
        - (void)scrolled:(UIView *)view;
        @property (nullable, nonatomic, strong) UIWindow *window API_AVAILABLE(ios(5.0));
        @property (nonatomic, getter=isOpen) BOOL open;
        - (nullable UIView *)viewThatZooms API_DEPRECATED(\"Use another\", ios(9.3, 14.0));";
    assert_eq!(since(protocol, "tabs:shouldSelect:"), Some((18, 0)));
    assert_eq!(since(protocol, "scrolled:"), Some((0, 0)));
    assert_eq!(since(protocol, "viewThatZooms"), Some((9, 3)));
    assert_eq!((since(protocol, "window"), since(protocol, "setWindow:")), (Some((5, 0)), Some((5, 0))));
    assert_eq!((since(protocol, "isOpen"), since(protocol, "open")), (Some((0, 0)), None));
    assert_eq!(since(protocol, "tabs:"), None);
    assert_eq!(selectors("#[unsafe(method_id(menu:at:))] fn a() {} #[unsafe(method(gone))]"), ["gone", "menu:at:"]);
}
