//! What the packages from outside the project are: by name, by what they say of themselves, and by what they
//! are built against. SCION026 asks here.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::Path;

use crate::context_layers::Layer;

/// The crates of the framework. An app can have a `scion-something` of its own.
const FRAMEWORK: &[&str] = &[
    "scion", "scion-agent-cockpit", "scion-agent-protocol", "scion-ai", "scion-android", "scion-cli", "scion-codesign",
    "scion-core", "scion-framework", "scion-ios", "scion-ios-deploy", "scion-layout", "scion-net", "scion-ota",
    "scion-platform", "scion-plugin", "scion-router", "scion-ui", "scion-wasm-abi", "scion-web",
];

/// Bindings to UIKit, Android and the browser. A name also stands for the crates that extend it:
/// `objc2` for `objc2-ui-kit`.
const NATIVE: &[&str] = &[
    "objc", "objc2", "block2", "jni", "ndk", "android-activity", "web-sys", "js-sys", "wasm-bindgen", "cocoa",
    "core-foundation", "core-graphics", "uikit-sys", "icrate", "security-framework", "android-logger", "dbus", "zbus",
];
const PLATFORM: &str = "a binding to the platform's own API";
pub(super) const FRAMEWORK_PART: &str = "part of the Scion framework";
pub(super) const NETWORK: &str = "an HTTP library";
const DATA: &str = "a database library";
pub(super) const INTERFACE: &str = "a user interface library";

/// HTTP clients and servers.
const HTTP: &[&str] = &[
    "reqwest", "ureq", "hyper", "isahc", "surf", "attohttpc", "minreq", "curl", "awc", "h2", "h3", "quinn",
    "tungstenite", "tokio-tungstenite", "tonic", "graphql-client", "axum", "actix-web", "warp", "rocket", "tide",
    "poem", "salvo", "tiny-http", "ehttp", "gloo-net", "async-tungstenite", "wreq", "octocrab", "cynic", "oauth2",
    "aws-config", "aws-sdk", "pingora", "async-graphql", "fastwebsockets", "quiche", "worker",
];

const SERVICE: &str = "a client for a service on the network";

/// Clients of one service, a broker, a mail server or a cloud, whatever they speak to it.
const SERVICES: &[&str] = &[
    "async-imap", "async-nats", "async-openai", "async-stripe", "azure", "bollard", "capnp-rpc", "consul", "etcd-client",
    "firebase", "google-cloud", "grpcio", "imap", "iroh", "jsonrpsee", "kube", "lapin", "lettre", "libp2p", "nats",
    "paho-mqtt", "rdkafka", "rskafka", "rumqttc", "rusoto", "russh", "sentry", "serenity", "ssh2", "stripe-rust",
    "supabase", "suppaftp", "tarpc", "teloxide", "ftp", "git2", "gix", "pnet", "snmp", "socks", "telnet", "zmq",
];

/// Database drivers, embedded stores and the layers over them.
const DATABASE: &[&str] = &[
    "rusqlite", "libsqlite3-sys", "sqlite", "sqlx", "diesel", "sea-orm", "libsql", "turso", "postgres",
    "tokio-postgres", "mysql", "mysql-async", "mongodb", "redis", "surrealdb", "duckdb", "scylla", "elasticsearch",
    "sled", "redb", "rocksdb", "heed", "fjall", "native-db", "lmdb", "gluesql", "limbo", "persy",
    "polodb", "cozo", "bonsaidb", "firestore", "deadpool", "bb8", "r2d2", "object-store", "keyring",
    "cacache", "clickhouse", "confy", "connectorx", "couchdb", "datafusion", "delta-kernel", "gloo-storage", "influxdb",
    "influxdb2", "klickhouse", "leveldb", "meilisearch-sdk", "memcache", "memcached-rs", "oracle", "postgrest",
    "prisma-client-rust", "rusty-leveldb", "sanakirja", "tiberius", "tikv-client", "microkv", "unqlite",
];

/// Other user interfaces.
const SCREENS: &[&str] = &[
    "egui", "eframe", "iced", "dioxus", "slint", "leptos", "yew", "sycamore", "tauri", "gtk", "gtk4", "gpui", "xilem",
    "makepad-widgets", "ratatui", "crossterm", "winit", "wgpu",
    "ash", "bevy", "cosmic-text", "femtovg", "ggez", "glium", "glow", "glutin", "godot", "kiss3d", "macroquad", "metal",
    "miniquad", "nannou", "native-windows-gui", "orbtk", "piston", "pixels", "rfd", "sdl2", "sdl3", "skia-safe",
    "termion", "termwiz", "three-d", "tiny-skia", "raylib",
];

pub(super) const CONNECTIONS: &str = "a library that waits on the system: for connections, processes or signals";

/// What everything that opens a connection is built on, whatever its own name is. By the whole name:
/// `rustls-pki-types` holds types and nothing else.
const SOCKETS: &[&str] = &["socket2", "mio", "async-io", "rustls", "native-tls", "hickory-resolver", "openssl", "boring", "polling", "smoltcp"];

/// What a package tells crates.io that it is for, in the `categories` of its manifest. The names above are the
/// ones somebody thought of. This finds the ones nobody did.
const CATEGORIES: &[(&str, &str)] = &[
    ("web-programming::http-client", NETWORK),
    ("web-programming::http-server", NETWORK),
    ("web-programming::websocket", NETWORK),
    ("database", DATA),
    ("database-implementations", DATA),
    ("gui", INTERFACE),
];

/// What the package called `name` is, if a domain crate may not use it, and the name in the lists that says so.
fn known(name: &str) -> Option<(&'static str, &'static str)> {
    let name = name.replace('_', "-");
    let begins = |known: &&&str| name.strip_prefix(**known).is_some_and(|rest| rest.is_empty() || rest.starts_with('-'));
    let whole = |known: &&&str| **known == name;
    if let Some(known) = FRAMEWORK.iter().find(whole) {
        return Some((FRAMEWORK_PART, known));
    }
    if let Some(known) = SOCKETS.iter().find(whole) {
        return Some((CONNECTIONS, known));
    }
    let lists = [(NATIVE, PLATFORM), (HTTP, NETWORK), (SERVICES, SERVICE), (DATABASE, DATA), (SCREENS, INTERFACE)];
    // `postgres-types` begins like `postgres`, and is on no list itself.
    let by_whole = lists.iter().find_map(|(list, what)| Some((*what, *list.iter().find(whole)?)));
    by_whole.or_else(|| lists.iter().find_map(|(list, what)| Some((*what, *list.iter().find(begins)?))))
}

/// What the package called `name` is, if a domain crate may not use it.
pub(super) fn outside_domain(name: &str) -> Option<&'static str> {
    known(name).map(|(what, _)| what)
}

/// Whether `name` is on a list by its whole name.
pub(super) fn is_listed(name: &str) -> bool {
    known(name).is_some_and(|(_, known)| known == name.replace('_', "-"))
}

/// Whether a crate of `layer` may not use `what`. A project that has no infra crate has not asked for its
/// infrastructure to be kept `apart`, and a screen may fetch what it shows. For a server, see `built_into`.
pub(super) fn is_barred(layer: Layer, apart: bool, what: &str) -> bool {
    match layer {
        Layer::Domain | Layer::Ports | Layer::Contract => true,
        Layer::App | Layer::State | Layer::Ui => apart && [NETWORK, SERVICE, DATA].contains(&what),
        Layer::Infra | Layer::Shell | Layer::Backend => false,
    }
}

/// What packages build against, by name. Versions of one package are taken together.
pub(super) type Packages = BTreeMap<String, BTreeSet<String>>;

/// The packages in the `Cargo.lock` of the workspace `root` is in; none when nothing was resolved yet. It
/// holds what any crate of the workspace asks for, so it says what a package may build against for one of them.
pub(super) fn resolved(root: &Path) -> Packages {
    let mut packages = Packages::new();
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let lock = root.ancestors().find_map(|dir| fs::read_to_string(dir.join("Cargo.lock")).ok()).unwrap_or_default();
    for package in lock.split("[[package]]").skip(1) {
        // `name = "x"`, and ` "x",` or ` "x 1.0.0",` for each dependency.
        let quoted = |line: &str| line.split('"').nth(1).and_then(|text| text.split(' ').next()).map(str::to_string);
        let Some(name) = package.lines().find(|line| line.starts_with("name = ")).and_then(quoted) else { continue };
        packages.entry(name).or_default().extend(package.lines().filter(|line| line.starts_with(" \"")).filter_map(quoted));
    }
    packages
}

/// The part of `resolved` that is built for the crate `name` alone, on some target. Another crate can turn on
/// a feature of a package they share, such as the database types of a decimal number. None when Cargo cannot say.
pub(super) fn built_for(root: &Path, name: &str, resolved: &Packages) -> Option<Packages> {
    let out = std::process::Command::new("cargo")
        .args(["tree", "--package", name, "--edges", "normal", "--target", "all", "--prefix", "none", "--format", "{p}"])
        .args(["--offline", "--locked"])
        .current_dir(root)
        .output()
        .ok()
        .filter(|out| out.status.success())?;
    let text = String::from_utf8_lossy(&out.stdout);
    let built: BTreeSet<&str> = text.lines().filter_map(|line| line.split(' ').next()).collect();
    let within = resolved.iter().filter(|(package, _)| built.contains(package.as_str()));
    let only = |used: &BTreeSet<String>| used.iter().filter(|to| built.contains(to.as_str())).cloned().collect();
    Some(within.map(|(package, used)| (package.clone(), only(used))).collect())
}

/// What each package behind the workspace at `root` says it is for, with the category that says it. None when
/// Cargo cannot say, because one of them is not on this computer.
pub(super) fn said(root: &Path) -> Option<BTreeMap<String, (&'static str, &'static str)>> {
    let out = std::process::Command::new("cargo")
        .args(["metadata", "--offline", "--locked", "--format-version", "1"])
        .current_dir(root)
        .output()
        .ok()
        .filter(|out| out.status.success())?;
    let metadata: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    let packages = metadata["packages"].as_array()?.iter();
    Some(packages.filter_map(|package| {
        let own: Vec<&str> = package["categories"].as_array()?.iter().filter_map(|category| category.as_str()).collect();
        let &(category, what) = CATEGORIES.iter().find(|(category, _)| own.contains(category))?;
        Some((package["name"].as_str()?.to_string(), (what, category)))
    }).collect())
}

/// What one crate with a layer may not reach.
pub(super) struct Reach<'a> {
    pub(super) layer: Layer,
    pub(super) apart: bool,
    /// See [`said`].
    pub(super) said: &'a BTreeMap<String, (&'static str, &'static str)>,
    /// The packages this crate's manifest calls plain, see [`PLAIN_KEY`].
    pub(super) plain: &'a BTreeSet<String>,
}

/// Where a manifest says that a package is harmless although its category or the beginning of its name says otherwise, and
/// why: `biblatex = "reads text, no database"`. It has no say over a package that is on a list by its whole name.
pub(super) const PLAIN_KEY: &str = "package.metadata.scion.plain.";

/// Something a layer may not have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Barred {
    pub(super) what: &'static str,
    /// Why it was taken for that, if it is on no list by its whole name.
    pub(super) guess: Option<String>,
}

impl Reach<'_> {
    /// Whether what is behind `package` is the framework's own affair: a crate that may use the framework has
    /// its network and its storage behind it, and what it does with those is seen in its source.
    pub(super) fn ends_at(&self, package: &str) -> bool {
        self.layer.may_use_framework() && outside_domain(package) == Some(FRAMEWORK_PART)
    }

    /// What `package` is, if this crate may not use it itself.
    pub(super) fn barred(&self, package: &str) -> Option<Barred> {
        let is_plain = self.plain.contains(package);
        let by_name = known(package).and_then(|(what, known)| {
            // Everything that begins like a binding to a platform is one: `objc2-ui-kit`.
            let is_guess = what != PLATFORM && known != package.replace('_', "-");
            let guess = is_guess.then(|| format!("begins like `{known}`"));
            (!is_guess || !is_plain).then_some(Barred { what, guess })
        });
        let by_category = || {
            let &(what, category) = self.said.get(package).filter(|_| !is_plain)?;
            Some(Barred { what, guess: Some(format!("puts itself in the category `{category}`")) })
        };
        by_name.or_else(by_category).filter(|found| is_barred(self.layer, self.apart, found.what))
    }

    /// The shortest way in `packages` from `from` to one that this crate may not use. Bindings to a platform do
    /// not count: a clock or a random number needs them on some target.
    pub(super) fn hidden_in(&self, packages: &Packages, from: &str) -> Option<(Vec<String>, Barred)> {
        let mut seen = BTreeSet::from([from.to_string()]);
        let mut ways = VecDeque::from([vec![from.to_string()]]);
        while let Some(way) = ways.pop_front() {
            for to in packages.get(way.last()?).into_iter().flatten() {
                if !seen.insert(to.clone()) || self.ends_at(to) {
                    continue;
                }
                let way: Vec<String> = way.iter().chain([to]).cloned().collect();
                match self.barred(to) {
                    Some(found) if found.what != PLATFORM => return Some((way, found)),
                    _ => ways.push_back(way),
                }
            }
        }
        None
    }
}
