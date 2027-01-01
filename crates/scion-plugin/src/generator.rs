//! Deterministic generator turning a catalog entry into the sources of a `scion-plugin-<slug>`
//! crate. The same entry and [`ScionSource`] always produce byte-identical files.

use std::collections::BTreeMap;
use std::fmt::Write;
use std::io;
use std::path::Path;

use scion_core::secrets::names_a_secret;
use scion_platform::http::HttpMethod;
use scion_platform::plugin_bridge::{DEADLINE_MS, Flow, native_name};

use crate::catalog::{
    AuthSpec, Encoding, FieldKind, Operation, OperationKind, PlistEntry, PlistValue, Signature, TypedField,
};
use crate::{PluginEntry, PluginTier};

const TIER_A: &str = include_str!("templates/tier_a.rs.tmpl");
const TIER_BC: &str = include_str!("templates/tier_bc.rs.tmpl");
const BRIDGE: &str = include_str!("templates/bridge.rs.tmpl");
const IOS_ADAPTER: &str = include_str!("templates/ios_adapter.swift.tmpl");
const IOS_BRIDGE: &str = include_str!("templates/ios_bridge.swift.tmpl");
const ANDROID_ADAPTER: &str = include_str!("templates/android_adapter.java.tmpl");
const ANDROID_ADAPTER_KOTLIN: &str = include_str!("templates/android_adapter.kt.tmpl");

/// The halves that are written: slug, Swift, Java. The generated crate has them as sources in `native/`, so an
/// app that adds the plugin has a plugin that works.
///
/// The `.tmpl` extension keeps them clear of `scion check`'s ban on native code, which this crate is not exempt from.
const WRITTEN: [(&str, Option<&str>, Option<&str>); 14] = [
    ("device-power", Some(include_str!("adapters/DevicePowerPlugin.swift.tmpl")), Some(include_str!("adapters/DevicePowerPlugin.java.tmpl"))),
    ("text-to-speech", Some(include_str!("adapters/TextToSpeechPlugin.swift.tmpl")), Some(include_str!("adapters/TextToSpeechPlugin.java.tmpl"))),
    ("vision-ocr", Some(include_str!("adapters/VisionOcrPlugin.swift.tmpl")), None),
    ("apple-mapkit", Some(include_str!("adapters/AppleMapkitPlugin.swift.tmpl")), None),
    ("pdf-kit", Some(include_str!("adapters/PdfKitPlugin.swift.tmpl")), Some(include_str!("adapters/PdfKitPlugin.java.tmpl"))),
    ("image-editor", Some(include_str!("adapters/ImageEditorPlugin.swift.tmpl")), Some(include_str!("adapters/ImageEditorPlugin.java.tmpl"))),
    ("apple-fm", Some(include_str!("adapters/AppleFmPlugin.swift.tmpl")), None),
    ("app-tracking", Some(include_str!("adapters/AppTrackingPlugin.swift.tmpl")), None),
    ("contacts", Some(include_str!("adapters/ContactsPlugin.swift.tmpl")), Some(include_str!("adapters/ContactsPlugin.java.tmpl"))),
    ("calendar", Some(include_str!("adapters/CalendarPlugin.swift.tmpl")), Some(include_str!("adapters/CalendarPlugin.java.tmpl"))),
    ("passkeys", Some(include_str!("adapters/PasskeysPlugin.swift.tmpl")), Some(include_str!("adapters/PasskeysPlugin.java.tmpl"))),
    ("rating-prompt", Some(include_str!("adapters/RatingPromptPlugin.swift.tmpl")), Some(include_str!("adapters/RatingPromptPlugin.java.tmpl"))),
    ("live-activities", Some(include_str!("adapters/LiveActivitiesPlugin.swift.tmpl")), None),
    ("home-widgets", Some(include_str!("adapters/HomeWidgetsPlugin.swift.tmpl")), None),
];

/// Secret value held by a generated Tier A `MockPlugin`.
const MOCK_SECRET: &str = "mock";

/// The language of a generated Android adapter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AndroidLanguage {
    /// What an Android build of Scion compiles: it has `javac` and `d8`.
    #[default]
    Java,
    /// For a plugin whose adapter somebody builds elsewhere. No Scion build has a Kotlin compiler.
    Kotlin,
}

/// Generated file contents, keyed by `/`-separated path relative to the crate root.
pub type GeneratedFiles = BTreeMap<String, String>;

/// Where a generated crate's Scion dependencies come from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScionSource {
    /// Directory holding `scion-core`, `scion-platform` and `scion-plugin`, absolute or relative
    /// to the generated crate.
    Path(String),
    /// Cargo dependency keys shared by every Scion crate, such as `version = "0.1"` or
    /// `git = "https://...", rev = "..."`.
    Spec(String),
}

impl ScionSource {
    fn dependency(&self, name: &str, extra: &str) -> String {
        match self {
            Self::Path(dir) => {
                let path = quote(&format!("{}/{name}", dir.trim_end_matches('/')));
                format!("{name} = {{ path = {path}{extra} }}\n")
            }
            Self::Spec(spec) => format!("{name} = {{ {spec}{extra} }}\n"),
        }
    }
}

/// Generates the complete source of `entry`'s crate, with an Android adapter in Java.
pub fn generate(entry: &PluginEntry, source: &ScionSource) -> GeneratedFiles {
    generate_in(entry, source, AndroidLanguage::Java)
}

/// [`generate`] with the Android adapter in `language`. One that is written stays in the language it is in.
pub fn generate_in(entry: &PluginEntry, source: &ScionSource, language: AndroidLanguage) -> GeneratedFiles {
    let mut files = GeneratedFiles::new();
    files.insert("Cargo.toml".into(), cargo_toml(entry, source));
    files.insert("scion-plugin.toml".into(), plugin_manifest(entry));
    files.insert("src/lib.rs".into(), lib_rs(entry, language));
    files.insert("tests/roundtrip.rs".into(), roundtrip_rs(entry));
    files.insert(
        // With the plugin's name in it: two of one app would write to the same file.
        format!("examples/{}_quickstart.rs", ident(&entry.slug)),
        format!(
            "//! Quickstart for `{}`.\n\n#![forbid(unsafe_code)]\n#![allow(dead_code)]\n\n{}\nfn main() {{}}\n",
            entry.crate_name(),
            entry.quickstart_snippet
        ),
    );
    // A vendor's SDK knows nothing of Scion, so Tier C needs an adapter as much as Tier B does.
    if entry.tier != PluginTier::TierA {
        if entry.platforms.ios {
            let adapter = written_ios(entry).map_or_else(|| ios_adapter(entry), str::to_string);
            files.insert(ios_adapter_path(entry), adapter);
            files.insert(ios_bridge_path(entry), ios_bridge(entry));
        }
        if entry.platforms.android {
            let written = written_android(entry).map(str::to_string);
            let adapter = written.unwrap_or_else(|| android_adapter(entry, language));
            files.insert(android_adapter_path(entry, language), adapter);
        }
    }
    files
}

/// Writes `files` under `dir`, creating directories as needed.
pub fn write_files(dir: &Path, files: &GeneratedFiles) -> io::Result<()> {
    for (relative, contents) in files {
        let path = dir.join(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, contents)?;
    }
    Ok(())
}

/// Renders the `scion-plugin.toml` manifest for `entry`.
pub fn plugin_manifest(entry: &PluginEntry) -> String {
    let mut out = format!(
        "# {} — generated by `scion plugin add {}`.\n\n[plugin]\nname = {}\nversion = \"0.1.0\"\n",
        entry.name,
        entry.slug,
        quote(&entry.crate_name()),
    );
    // The phones this plugin has a native half for. `scion check` lets Swift, Kotlin and Java into
    // `native/ios/` and `native/android/` of the crate for these, and for nothing else (SCION005).
    if entry.tier != PluginTier::TierA {
        let phones: Vec<String> = [(entry.platforms.ios, "ios"), (entry.platforms.android, "android")]
            .into_iter()
            .filter(|(has, _)| *has)
            .map(|(_, name)| name.to_string())
            .collect();
        let _ = writeln!(out, "native = {}", string_array(&phones));
    }
    if entry.platforms.ios {
        let _ = write!(
            out,
            "\n[ios]\nframeworks = {}\n",
            string_array(&entry.ios_frameworks)
        );
        if entry.tier == PluginTier::TierC {
            out.push_str(
                "# Host the vendor SDK over https and pin its SHA-256 digest, then uncomment:\n\
                 # xcframework_url = \"https://\"\n\
                 # xcframework_sha256 = \"\"\n",
            );
        }
        out.push_str(&plist_table("ios.info_plist", &entry.ios_plist_keys));
        out.push_str(&plist_table("ios.entitlements", &entry.ios_entitlements));
    }
    if entry.platforms.android {
        let _ = write!(
            out,
            "\n[android]\npermissions = {}\nmaven = {}\n",
            string_array(&entry.android_permissions),
            string_array(&entry.android_maven_deps)
        );
        if let Some(sdk) = entry.android_min_sdk {
            let _ = writeln!(out, "min_sdk = {sdk}");
        }
        if !entry.android_components.is_empty() {
            let components = string_array(&entry.android_components);
            let _ = writeln!(out, "activities = {components}");
        }
        if entry.tier == PluginTier::TierC {
            out.push_str(
                "# Host the vendor SDK over https and pin its SHA-256 digest, then uncomment:\n\
                 # aar_url = \"https://\"\n\
                 # aar_sha256 = \"\"\n",
            );
        }
    }
    out
}

/// Renders a TOML table of property-list entries, or nothing when there are none.
pub fn plist_table(header: &str, entries: &[PlistEntry]) -> String {
    let mut out = String::new();
    if entries.is_empty() {
        return out;
    }
    let _ = write!(out, "\n[{header}]\n");
    for entry in entries {
        let value = match &entry.value {
            PlistValue::Bool(value) => value.to_string(),
            PlistValue::Text(value) => quote(value),
            PlistValue::List(items) => string_array(items),
        };
        let _ = writeln!(out, "{} = {value}", quote(&entry.key));
    }
    out
}

/// Renders `items` as a single-line TOML (and Rust) string array.
pub fn string_array(items: &[String]) -> String {
    let quoted: Vec<String> = items.iter().map(|item| quote(item)).collect();
    format!("[{}]", quoted.join(", "))
}

/// Renders `text` as a quoted string literal valid in both TOML and Rust.
fn quote(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

fn render(template: &str, values: &[(&str, &str)]) -> String {
    let mut out = template.to_string();
    for (name, value) in values {
        out = out.replace(&format!("{{{{{name}}}}}"), value);
    }
    out
}

fn ident(slug: &str) -> String {
    slug.replace('-', "_")
}

/// `watch_power_state` as `WatchPowerState`.
fn pascal(name: &str) -> String {
    native_name(&name.replace('_', "-"))
}

/// Name of the generated plugin's main type.
pub fn type_name(entry: &PluginEntry) -> String {
    let suffix = match entry.tier {
        PluginTier::TierA => "Client",
        PluginTier::TierB | PluginTier::TierC => "Plugin",
    };
    native_name(&entry.slug) + suffix
}

/// `true` when the plugin keeps an offline SQLite event queue.
fn uses_queue(entry: &PluginEntry) -> bool {
    entry.operations.iter().any(is_queued)
}

fn is_queued(operation: &Operation) -> bool {
    matches!(operation.kind, OperationKind::Http { queued: true, .. })
}

/// `true` when the crate needs `scion-core` and `scion-platform` directly.
fn uses_platform(entry: &PluginEntry) -> bool {
    entry.tier == PluginTier::TierA || !entry.env_secrets.is_empty()
}

fn cargo_toml(entry: &PluginEntry, source: &ScionSource) -> String {
    let mut out = format!(
        "[package]\nname = {}\nversion = \"0.1.0\"\nedition = \"2024\"\npublish = false\ndescription = {}\n\n[dependencies]\n",
        quote(&entry.crate_name()),
        quote(&entry.summary),
    );
    if uses_platform(entry) {
        out.push_str(&source.dependency("scion-core", ""));
        out.push_str(&source.dependency("scion-platform", ""));
    }
    let features = if uses_queue(entry) {
        ", features = [\"sqlite\"]"
    } else {
        ""
    };
    out.push_str(&source.dependency("scion-plugin", features));
    out.push_str("serde_json = \"1.0\"\n");
    out
}

fn lib_rs(entry: &PluginEntry, language: AndroidLanguage) -> String {
    match entry.tier {
        PluginTier::TierA => tier_a_rs(entry),
        PluginTier::TierB | PluginTier::TierC if entry.is_typed() => bridge_rs(entry, language),
        PluginTier::TierB | PluginTier::TierC => tier_bc_rs(entry, language),
    }
}

// ---------------------------------------------------------------------------
// Tier A
// ---------------------------------------------------------------------------

fn tier_a_rs(entry: &PluginEntry) -> String {
    let mut auth = String::new();
    for rule in &entry.auth {
        let (variant, name, template) = match rule {
            AuthSpec::Header { name, template } => ("Header", Some(name), template),
            AuthSpec::Query { name, template } => ("Query", Some(name), template),
            AuthSpec::Body { name, template } => ("Body", Some(name), template),
            AuthSpec::Basic { template } => ("Basic", None, template),
        };
        let name = name.map_or(String::new(), |n| format!("name: {}, ", quote(n)));
        let _ = write!(
            auth,
            "\n    AuthRule::{variant} {{ {name}template: {} }},",
            quote(template)
        );
    }
    if !auth.is_empty() {
        auth.push('\n');
    }

    let secrets: Vec<String> = entry
        .env_secrets
        .iter()
        .map(|key| format!("({}, credentials.{})", quote(key), key.to_lowercase()))
        .collect();
    let mut mock_credentials = String::new();
    for key in &entry.env_secrets {
        let _ = writeln!(
            mock_credentials,
            "            {}: Redacted::new(\"{MOCK_SECRET}\".into()),",
            key.to_lowercase()
        );
    }

    let auth_query: Vec<String> = entry
        .auth
        .iter()
        .filter_map(|rule| match rule {
            AuthSpec::Query { name, template } => Some(format!("{name}={}", mocked(template))),
            _ => None,
        })
        .collect();
    let mock_url = if auth_query.is_empty() {
        "        format!(\"https://mock.invalid{path}\")\n".to_string()
    } else {
        format!(
            "        let separator = if path.contains('?') {{ '&' }} else {{ '?' }};\n        format!(\"https://mock.invalid{{path}}{{separator}}{}\")\n",
            auth_query.join("&")
        )
    };

    let mut operations: String = entry.operations.iter().map(http_method).collect();
    if uses_queue(entry) {
        operations.push_str(
            "\n    /// Opens this plugin's offline event queue. A sign-out deletes the events that wait in it.\n    /// To keep them open it with `OfflineQueue::open(SLUG)`, and to send them call [`flush`](Self::flush) before.\n    pub fn open_queue() -> Result<OfflineQueue, PluginError> {\n        OfflineQueue::open_for_a_person(SLUG)\n    }\n\
             \n    /// Sends up to `limit` queued events, oldest first.\n    pub fn flush(&self, queue: &OfflineQueue, limit: usize) -> Result<FlushReport, PluginError> {\n        self.rest.flush(queue, limit)\n    }\n",
        );
    }
    render(
        TIER_A,
        &[
            ("SUMMARY", &entry.summary),
            ("SLUG", &entry.slug),
            ("NAME", &entry.name),
            ("TYPE", &type_name(entry)),
            ("BASE_URL", &entry.base_url),
            (
                "BASE_URL_NOTE",
                if entry.base_url.is_empty() {
                    "; empty because it is per-tenant, so call `with_base_url`"
                } else {
                    ""
                },
            ),
            (
                "QUEUE_USES",
                if uses_queue(entry) {
                    "pub use scion_plugin::{Delivery, FlushReport, OfflineQueue};\n"
                } else {
                    ""
                },
            ),
            (
                "QUEUE_AT_SIGN_OUT",
                &if uses_queue(entry) {
                    let events = quote(&format!("the events of {} that wait", entry.name));
                    format!("        // A sign-out deletes them, also when nobody has opened the queue since the app was started.\n        OfflineQueue::clear_at_sign_out(SLUG, {events});\n")
                } else {
                    String::new()
                },
            ),
            ("AUTH", &auth),
            ("CREDENTIALS", &credentials(entry)),
            ("SECRETS", &secrets.join(", ")),
            ("MOCK_CREDENTIALS", &mock_credentials),
            ("MOCK_URL", &mock_url),
            ("OPERATIONS", &operations),
        ],
    )
}

/// Replaces every `{SECRET}` in `template` with the generated mock's secret value.
fn mocked(template: &str) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some((before, after)) = rest.split_once('{') {
        let Some((_, tail)) = after.split_once('}') else {
            break;
        };
        out.push_str(before);
        out.push_str(MOCK_SECRET);
        rest = tail;
    }
    out + rest
}

/// The `{name}` arguments of a path template; uppercase `{NAME}` placeholders are secrets.
fn path_params(path: &str) -> Vec<&str> {
    path.split('{')
        .skip(1)
        .filter_map(|part| part.split('}').next())
        .filter(|name| name.starts_with(|c: char| c.is_ascii_lowercase()))
        .collect()
}

/// Renders the Rust expression for a path: a literal, or a `format!` of encoded arguments.
fn path_expression(path: &str) -> String {
    let params = path_params(path);
    if params.is_empty() {
        return quote(path);
    }
    let mut template = path.replace('{', "{{").replace('}', "}}");
    let mut arguments = String::new();
    for name in params {
        template = template.replacen(&format!("{{{{{name}}}}}"), "{}", 1);
        let _ = write!(arguments, ", rest::path_param(\"{name}\", {name})?");
    }
    format!("&format!({}{arguments})", quote(&template))
}

fn http_method(operation: &Operation) -> String {
    let OperationKind::Http {
        method,
        path,
        encoding,
        full,
        queued,
    } = &operation.kind
    else {
        return String::new();
    };
    let name = &operation.name;
    let mut params: String = path_params(path)
        .iter()
        .map(|param| format!(", {param}: &str"))
        .collect();
    let path_params = params.clone();
    let path_expr = path_expression(path);
    let variant = format!("http::HttpMethod::{method:?}");
    let has_query = takes_query(*method, *encoding);
    let has_body = takes_body(*method);
    if has_query {
        params.push_str(", query: &[(&str, &str)]");
    }
    let query = if has_query { "query" } else { "&[]" };

    let (body_param, body) = match encoding {
        Encoding::Raw => (
            ", headers: &[(&str, &str)], body: Vec<u8>",
            "Body::Bytes(&body)",
        ),
        _ if !has_body => ("", "Body::Empty"),
        Encoding::Form => (", fields: &[(&str, &str)]", "Body::Form(fields)"),
        Encoding::Text => (", body: &str", "Body::Text(body)"),
        Encoding::Json => (", body: &Value", "Body::Json(body)"),
    };
    if *full {
        let headers = if *encoding == Encoding::Raw {
            "headers"
        } else {
            "&[]"
        };
        return format!(
            "\n    /// `{} {path}`, returning the whole response whatever its status.\n    pub fn {name}(&self{params}{body_param}) -> Result<http::HttpResponse, PluginError> {{\n        self.rest.send({variant}, {path_expr}, {query}, {headers}, {body})\n    }}\n",
            method.as_str()
        );
    }
    let (returns, call) = match encoding {
        Encoding::Text => ("String", "text"),
        _ if *queued => ("Value", "json_or_text"),
        _ => ("Value", "json"),
    };
    let mut out = format!(
        "\n    /// `{} {path}`.\n    pub fn {name}(&self{params}{body_param}) -> Result<{returns}, PluginError> {{\n        self.rest.{call}({variant}, {path_expr}, {query}, {body})\n    }}\n",
        method.as_str()
    );
    if *queued {
        let _ = write!(
            out,
            "\n    /// Like [`Self::{name}`], but queues the event when the service is unreachable.\n    pub fn {name}_or_queue(&self, queue: &OfflineQueue{path_params}{body_param}) -> Result<Delivery, PluginError> {{\n        self.rest.post_or_queue(queue, {path_expr}, {body})\n    }}\n"
        );
    }
    out
}

fn takes_query(method: HttpMethod, encoding: Encoding) -> bool {
    encoding == Encoding::Raw
        || matches!(
            method,
            HttpMethod::Get | HttpMethod::Head | HttpMethod::Delete | HttpMethod::Patch
        )
}

fn takes_body(method: HttpMethod) -> bool {
    !matches!(
        method,
        HttpMethod::Get | HttpMethod::Head | HttpMethod::Delete
    )
}

// ---------------------------------------------------------------------------
// Tier B and C
// ---------------------------------------------------------------------------

/// The constants with the sources of the native adapters.
fn adapter_templates(entry: &PluginEntry, language: AndroidLanguage) -> String {
    let kotlin = language == AndroidLanguage::Kotlin && written_android(entry).is_none();
    let mut adapters = String::new();
    for (on, name, label, path) in [
        (entry.platforms.ios, "IOS", "Swift", ios_adapter_path(entry)),
        (entry.platforms.android, "ANDROID", if kotlin { "Kotlin" } else { "Java" }, android_adapter_path(entry, language)),
    ] {
        if on {
            let _ = write!(
                adapters,
                "\n/// {label} source template for the native adapter.\npub const {name}_ADAPTER_TEMPLATE: &str = include_str!({});\n",
                quote(&format!("../{path}"))
            );
        }
    }
    adapters
}

fn tier_note(entry: &PluginEntry) -> &'static str {
    if entry.tier == PluginTier::TierB {
        "Tier B: an operating-system framework behind a native adapter"
    } else {
        "Tier C: a third-party native SDK behind a native adapter"
    }
}

/// The method lines of `entry` with what the Rust side alone knows about each. `configure`, which hands
/// the secrets over, comes first.
fn native_methods(entry: &PluginEntry) -> Vec<(String, Option<&Signature>)> {
    let mut methods = Vec::new();
    if !entry.env_secrets.is_empty() {
        let mut line = "configure call".to_string();
        if entry.is_typed() {
            for key in &entry.env_secrets {
                let _ = write!(line, " {key}:text{}", if entry.optional_secrets.contains(key) { "?" } else { "" });
            }
            line.push_str(" -> nothing");
        }
        methods.push((line, None));
    }
    methods.extend(entry.operations.iter().filter_map(|op| {
        let signature = match &op.kind {
            OperationKind::Typed(signature) => Some(signature),
            _ => None,
        };
        Some((op.signature()?, signature))
    }));
    methods
}

/// The names of the operations of one kind.
fn named<'a>(entry: &'a PluginEntry, kind: impl Fn(&OperationKind) -> bool + 'a) -> impl Iterator<Item = &'a str> {
    entry.operations.iter().filter(move |op| kind(&op.kind)).map(|op| op.name.as_str())
}

fn is_permission(kind: &OperationKind) -> bool {
    matches!(kind, OperationKind::Permission { .. })
}

/// The `Contract` literal of the generated crate.
fn contract(entry: &PluginEntry) -> String {
    let mut methods = String::new();
    for (line, signature) in native_methods(entry) {
        let _ = write!(methods, "\n        scion_plugin::Method::new({})", quote(&line));
        if let Some(signature) = signature {
            if signature.main {
                methods.push_str(".on_main()");
            }
            match signature.deadline_ms {
                None => methods.push_str(".for_a_person()"),
                Some(DEADLINE_MS) => {}
                Some(ms) => {
                    let _ = write!(methods, ".within({ms})");
                }
            }
            if signature.flow != Flow::Ordered {
                let _ = write!(methods, ".flowing(scion_plugin::Flow::{:?})", signature.flow);
            }
        }
        methods.push(',');
    }
    let strings = |names: Vec<&str>| {
        let quoted: Vec<String> = names.into_iter().map(quote).collect();
        format!("&[{}]", quoted.join(", "))
    };
    let platforms = [(entry.platforms.ios, "ios"), (entry.platforms.android, "android")];
    let platforms = platforms.into_iter().filter_map(|(on, name)| on.then_some(name)).collect();
    format!(
        "Contract {{\n    plugin: SLUG,\n    platforms: {},\n    methods: &[{methods}\n    ],\n    permissions: {},\n    hooks: {},\n    views: {},\n}}",
        strings(platforms),
        strings(named(entry, is_permission).collect()),
        strings(named(entry, |kind| *kind == OperationKind::Hook).collect()),
        strings(named(entry, |kind| *kind == OperationKind::View).collect()),
    )
}

/// A typed client: see `templates/bridge.rs.tmpl`.
fn bridge_rs(entry: &PluginEntry, language: AndroidLanguage) -> String {
    let mut types = String::new();
    let mut operations = String::new();
    if !entry.env_secrets.is_empty() {
        let fields: Vec<String> = entry
            .env_secrets
            .iter()
            .map(|key| {
                let value = format!("credentials.{}.expose()", key.to_lowercase());
                let absent = format!("(!{value}.is_empty()).then(|| {value})");
                format!("{}: {}", quote(key), if entry.optional_secrets.contains(key) { absent } else { value })
            })
            .collect();
        let _ = write!(
            operations,
            "\n    /// Hands `credentials` to the native half. Call this once, before any other method.\n    pub fn configure(&self, credentials: &Credentials) -> Reply<()> {{\n        self.native.ask(\"configure\", &json!({{ {} }}), wire::nothing)\n    }}\n",
            fields.join(", ")
        );
    }
    for op in &entry.operations {
        let name = &op.name;
        match &op.kind {
            OperationKind::Typed(signature) => typed_method(name, signature, &mut types, &mut operations),
            OperationKind::Permission { .. } => {
                let _ = write!(
                    operations,
                    "\n    /// What the system says about the `{name}` permission now. It asks nobody.\n    pub fn {name}_access(&self) -> Reply<Access> {{\n        self.native.permission(\"{name}\")\n    }}\n\
                     \n    /// Asks for the `{name}` permission, waits for the user, and returns what [`Self::{name}_access`] says then.\n    pub async fn request_{name}(&self) -> Result<Access, NativeFailure> {{\n        self.native.request_permission(\"{name}\").await\n    }}\n"
                );
            }
            OperationKind::View => {
                let _ = write!(
                    operations,
                    "\n    /// What to mount the `{name}` view with: `cx.platform_view(plugin.{name}_view()?)`.\n    pub fn {name}_view(&self) -> Result<NativeViewSlot, NativeFailure> {{\n        self.native.view(\"{name}\")\n    }}\n"
                );
            }
            _ => {}
        }
    }
    let secrets = !entry.env_secrets.is_empty();
    let mut reexports = String::new();
    if secrets {
        reexports.push_str("pub use scion_platform::SecureStorage;\npub use scion_plugin::PluginError;\n");
    }
    for (on, name) in [
        (named(entry, is_permission).next().is_some(), "Access"),
        (named(entry, |kind| *kind == OperationKind::View).next().is_some(), "NativeViewSlot"),
    ] {
        if on {
            let _ = writeln!(reexports, "pub use scion_plugin::{name};");
        }
    }
    render(
        BRIDGE,
        &[
            ("SUMMARY", &entry.summary),
            ("SLUG", &entry.slug),
            ("NAME", &entry.name),
            ("TYPE", &type_name(entry)),
            ("TIER_NOTE", tier_note(entry)),
            ("USES", if secrets { "use scion_core::Redacted;\n" } else { "" }),
            ("REEXPORTS", &reexports),
            ("ADAPTERS", &adapter_templates(entry, language)),
            ("CONTRACT", &contract(entry)),
            ("TYPES", &types),
            ("CREDENTIALS", &if secrets { credentials(entry) + "\n" } else { String::new() }),
            ("OPERATIONS", &operations),
        ],
    )
}

/// Adds the method `name`, and the type of what it answers.
fn typed_method(name: &str, signature: &Signature, types: &mut String, operations: &mut String) {
    let mut params = String::new();
    let mut fields = Vec::new();
    for arg in &signature.args {
        let _ = write!(params, ", {}: {}", arg.name, argument_type(arg));
        fields.push(format!("{}: {}", quote(&arg.name), argument_value(arg)));
    }
    let args = if fields.is_empty() { "json!({})".to_string() } else { format!("json!({{ {} }})", fields.join(", ")) };
    let (answer, read) = if signature.returns.is_empty() {
        ("()".to_string(), "wire::nothing".to_string())
    } else {
        let answer = pascal(name) + if signature.stream { "Event" } else { "Reply" };
        let read = format!("{answer}::read");
        (answer, read)
    };
    let (what, returns, how) = if signature.stream {
        ("Streams", format!("Events<{answer}>"), "listen")
    } else {
        ("Calls", format!("Reply<{answer}>"), "ask")
    };
    let _ = write!(
        operations,
        "\n    /// {what} the native `{name}`.\n    pub fn {name}(&self{params}) -> {returns} {{\n        self.native.{how}(\"{name}\", &{args}, {read})\n    }}\n"
    );
    if signature.returns.is_empty() {
        return;
    }
    let secrets = signature.returns.iter().filter(|field| names_a_secret(&field.name)).count();
    let debug = if secrets == 0 { "Debug, " } else { "" };
    let noun = if signature.stream { "One event of" } else { "What is answered by" };
    let _ = write!(
        types,
        "\n/// {noun} `{name}`.\n#[derive(Clone, {debug}PartialEq)]\npub struct {answer} {{\n"
    );
    let mut reads = String::new();
    for field in &signature.returns {
        let ty = owned_type(field);
        let _ = write!(types, "    /// `{}`{}.\n    pub {}: {ty},\n", field.name, if field.optional { ", if known" } else { "" }, field.name);
        let reader = if field.list { "list" } else { "field" };
        let _ = writeln!(reads, "            {}: wire::{reader}(&reply, {})?,", field.name, quote(&field.name));
    }
    let _ = write!(
        types,
        "}}\n\nimpl {answer} {{\n    fn read(reply: Value) -> Result<Self, NativeFailure> {{\n        Ok(Self {{\n{reads}        }})\n    }}\n}}\n"
    );
    if secrets > 0 {
        let mut shown = String::new();
        for field in &signature.returns {
            let value = if names_a_secret(&field.name) { "&\"[redacted]\"".to_owned() } else { format!("&self.{}", field.name) };
            let _ = write!(shown, ".field(\"{}\", {value})", field.name);
        }
        let _ = write!(
            types,
            "\n/// Without what must not be in a log.\nimpl std::fmt::Debug for {answer} {{\n    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {{\n        f.debug_struct(\"{answer}\"){shown}.finish()\n    }}\n}}\n"
        );
    }
}

/// The type of an argument, which is borrowed.
fn argument_type(field: &TypedField) -> String {
    let one = match field.kind {
        FieldKind::Text => "&str",
        FieldKind::Int => "i64",
        FieldKind::Float => "f64",
        FieldKind::Bool => "bool",
        FieldKind::Bytes => "&[u8]",
        FieldKind::Json => "&Value",
    };
    match (field.list, field.optional) {
        (true, _) => format!("&[{one}]"),
        (_, true) => format!("Option<{one}>"),
        _ => one.to_string(),
    }
}

/// The expression that puts an argument into the JSON.
fn argument_value(field: &TypedField) -> String {
    let name = &field.name;
    match (field.kind, field.list, field.optional) {
        (FieldKind::Bytes, true, _) => {
            format!("{name}.iter().map(|bytes| scion_plugin::base64::encode(bytes)).collect::<Vec<_>>()")
        }
        (FieldKind::Bytes, _, true) => format!("{name}.map(scion_plugin::base64::encode)"),
        (FieldKind::Bytes, ..) => format!("scion_plugin::base64::encode({name})"),
        _ => name.clone(),
    }
}

/// The type of a field of an answer.
fn owned_type(field: &TypedField) -> String {
    let one = match field.kind {
        FieldKind::Text => "String",
        FieldKind::Int => "i64",
        FieldKind::Float => "f64",
        FieldKind::Bool => "bool",
        FieldKind::Bytes => "Vec<u8>",
        FieldKind::Json => "Value",
    };
    match (field.list, field.optional) {
        (true, _) => format!("Vec<{one}>"),
        (_, true) => format!("Option<{one}>"),
        _ => one.to_string(),
    }
}

fn tier_bc_rs(entry: &PluginEntry, language: AndroidLanguage) -> String {
    let mut operations = String::new();
    if !entry.env_secrets.is_empty() {
        let fields: Vec<String> = entry
            .env_secrets
            .iter()
            .map(|key| format!("{}: credentials.{}.expose()", quote(key), key.to_lowercase()))
            .collect();
        let _ = write!(
            operations,
            "\n    /// Hands `credentials` to the native adapter. Call this once, before any other method.\n    pub fn configure(&self, credentials: &Credentials) -> Result<Value, PluginError> {{\n        self.client.call(\"configure\", &json!({{ {} }}))\n    }}\n",
            fields.join(", ")
        );
    }
    for operation in &entry.operations {
        let name = &operation.name;
        let _ = if operation.kind == OperationKind::Stream {
            write!(
                operations,
                "\n    /// Streams native `{name}` events until `on_event` returns [`StreamControl::Stop`].\n    pub fn {name}(&self, args: &Value, on_event: &mut dyn FnMut(Value) -> StreamControl) -> Result<(), PluginError> {{\n        self.client.stream(\"{name}\", args, on_event)\n    }}\n"
            )
        } else {
            write!(
                operations,
                "\n    /// Calls the native `{name}` method.\n    pub fn {name}(&self, args: &Value) -> Result<Value, PluginError> {{\n        self.client.call(\"{name}\", args)\n    }}\n"
            )
        };
    }

    let platform = uses_platform(entry);
    render(
        TIER_BC,
        &[
            ("SUMMARY", &entry.summary),
            ("SLUG", &entry.slug),
            ("NAME", &entry.name),
            ("TYPE", &type_name(entry)),
            ("TIER_NOTE", tier_note(entry)),
            (
                "SECRET_USES",
                if platform {
                    "use scion_core::Redacted;\n"
                } else {
                    ""
                },
            ),
            (
                "SECRET_REEXPORTS",
                if platform {
                    "pub use scion_platform::SecureStorage;\n"
                } else {
                    ""
                },
            ),
            ("ADAPTERS", &adapter_templates(entry, language)),
            ("CONTRACT", &contract(entry)),
            ("CREDENTIALS", &credentials(entry)),
            ("OPERATIONS", &operations),
        ],
    )
}

/// Renders the `Credentials` struct and loader, or nothing when the plugin has no secrets.
fn credentials(entry: &PluginEntry) -> String {
    if entry.env_secrets.is_empty() {
        return String::new();
    }
    let load = if entry.tier == PluginTier::TierA {
        "rest::load_secret"
    } else {
        "scion_plugin::rest::load_secret"
    };
    let mut fields = String::new();
    let mut loads = String::new();
    for key in &entry.env_secrets {
        let field = key.to_lowercase();
        let is_optional = entry.optional_secrets.contains(key);
        let optional = if is_optional { " (optional)" } else { "" };
        let _ = write!(
            fields,
            "    /// `{key}`{optional}.\n    pub {field}: Redacted<String>,\n"
        );
        let missing = if is_optional {
            ".unwrap_or_default()".to_string()
        } else {
            format!(
                ".ok_or_else(|| PluginError::MissingCredential({}.into()))?",
                quote(key)
            )
        };
        let _ = writeln!(
            loads,
            "            {field}: {load}(storage, {})?{missing},",
            quote(key)
        );
    }
    format!(
        "/// Secrets, masked in `Debug` output.\n#[derive(Clone, Debug, Default, PartialEq, Eq)]\npub struct Credentials {{\n{fields}}}\n\n\
         impl Credentials {{\n    /// Loads the secrets from `storage`.\n    pub fn load<S: SecureStorage>(storage: &S) -> Result<Self, PluginError> {{\n        Ok(Self {{\n{loads}        }})\n    }}\n}}\n"
    )
}

// ---------------------------------------------------------------------------
// Native adapter templates
// ---------------------------------------------------------------------------

// The `.tmpl` extension keeps these clear of `scion check`'s ban on native sources.
fn ios_adapter_path(entry: &PluginEntry) -> String {
    let name = native_name(&entry.slug);
    match written_ios(entry) {
        Some(_) => format!("native/ios/{name}Plugin.swift"),
        None => format!("adapters/ios/{name}Plugin.swift.tmpl"),
    }
}

fn ios_bridge_path(entry: &PluginEntry) -> String {
    let dir = if written_ios(entry).is_some() { "native/ios/ScionBridge.swift" } else { "adapters/ios/ScionBridge.swift.tmpl" };
    dir.to_string()
}

/// The file is called what Java wants a file with that class to be called.
fn android_adapter_path(entry: &PluginEntry, language: AndroidLanguage) -> String {
    let name = native_name(&entry.slug);
    match language {
        _ if written_android(entry).is_some() => format!("native/android/{name}Plugin.java"),
        AndroidLanguage::Java => format!("adapters/android/{name}Plugin.java.tmpl"),
        AndroidLanguage::Kotlin => format!("adapters/android/{name}Plugin.kt.tmpl"),
    }
}

/// The half of `entry` that `pick` takes, if it is written. One that lacks a line of the entry's table is another
/// plugin's of the same name, such as one that `scion plugin new` makes.
fn written(entry: &PluginEntry, pick: impl Fn(&(&str, Option<&'static str>, Option<&'static str>)) -> Option<&'static str>) -> Option<&'static str> {
    let source = pick(WRITTEN.iter().find(|(slug, ..)| *slug == entry.slug)?)?;
    native_methods(entry).iter().all(|(line, _)| source.contains(&quote(line))).then_some(source)
}

/// The iOS half of `entry` in Swift, if it is written. [`ios_bridge`] belongs beside it.
pub fn written_ios(entry: &PluginEntry) -> Option<&'static str> {
    written(entry, |(_, swift, _)| *swift)
}

/// The Android half of `entry` in Java, if it is written.
pub fn written_android(entry: &PluginEntry) -> Option<&'static str> {
    written(entry, |(.., java)| *java)
}

/// Whether every half that `entry` has a phone for is written.
pub(crate) fn is_written(entry: &PluginEntry) -> bool {
    (!entry.platforms.ios || written_ios(entry).is_some()) && (!entry.platforms.android || written_android(entry).is_some())
}

/// The Swift between Scion and the iOS half of `entry`: its calls, and the class methods the host looks for.
pub fn ios_bridge(entry: &PluginEntry) -> String {
    render(IOS_BRIDGE, &[("SLUG", &entry.slug), ("PASCAL", &native_name(&entry.slug))])
}

/// What `scion plugin new` begins with when nobody names a method: one call and one stream that work on both phones.
pub const SAMPLE: [&str; 2] = ["hello call main name:text -> greeting:text", "ticks stream main latest -> count:int"];

/// The bodies of [`SAMPLE`], by the line of the table: Swift, Java, Kotlin.
const SAMPLE_BODIES: [(&str, [&str; 3]); 2] = [
    ("hello call name:text -> greeting:text", [
        r#".does { call in
            call.pass(["greeting": "Hello \(call.text("name") ?? ""), from \(UIDevice.current.systemName)"])
        }"#,
        r#"call -> {
            String name = new JSONObject(call.args).getString("name");
            call.pass(new JSONObject().put("greeting", "Hello " + name + ", from Android").toString());
        }"#,
        r#"{ call ->
            val name = JSONObject(call.args).getString("name")
            call.pass(JSONObject().put("greeting", "Hello $name, from Android").toString())
        }"#,
    ]),
    ("ticks stream -> count:int", [
        r#".does { call in
            var count = 0
            let timer = Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { _ in
                count += 1
                call.event(["count": count])
            }
            call.onStop {
                DispatchQueue.main.async { timer.invalidate() }
                call.pass()
            }
        }"#,
        r#"call -> {
            Handler main = new Handler(Looper.getMainLooper());
            Runnable tick = new Runnable() {
                private int count;

                @Override
                public void run() {
                    call.event("{\"count\":" + ++count + "}");
                    main.postDelayed(this, 1000);
                }
            };
            main.postDelayed(tick, 1000);
            call.onStop(() -> {
                main.removeCallbacks(tick);
                call.pass();
            });
        }"#,
        r#"{ call ->
            val main = Handler(Looper.getMainLooper())
            var count = 0
            val tick = object : Runnable {
                override fun run() {
                    count += 1
                    call.event("{\"count\":$count}")
                    main.postDelayed(this, 1000)
                }
            }
            main.postDelayed(tick, 1000)
            call.onStop {
                main.removeCallbacks(tick)
                call.pass()
            }
        }"#,
    ]),
];

fn sample_body(line: &str, language: usize) -> Option<&'static str> {
    SAMPLE_BODIES.iter().find(|(known, _)| *known == line).map(|(_, bodies)| bodies[language])
}

/// The reason an adapter gives for a method nobody has written.
const NOT_WRITTEN: &str = "not written yet";

/// Renders a Swift dictionary literal.
fn swift_table(rows: impl Iterator<Item = String>) -> String {
    let rows: String = rows.map(|row| format!("        {row},\n")).collect();
    if rows.is_empty() { "[:]".to_string() } else { format!("[\n{rows}    ]") }
}

/// The Swift source of the iOS half of `entry`, with the method table of its [`contract`] and nothing done yet.
pub fn ios_adapter(entry: &PluginEntry) -> String {
    let imports: String = entry
        .ios_frameworks
        .iter()
        .filter(|framework| *framework != "UIKit")
        .map(|framework| format!("import {framework}\n"))
        .collect();
    let missing = format!(".missing({})", quote(NOT_WRITTEN));
    let methods = swift_table(native_methods(entry).into_iter().map(|(line, _)| {
        format!("{}: {}", quote(&line), sample_body(&line, 0).unwrap_or(&missing))
    }));
    let permissions = named(entry, is_permission);
    let permissions = swift_table(permissions.map(|name| format!("{}: (status: {missing}, request: {missing})", quote(name))));
    let hooks = named(entry, |kind| *kind == OperationKind::Hook);
    let hooks = swift_table(hooks.map(|name| format!("{}: {missing}", quote(name))));
    let views = named(entry, |kind| *kind == OperationKind::View);
    let views = swift_table(views.map(|name| format!("{}: ScionView()", quote(name))));
    render(
        IOS_ADAPTER,
        &[
            ("SLUG", &entry.slug),
            ("PASCAL", &native_name(&entry.slug)),
            ("IMPORTS", &imports),
            ("METHODS", &methods),
            ("PERMISSIONS", &permissions),
            ("HOOKS", &hooks),
            ("VIEWS", &views),
        ],
    )
}

/// The source of the Android half of `entry`, with the method table of its [`contract`] and nothing done
/// yet. The runner asks for the permissions, so those work as they are.
pub fn android_adapter(entry: &PluginEntry, language: AndroidLanguage) -> String {
    let (template, end) = match language {
        AndroidLanguage::Java => (ANDROID_ADAPTER, ";"),
        AndroidLanguage::Kotlin => (ANDROID_ADAPTER_KOTLIN, ""),
    };
    let mut maven: String = entry.android_maven_deps.iter().map(|dep| format!("// Maven: {dep}\n")).collect();
    if !maven.is_empty() {
        maven.push('\n');
    }
    let why = quote(NOT_WRITTEN);
    let mut has_sample = false;
    let mut row = |line: String| match (sample_body(&line, if language == AndroidLanguage::Java { 1 } else { 2 }), language) {
        (None, _) => format!("        missing({}, {why}){end}\n", quote(&line)),
        (Some(body), AndroidLanguage::Java) => {
            has_sample = true;
            format!("        method({}, {body});\n", quote(&line))
        }
        (Some(body), AndroidLanguage::Kotlin) => {
            has_sample = true;
            format!("        method({}) {body}\n", quote(&line))
        }
    };
    let methods = native_methods(entry).into_iter().map(|(line, _)| row(line)).collect::<String>();
    let imports = if has_sample {
        ["android.os.Handler", "android.os.Looper", "dev.scion.runner.ScionPlugin", "org.json.JSONObject"].map(|name| format!("import {name}{end}\n")).concat()
    } else {
        format!("import dev.scion.runner.ScionPlugin{end}\n")
    };
    let mut permissions = String::new();
    for op in &entry.operations {
        if let OperationKind::Permission { android, .. } = &op.kind {
            let names: String = android.iter().map(|name| format!(", {}", quote(name))).collect();
            let _ = writeln!(permissions, "        permission({}{names}){end}", quote(&op.name));
        }
    }
    let rows = |function: &str, kind: OperationKind| -> String {
        named(entry, move |op| *op == kind).map(|name| format!("        {function}({}, {why}){end}\n", quote(name))).collect()
    };
    render(
        template,
        &[
            ("SLUG", &entry.slug),
            ("IDENT", &ident(&entry.slug)),
            ("PASCAL", &native_name(&entry.slug)),
            ("MAVEN", &maven),
            ("IMPORTS", &imports),
            ("METHODS", &methods),
            ("PERMISSIONS", &permissions),
            ("HOOKS", &rows("missingHook", OperationKind::Hook)),
            ("VIEWS", &rows("missingView", OperationKind::View)),
        ],
    )
}

// ---------------------------------------------------------------------------
// Generated tests
// ---------------------------------------------------------------------------

fn roundtrip_rs(entry: &PluginEntry) -> String {
    if entry.is_typed() {
        return bridge_roundtrip(entry);
    }
    let mut out = format!(
        "//! `MockPlugin` round trips for every `{}` operation.\n\n#![forbid(unsafe_code)]\n\nuse {}::*;\n",
        entry.crate_name(),
        ident(&entry.crate_name()),
    );
    for operation in &entry.operations {
        out.push_str(&match &operation.kind {
            OperationKind::Http {
                method,
                path,
                encoding,
                full,
                ..
            } => http_roundtrip(entry, &operation.name, *method, path, *encoding, *full),
            OperationKind::Call => format!(
                r#"
#[test]
fn {0}_round_trips() {{
    let (plugin, native) = MockPlugin::new()
        .with_response("{0}", json!({{ "value": 1 }}))
        .build();
    assert_eq!(plugin.{0}(&json!({{ "a": 1 }})), Ok(json!({{ "value": 1 }})));
    assert_eq!(native.recorded_calls(), [("{0}".to_string(), json!({{ "a": 1 }}))]);

    let denied = PluginError::Native {{ code: "denied".into(), message: "no".into() }};
    let (plugin, _) = MockPlugin::new().with_failure("{0}", denied.clone()).build();
    assert_eq!(plugin.{0}(&json!({{}})), Err(denied));
}}
"#,
                operation.name
            ),
            OperationKind::Stream => format!(
                r#"
#[test]
fn {0}_streams_until_stopped() {{
    let (plugin, _) = MockPlugin::new()
        .with_events("{0}", vec![json!(1), json!(2), json!(3)])
        .build();
    let mut seen = Vec::new();
    let result = plugin.{0}(&json!({{}}), &mut |event| {{
        seen.push(event);
        if seen.len() < 2 {{ StreamControl::Continue }} else {{ StreamControl::Stop }}
    }});
    assert_eq!(result, Ok(()));
    assert_eq!(seen, [json!(1), json!(2)]);
}}
"#,
                operation.name
            ),
            // The catalogue lets none of these into an entry without types (`check_operations`), and the
            // client of such an entry has nothing to call for them.
            OperationKind::Typed(_) | OperationKind::Permission { .. } | OperationKind::View | OperationKind::Hook => {
                String::new()
            }
        });
    }

    if !entry.env_secrets.is_empty() {
        out.push_str(&credentials_roundtrip(entry));
    }

    if entry.slug == crate::client::BUILT_IN {
        let _ = write!(out, "\n#[test]\nfn linked_is_built_in() {{\n    assert!({}::linked().is_ok());\n}}\n", type_name(entry));
    } else if entry.tier != PluginTier::TierA {
        let _ = write!(
            out,
            r#"
#[test]
fn linked_requires_a_native_adapter() {{
    assert!(matches!({0}::linked(), Err(PluginError::NotLinked(slug)) if slug == SLUG));
    let (_, native) = MockPlugin::new().build();
    scion_plugin::link(SLUG, native);
    assert!({0}::linked().is_ok());
}}
"#,
            type_name(entry)
        );
    }

    if let Some(operation) = entry.operations.iter().find(|op| is_queued(op)) {
        out.push_str(&queue_roundtrip(operation));
    }
    out
}

/// The tests of a typed client: Rust, the generated client, a native half with the table of each generated
/// adapter, and back. A method that one of the tables loses has to be found before anything is called.
fn bridge_roundtrip(entry: &PluginEntry) -> String {
    let ty = type_name(entry);
    let mut out = format!(
        "//! The `{0}` client over the method tables of its own adapters.\n\n#![forbid(unsafe_code)]\n\nuse {1}::*;\nuse scion_plugin::Part;\n",
        entry.crate_name(),
        ident(&entry.crate_name()),
    );
    let mut sources = Vec::new();
    for (on, name) in [(entry.platforms.ios, "IOS"), (entry.platforms.android, "ANDROID")] {
        if on {
            sources.push(format!("{name}_ADAPTER_TEMPLATE"));
        }
    }
    // A name of its own, because a loop over a list with one name in it is a warning in many a workspace.
    let _ = write!(out, "\n/// The native halves that this crate comes with.\nconst ADAPTERS: [&str; {}] = [{}];\n", sources.len(), sources.join(", "));
    let _ = write!(
        out,
        r#"
#[test]
fn the_halves_have_the_same_table() {{
    for source in ADAPTERS {{
        let (plugin, _) = {ty}::scripted(ScriptedNative::new().with_table_of(source));
        let support = plugin.support();
        assert_eq!((support.gaps(), support.extra()), (&[][..], &[][..]));
    }}
}}

#[test]
fn a_build_without_the_native_half_is_blocked() {{
    let failure = {ty}::linked().err().map(|failure| failure.outcome);
    assert_eq!(failure, Some(Outcome::Blocked));
}}
"#
    );
    for op in &entry.operations {
        let OperationKind::Typed(signature) = &op.kind else { continue };
        out.push_str(&typed_roundtrip(&op.name, signature, &ty));
    }
    if !entry.env_secrets.is_empty() {
        let loads: String = entry.env_secrets.iter().map(|key| format!(".with_item(\"{key}\", \"secret-{key}\")")).collect();
        let sent: Vec<String> = entry.env_secrets.iter().map(|key| format!("\"{key}\": \"secret-{key}\"")).collect();
        let _ = write!(
            out,
            r#"
#[test]
fn credentials_reach_the_native_half_and_no_log() {{
    let storage = scion_platform::MockSecureStorage::new(){loads};
    let credentials = Credentials::load(&storage).unwrap();
    assert!(!format!("{{credentials:?}}").contains("secret-"));
    let (plugin, native) = {ty}::scripted(ScriptedNative::new().answers("configure", Value::Null));
    assert_eq!(plugin.configure(&credentials).wait(), Ok(()));
    assert_eq!(native.calls(), [("configure".to_string(), json!({{ {0} }}))]);
}}
"#,
            sent.join(", ")
        );
    }
    out
}

/// The tests of one operation. The scripted native half has the table of each adapter in `ADAPTERS`.
fn typed_roundtrip(name: &str, signature: &Signature, ty: &str) -> String {
    let arguments: Vec<String> = signature.args.iter().map(|arg| sample(arg, false)).collect();
    let sent: Vec<String> = signature.args.iter().map(|arg| format!("{}: {}", quote(&arg.name), wire_sample(arg))).collect();
    let reply: Vec<String> = signature.returns.iter().map(|field| format!("{}: {}", quote(&field.name), wire_sample(field))).collect();
    let check = |field: &TypedField| match sample(field, true).as_str() {
        // Clippy does not want a bool compared with a literal, and these tests are in the app's workspace.
        "true" => format!("    assert!(answer.{});\n", field.name),
        value => format!("    assert_eq!(answer.{}, {value});\n", field.name),
    };
    let checks: String = signature.returns.iter().map(check).collect();
    let arguments = arguments.join(", ");
    let sent = if sent.is_empty() { "json!({})".to_string() } else { format!("json!({{ {} }})", sent.join(", ")) };
    let reply = if reply.is_empty() { "Value::Null".to_string() } else { format!("json!({{ {} }})", reply.join(", ")) };
    let read = match (signature.stream, signature.returns.is_empty()) {
        (true, _) => format!(
            "    let mut events = plugin.{name}({arguments});\n    assert!(native.emit(\"{name}\", {reply}));\n    let answer = events.wait_next().unwrap().unwrap();\n{checks}    // The native half goes on, and the reader hears it.\n    assert!(native.emit(\"{name}\", {reply}));\n    assert!(events.wait_next().unwrap().is_ok());\n    drop(events);\n    assert_eq!(native.cancelled(), [\"{name}\"]);\n"
        ),
        (_, true) => format!("    assert_eq!(plugin.{name}({arguments}).wait(), Ok(()));\n"),
        _ => format!("    let answer = plugin.{name}({arguments}).wait().unwrap();\n{checks}"),
    };
    let script = if signature.stream {
        format!("ScriptedNative::new().stays_open(\"{name}\")")
    } else {
        format!("ScriptedNative::new().answers(\"{name}\", {reply})")
    };
    let first = if signature.stream {
        format!("plugin.{name}({arguments}).wait_next().unwrap().map(|_| ())")
    } else {
        format!("plugin.{name}({arguments}).wait().map(|_| ())")
    };
    format!(
        r#"
#[test]
fn {name}_crosses_and_comes_back() {{
    for source in ADAPTERS {{
        {name}_over(source);
    }}
}}

fn {name}_over(source: &str) {{
    let (plugin, native) = {ty}::scripted({script}.with_table_of(source));
{read}    assert_eq!(native.calls(), [("{name}".to_string(), {sent})]);
}}

#[test]
fn {name}_is_unsupported_when_the_native_table_loses_it() {{
    for source in ADAPTERS {{
        let (plugin, native) = {ty}::scripted({script}.with_table_of(source).without("{name}"));
        assert_eq!(plugin.support().check(Part::Method, "{name}").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = {first};
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }}
}}

#[test]
fn {name}_does_not_pass_unscripted() {{
    let (plugin, _) = {ty}::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = {first};
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}}
"#
    )
}

/// A Rust value for `field`: borrowed for an argument, owned to compare an answer with.
fn sample(field: &TypedField, owned: bool) -> String {
    let one = match (field.kind, owned) {
        (FieldKind::Text, false) => "\"t\"",
        (FieldKind::Text, true) => "\"t\".to_string()",
        (FieldKind::Int, _) => "7",
        (FieldKind::Float, _) => "0.5",
        (FieldKind::Bool, _) => "true",
        (FieldKind::Bytes, false) => "&[1, 2]",
        (FieldKind::Bytes, true) => "vec![1, 2]",
        (FieldKind::Json, false) => "&json!({ \"k\": 1 })",
        (FieldKind::Json, true) => "json!({ \"k\": 1 })",
    };
    match (field.list, field.optional, owned) {
        (true, _, false) => format!("&[{one}]"),
        (true, _, true) => format!("vec![{one}]"),
        (_, true, _) => format!("Some({one})"),
        _ => one.to_string(),
    }
}

/// The same value in JSON.
fn wire_sample(field: &TypedField) -> String {
    let one = match field.kind {
        FieldKind::Text => "\"t\"",
        FieldKind::Int => "7",
        FieldKind::Float => "0.5",
        FieldKind::Bool => "true",
        FieldKind::Bytes => "\"AQI=\"",
        FieldKind::Json => "{ \"k\": 1 }",
    };
    if field.list { format!("[{one}]") } else { one.to_string() }
}

/// Arguments that call a generated HTTP operation, and the mock path it requests.
fn sample_call(
    method: HttpMethod,
    path: &str,
    encoding: Encoding,
    with_query: bool,
) -> (String, String) {
    let mut arguments: Vec<&str> = path_params(path).iter().map(|_| "\"p\"").collect();
    if with_query && takes_query(method, encoding) {
        arguments.push("&[]");
    }
    if encoding == Encoding::Raw {
        arguments.extend(["&[]", "Vec::new()"]);
    } else if takes_body(method) {
        arguments.push(match encoding {
            Encoding::Form => "&[(\"k\", \"v\")]",
            Encoding::Text => "\"t\"",
            Encoding::Json | Encoding::Raw => "&json!({ \"k\": \"v\" })",
        });
    }
    let mut mock_path = path.to_string();
    for name in path_params(path) {
        mock_path = mock_path.replacen(&format!("{{{name}}}"), "p", 1);
    }
    (arguments.join(", "), mocked(&mock_path))
}

fn http_roundtrip(
    entry: &PluginEntry,
    name: &str,
    method: HttpMethod,
    path: &str,
    encoding: Encoding,
    full: bool,
) -> String {
    let (arguments, mock_path) = sample_call(method, path, encoding, true);
    let success = match encoding {
        _ if full => "assert_eq!(result.map(|response| response.status), Ok(201));",
        Encoding::Text => "assert_eq!(result.as_deref(), Ok(\"{\\\"ok\\\":true}\"));",
        _ => "assert_eq!(result, Ok(json!({ \"ok\": true })));",
    };

    // The request carries the credentials and the body. Query credentials are part of the scripted
    // URL, so a missing one already fails the assertions above.
    let mut sent = String::new();
    for rule in effective_headers(&entry.auth) {
        let _ = writeln!(
            sent,
            "    let header = ({}.to_string(), {}.to_string());\n    assert!(sent.headers.contains(&header), \"{{:?}}\", sent.headers);",
            quote(&rule.0),
            quote(&rule.1)
        );
    }
    if takes_body(method) && encoding != Encoding::Raw {
        let expected = match encoding {
            Encoding::Text => "t",
            Encoding::Form => "k=v",
            Encoding::Json | Encoding::Raw => "\"k\":\"v\"",
        };
        let _ = writeln!(
            sent,
            "    let body = String::from_utf8_lossy(&sent.body);\n    assert!(body.contains({}), \"{{body}}\");",
            quote(expected)
        );
        for rule in &entry.auth {
            if let AuthSpec::Body { name, template } = rule {
                let value = mocked(template);
                let field = match encoding {
                    Encoding::Form => format!("{name}={value}"),
                    _ => format!("\"{name}\":\"{value}\""),
                };
                if encoding != Encoding::Text {
                    let _ = writeln!(sent, "    assert!(body.contains({}));", quote(&field));
                }
            }
        }
    }
    format!(
        r#"
#[test]
fn {name}_round_trips() {{
    let path = {path};
    let (client, http) = MockPlugin::new()
        .with_response(path, 201, &json!({{ "ok": true }}))
        .build();
    let result = client.{name}({arguments});
    {success}
    let sent = &http.recorded_requests()[0];
    assert_eq!(sent.method.as_str(), "{method}");
{sent}
    let (client, _) = MockPlugin::new().with_failure(path, PlatformError::Cancelled).build();
    let error = client.{name}({arguments}).err();
    assert_eq!(error, Some(PluginError::Platform(PlatformError::Cancelled)));
}}
"#,
        path = quote(&mock_path),
        method = method.as_str(),
    )
}

/// The headers `auth` sends when every secret is the mock value; a later rule for the same header
/// replaces an earlier one.
fn effective_headers(auth: &[AuthSpec]) -> BTreeMap<String, String> {
    auth.iter()
        .filter_map(|rule| match rule {
            AuthSpec::Header { name, template } => Some((name.clone(), mocked(template))),
            AuthSpec::Basic { template } => {
                let encoded = crate::rest::base64(mocked(template).as_bytes());
                Some(("Authorization".to_string(), format!("Basic {encoded}")))
            }
            AuthSpec::Query { .. } | AuthSpec::Body { .. } => None,
        })
        .collect()
}

fn credentials_roundtrip(entry: &PluginEntry) -> String {
    let empty = match entry.required_secrets().next() {
        Some(key) => format!(
            "    assert_eq!(missing, Err(PluginError::MissingCredential({}.into())));",
            quote(key)
        ),
        None => "    assert_eq!(missing, Ok(Credentials::default()));".to_string(),
    };
    let items: String = entry
        .env_secrets
        .iter()
        .map(|key| format!(".with_item(\"{key}\", \"secret-{key}\")"))
        .collect();
    let mut checks = String::new();
    let mut configured = Vec::new();
    for key in &entry.env_secrets {
        let _ = writeln!(
            checks,
            "    assert_eq!(credentials.{}.expose(), \"secret-{key}\");",
            key.to_lowercase()
        );
        configured.push(format!("\"{key}\": \"secret-{key}\""));
    }
    if entry.tier != PluginTier::TierA {
        let _ = writeln!(
            checks,
            "    let (plugin, native) = MockPlugin::new().with_response(\"configure\", json!({{}})).build();\n    plugin.configure(&credentials).unwrap();\n    assert_eq!(native.recorded_calls(), [(\"configure\".to_string(), json!({{ {} }}))]);",
            configured.join(", ")
        );
    }
    format!(
        r#"
#[test]
fn credentials_load_from_secure_storage_and_stay_redacted() {{
    use scion_platform::MockSecureStorage;

    let missing = Credentials::load(&MockSecureStorage::new());
{empty}

    let storage = MockSecureStorage::new(){items};
    let credentials = Credentials::load(&storage).unwrap();
    assert!(!format!("{{credentials:?}}").contains("secret-"));
{checks}}}
"#
    )
}

fn queue_roundtrip(operation: &Operation) -> String {
    let OperationKind::Http {
        method,
        path,
        encoding,
        ..
    } = &operation.kind
    else {
        return String::new();
    };
    let (arguments, mock_path) = sample_call(*method, path, *encoding, false);
    format!(
        r#"
#[test]
fn events_queue_while_offline_and_flush_once_online() {{
    let path = {path};
    let name = format!("test-{{SLUG}}-{{}}", std::process::id());
    let queue = OfflineQueue::open(&name).unwrap();
    let offline = || {{
        let error = PlatformError::Unavailable("offline".into());
        MockPlugin::new().with_failure(path, error).build().0
    }};

    assert_eq!(offline().{op}_or_queue(&queue, {arguments}), Ok(Delivery::Queued));
    assert_eq!(offline().{op}_or_queue(&queue, {arguments}), Ok(Delivery::Queued));
    assert_eq!(offline().flush(&queue, 100), Ok(FlushReport::default()));
    assert_eq!(queue.len(), Ok(2));

    // An event that always fails is dropped eventually, so it cannot block the rest forever.
    let failing = || MockPlugin::new().with_response(path, 503, &json!({{}})).build().0;
    for _ in 0..19 {{
        assert_eq!(failing().flush(&queue, 1), Ok(FlushReport::default()));
    }}
    assert_eq!(failing().flush(&queue, 1), Ok(FlushReport {{ sent: 0, rejected: 1 }}));
    assert_eq!(offline().{op}_or_queue(&queue, {arguments}), Ok(Delivery::Queued));

    // A rejected API key keeps events; a malformed event is dropped so it cannot block the rest.
    let (unauthorized, _) = MockPlugin::new().with_response(path, 401, &json!({{}})).build();
    assert!(unauthorized.flush(&queue, 100).is_err());
    assert_eq!(queue.len(), Ok(2));
    let (rejecting, _) = MockPlugin::new().with_response(path, 400, &json!({{}})).build();
    assert_eq!(rejecting.flush(&queue, 1), Ok(FlushReport {{ sent: 0, rejected: 1 }}));

    let (online, http) = MockPlugin::new().build();
    assert_eq!(online.flush(&queue, 100), Ok(FlushReport {{ sent: 1, rejected: 0 }}));
    assert_eq!(http.recorded_requests().len(), 1);
    let body = String::from_utf8_lossy(&http.recorded_requests()[0].body).into_owned();
    assert!(body.contains({body}), "{{body}}");
    assert_eq!(queue.is_empty(), Ok(true));
    assert_eq!(online.{op}_or_queue(&queue, {arguments}), Ok(Delivery::Sent));
    assert_eq!(queue.is_empty(), Ok(true));

    drop(queue);
    for suffix in ["", "-wal", "-shm"] {{
        let file = format!("scion-plugin-{{name}}.db{{suffix}}");
        let _ = std::fs::remove_file(scion_platform::storage::app_data_path(file));
    }}
}}
"#,
        path = quote(&mock_path),
        op = operation.name,
        body = quote(match encoding {
            Encoding::Text => "t",
            _ => "\"k\":\"v\"",
        }),
    )
}
