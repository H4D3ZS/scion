//! The embedded 151-entry plugin catalog (`catalog.toml`), its hand-written TOML-subset
//! parser, and search.

use std::fmt;
use std::str::FromStr;
use std::sync::OnceLock;

use scion_platform::http::HttpMethod;
use scion_platform::plugin_bridge::{DEADLINE_MS, Flow};

use crate::client::BUILT_IN;
use serde::{Serialize, Serializer};

const CATALOG_TOML: &str = include_str!("../catalog.toml");

/// How a plugin reaches its service, and what it adds to the app binary.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PluginTier {
    /// Pure Rust over `scion_platform::http::Api`.
    TierA,
    /// Operating-system framework behind the `PluginClient` seam.
    TierB,
    /// Third-party native artifact (`.xcframework` / `.aar`).
    TierC,
}

impl PluginTier {
    /// The tier letter.
    pub fn letter(self) -> &'static str {
        match self {
            Self::TierA => "A",
            Self::TierB => "B",
            Self::TierC => "C",
        }
    }

    /// Third-party binary overhead added to the app.
    pub fn overhead(self) -> &'static str {
        match self {
            Self::TierA | Self::TierB => "0 KB",
            Self::TierC => "Native Artifact",
        }
    }
}

impl fmt::Display for PluginTier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.letter())
    }
}

impl FromStr for PluginTier {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "a" => Ok(Self::TierA),
            "b" => Ok(Self::TierB),
            "c" => Ok(Self::TierC),
            _ => Err(format!("unknown tier '{s}' (expected a, b or c)")),
        }
    }
}

impl Serialize for PluginTier {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.letter())
    }
}

/// Catalog category.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    /// Payments and subscriptions.
    Payments,
    /// Sign-in and identity.
    Auth,
    /// Databases and backends.
    Backend,
    /// Push and in-app messaging.
    Messaging,
    /// Analytics, crash reporting and feature flags.
    Analytics,
    /// Maps and location.
    Maps,
    /// Camera, audio, video and files.
    Media,
    /// On-device machine learning.
    Ai,
    /// Real-time calls and chat.
    Rtc,
    /// Attribution, links and store growth.
    Growth,
    /// Sensors, storage and device features.
    Hardware,
    /// Ads, consent and attestation.
    Compliance,
    /// Controls of a design system, drawn by its own library.
    Ui,
}

impl Category {
    /// Every category, in catalog order.
    pub const ALL: [Self; 13] = [
        Self::Payments,
        Self::Auth,
        Self::Backend,
        Self::Messaging,
        Self::Analytics,
        Self::Maps,
        Self::Media,
        Self::Ai,
        Self::Rtc,
        Self::Growth,
        Self::Hardware,
        Self::Compliance,
        Self::Ui,
    ];

    /// The catalog spelling, such as `"payments"`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Payments => "payments",
            Self::Auth => "auth",
            Self::Backend => "backend",
            Self::Messaging => "messaging",
            Self::Analytics => "analytics",
            Self::Maps => "maps",
            Self::Media => "media",
            Self::Ai => "ai",
            Self::Rtc => "rtc",
            Self::Growth => "growth",
            Self::Hardware => "hardware",
            Self::Compliance => "compliance",
            Self::Ui => "ui",
        }
    }
}

impl fmt::Display for Category {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Category {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|c| c.as_str().eq_ignore_ascii_case(s))
            .ok_or_else(|| {
                format!(
                    "unknown category '{s}' (expected one of: {})",
                    Self::ALL.map(Self::as_str).join(", ")
                )
            })
    }
}

/// Platforms a plugin supports.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Platforms {
    /// iOS and iPadOS.
    pub ios: bool,
    /// Android.
    pub android: bool,
    /// Browser preview.
    pub web: bool,
}

impl fmt::Display for Platforms {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<&str> = [
            (self.ios, "ios"),
            (self.android, "android"),
            (self.web, "web"),
        ]
        .into_iter()
        .filter_map(|(on, name)| on.then_some(name))
        .collect();
        f.write_str(&names.join(", "))
    }
}

/// Value of an `Info.plist` or entitlements key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum PlistValue {
    /// `<true/>` or `<false/>`.
    Bool(bool),
    /// `<string>`.
    Text(String),
    /// `<array>` of strings.
    List(Vec<String>),
}

impl fmt::Display for PlistValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bool(value) => write!(f, "{value}"),
            Self::Text(value) => f.write_str(value),
            Self::List(items) => write!(f, "[{}]", items.join(", ")),
        }
    }
}

/// One `Info.plist` or entitlements entry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PlistEntry {
    /// Property list key.
    pub key: String,
    /// Property list value.
    pub value: PlistValue,
}

impl PlistEntry {
    fn parse(raw: &str) -> Result<Self, String> {
        let (key, value) = raw
            .split_once('=')
            .ok_or_else(|| format!("expected KEY=value, got '{raw}'"))?;
        if key.is_empty() || value.trim().is_empty() {
            return Err(format!("empty key or value in '{raw}'"));
        }
        let value = match value {
            "true" => PlistValue::Bool(true),
            "false" => PlistValue::Bool(false),
            _ => match value.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
                Some(list) => PlistValue::List(
                    list.split(',')
                        .map(|item| item.trim().to_string())
                        .collect(),
                ),
                None => PlistValue::Text(value.to_string()),
            },
        };
        Ok(Self {
            key: key.to_string(),
            value,
        })
    }
}

/// How a Tier A operation encodes its body and returns its response.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    /// JSON body and response.
    Json,
    /// Form-encoded body, JSON response.
    Form,
    /// Plain-text body and response.
    Text,
    /// Raw bytes and headers in.
    Raw,
}

/// How an operation is invoked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OperationKind {
    /// Tier A HTTP request.
    Http {
        /// HTTP method.
        method: HttpMethod,
        /// Path template relative to the base URL; `{name}` is an argument, `{NAME}` a secret.
        path: String,
        /// Body and response encoding.
        encoding: Encoding,
        /// `true` when the method returns the whole `HttpResponse`, headers included.
        full: bool,
        /// `true` when undelivered events go to the offline queue.
        queued: bool,
    },
    /// Tier B or C one-shot native call without types: JSON in, JSON out, on a thread that waits.
    Call,
    /// Tier B or C native event stream without types.
    Stream,
    /// Tier B or C call or stream whose arguments and answer have types.
    Typed(Signature),
    /// A permission the plugin can report and ask for.
    Permission {
        /// The `Info.plist` keys with its texts. iOS ends an app that asks without one.
        ios: Vec<String>,
        /// The Android permissions behind it.
        android: Vec<String>,
    },
    /// A native view the plugin can make.
    View,
    /// Something the plugin is told about the app: one of [`HOOKS`].
    Hook,
}

/// What a plugin can be told about the app.
pub const HOOKS: [&str; 5] = ["launch", "foreground", "inactive", "background", "low_memory"];

/// The types of a native method, and how it is called.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signature {
    /// A stream of events, or one answer.
    pub stream: bool,
    /// Whether the adapter is called on the main thread.
    pub main: bool,
    /// How long to wait for the answer; `None` for one a person gives.
    pub deadline_ms: Option<u64>,
    /// What a stream may lose.
    pub flow: Flow,
    /// The arguments.
    pub args: Vec<TypedField>,
    /// The fields of the answer or of each event; empty for `nothing`.
    pub returns: Vec<TypedField>,
}

/// An argument, or a field of an answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypedField {
    /// `snake_case` name.
    pub name: String,
    /// Its type.
    pub kind: FieldKind,
    /// A list of them.
    pub list: bool,
    /// It may be absent.
    pub optional: bool,
}

/// The types a value can have on the way between the two halves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    /// Text.
    Text,
    /// A whole number.
    Int,
    /// A number.
    Float,
    /// Yes or no.
    Bool,
    /// Bytes; base64 on the wire.
    Bytes,
    /// Anything, for what has a schema of its own.
    Json,
}

impl FieldKind {
    const ALL: [Self; 6] = [Self::Text, Self::Int, Self::Float, Self::Bool, Self::Bytes, Self::Json];

    /// The word for it in a signature.
    pub fn word(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Int => "int",
            Self::Float => "float",
            Self::Bool => "bool",
            Self::Bytes => "bytes",
            Self::Json => "json",
        }
    }
}

impl TypedField {
    fn parse(raw: &str) -> Result<Self, String> {
        let malformed = || format!("malformed field '{raw}' (expected name:type, as in `level:float?` or `ids:text[]`)");
        let (name, kind) = raw.split_once(':').ok_or_else(malformed)?;
        let (kind, optional) = kind.strip_suffix('?').map_or((kind, false), |kind| (kind, true));
        let (kind, list) = kind.strip_suffix("[]").map_or((kind, false), |kind| (kind, true));
        let kind = FieldKind::ALL.into_iter().find(|known| known.word() == kind).ok_or_else(malformed)?;
        if name.is_empty() || (list && optional) {
            return Err(malformed());
        }
        Ok(Self { name: name.to_string(), kind, list, optional })
    }
}

impl fmt::Display for TypedField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let suffix = if self.list { "[]" } else if self.optional { "?" } else { "" };
        write!(f, "{}:{}{suffix}", self.name, self.kind.word())
    }
}

impl Signature {
    /// Reads what follows `name call` or `name stream`: `[main] [latest] [deadline=..] arg:type.. ->
    /// field:type..`.
    fn parse(stream: bool, words: &[&str], raw: &str) -> Result<Self, String> {
        let arrow = words.iter().position(|word| *word == "->");
        let arrow = arrow.ok_or_else(|| format!("'{raw}' has arguments and no '->' (use '-> nothing')"))?;
        let mut signature = Self {
            stream,
            main: false,
            deadline_ms: Some(DEADLINE_MS),
            flow: Flow::Ordered,
            args: Vec::new(),
            returns: Vec::new(),
        };
        for word in &words[..arrow] {
            match (*word, word.strip_prefix("deadline=")) {
                ("main", _) => signature.main = true,
                ("ordered", _) if stream => signature.flow = Flow::Ordered,
                ("latest", _) if stream => signature.flow = Flow::Latest,
                ("samples", _) if stream => signature.flow = Flow::Samples,
                (_, Some("none")) if !stream => signature.deadline_ms = None,
                (_, Some(ms)) if !stream => {
                    let ms = ms.parse().map_err(|_| format!("'{word}' in '{raw}' is no number of milliseconds"))?;
                    signature.deadline_ms = Some(ms);
                }
                _ => signature.args.push(TypedField::parse(word)?),
            }
        }
        match &words[arrow + 1..] {
            ["nothing"] => {}
            [] => return Err(format!("nothing follows '->' in '{raw}' (use 'nothing')")),
            fields => signature.returns = fields.iter().map(|field| TypedField::parse(field)).collect::<Result<_, _>>()?,
        }
        if stream && signature.returns.is_empty() {
            return Err(format!("the events of '{raw}' carry nothing"));
        }
        Ok(signature)
    }
}

/// One operation the generated plugin exposes as a method.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Operation {
    /// `snake_case` method name.
    pub name: String,
    /// How the method is invoked.
    pub kind: OperationKind,
}

impl Operation {
    /// Reads one line of `operations`, for an entry of `tier`.
    pub fn parse(raw: &str, tier: PluginTier) -> Result<Self, String> {
        let words: Vec<&str> = raw.split_whitespace().collect();
        let kind = match (tier, &words[..]) {
            (PluginTier::TierA, [_, method, path, rest @ ..]) if path.starts_with('/') => {
                let method = match *method {
                    "GET" => HttpMethod::Get,
                    "POST" => HttpMethod::Post,
                    "PUT" => HttpMethod::Put,
                    "PATCH" => HttpMethod::Patch,
                    "DELETE" => HttpMethod::Delete,
                    "HEAD" => HttpMethod::Head,
                    other => return Err(format!("unknown HTTP method '{other}' in '{raw}'")),
                };
                let (encoding, modifiers) = match rest {
                    ["form", more @ ..] => (Encoding::Form, more),
                    ["text", more @ ..] => (Encoding::Text, more),
                    ["raw"] => (Encoding::Raw, &[][..]),
                    more => (Encoding::Json, more),
                };
                let (full, queued) = match modifiers {
                    [] => (encoding == Encoding::Raw, false),
                    ["full"] => (true, false),
                    ["queued"] if method == HttpMethod::Post && encoding != Encoding::Form => {
                        (false, true)
                    }
                    _ => return Err(format!("unknown encoding in '{raw}'")),
                };
                OperationKind::Http {
                    method,
                    path: (*path).to_string(),
                    encoding,
                    full,
                    queued,
                }
            }
            (PluginTier::TierB | PluginTier::TierC, [_, "call"]) => OperationKind::Call,
            (PluginTier::TierB | PluginTier::TierC, [_, "stream"]) => OperationKind::Stream,
            (PluginTier::TierB | PluginTier::TierC, [_, kind @ ("call" | "stream"), rest @ ..]) => {
                OperationKind::Typed(Signature::parse(*kind == "stream", rest, raw)?)
            }
            (PluginTier::TierB | PluginTier::TierC, [_, "permission", rest @ ..]) if !rest.is_empty() => {
                let (android, ios) = rest.iter().map(|word| (*word).to_string()).partition(|word| word.contains('.'));
                OperationKind::Permission { ios, android }
            }
            (PluginTier::TierB | PluginTier::TierC, [_, "view"]) => OperationKind::View,
            (PluginTier::TierB | PluginTier::TierC, [name, "hook"]) if HOOKS.contains(name) => OperationKind::Hook,
            _ => return Err(format!("malformed operation '{raw}'")),
        };
        Ok(Self {
            name: words[0].to_string(),
            kind,
        })
    }

    /// The line of the method table that both halves of the plugin carry, or `None` for what is no
    /// native method. How long to wait and on which thread is the app's side alone, and not in it.
    pub fn signature(&self) -> Option<String> {
        let mut line = match &self.kind {
            OperationKind::Call => return Some(format!("{} call", self.name)),
            OperationKind::Stream => return Some(format!("{} stream", self.name)),
            OperationKind::Typed(signature) => {
                format!("{} {}", self.name, if signature.stream { "stream" } else { "call" })
            }
            _ => return None,
        };
        let OperationKind::Typed(signature) = &self.kind else { return Some(line) };
        for arg in &signature.args {
            line += &format!(" {arg}");
        }
        line += " ->";
        if signature.returns.is_empty() {
            line += " nothing";
        }
        for field in &signature.returns {
            line += &format!(" {field}");
        }
        Some(line)
    }
}

impl Serialize for Operation {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.name)
    }
}

/// Authentication rule for a Tier A plugin; templates hold `{SECRET_NAME}` placeholders.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuthSpec {
    /// Request header.
    Header {
        /// Header name.
        name: String,
        /// Value template.
        template: String,
    },
    /// HTTP Basic credentials.
    Basic {
        /// `user:password` template.
        template: String,
    },
    /// Query parameter.
    Query {
        /// Parameter name.
        name: String,
        /// Value template.
        template: String,
    },
    /// Body field.
    Body {
        /// Field name.
        name: String,
        /// Value template.
        template: String,
    },
}

impl AuthSpec {
    fn parse(raw: &str) -> Result<Self, String> {
        let malformed = || format!("malformed auth rule '{raw}'");
        let (kind, rest) = raw.split_once(' ').ok_or_else(malformed)?;
        if kind == "basic" {
            return Ok(Self::Basic {
                template: rest.to_string(),
            });
        }
        let (name, template) = rest.split_once(' ').ok_or_else(malformed)?;
        let (name, template) = (name.to_string(), template.to_string());
        match kind {
            "header" => Ok(Self::Header { name, template }),
            "query" => Ok(Self::Query { name, template }),
            "body" => Ok(Self::Body { name, template }),
            _ => Err(malformed()),
        }
    }
}

/// Something that is wrong with an entry. An adapter written from it would inherit the mistake.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Defect {
    /// It is something to look at, and its contract declares no native view.
    NoView,
    /// It names a push service. The provisioning profile decides which one an app is signed for, so a plugin
    /// only asks for push, with `aps-environment=development`, and the signer writes the one that is right.
    PushEnvironment,
    /// It reads `FIREBASE_API_KEY` as a secret at run time. It is no secret, and Firebase starts on
    /// Android before Rust could hand it over.
    FirebaseKey,
    /// Its Android library needs a newer system than Scion's lowest.
    MinSdk,
    /// It needs a vendor's library and names none: the coordinates were never looked up.
    Coordinates,
}

impl Defect {
    /// Every defect, in the order they are reported.
    pub const ALL: [Self; 5] = [Self::NoView, Self::PushEnvironment, Self::FirebaseKey, Self::MinSdk, Self::Coordinates];

    /// The word for it in `catalog.toml` and in `--json`.
    pub const fn key(self) -> &'static str {
        match self {
            Self::NoView => "no-view",
            Self::PushEnvironment => "push-environment",
            Self::FirebaseKey => "firebase-key",
            Self::MinSdk => "min-sdk",
            Self::Coordinates => "coordinates",
        }
    }

    /// What is wrong, for the person who is about to write an adapter from the entry.
    pub const fn text(self) -> &'static str {
        match self {
            Self::NoView => "it is something to look at, and the entry declares no native view: there are calls and nothing to show",
            Self::PushEnvironment => {
                "the entry names a push service; the provisioning profile decides which one, and a plugin only asks for \
                 push, with `aps-environment=development`"
            }
            Self::FirebaseKey => {
                "the entry reads FIREBASE_API_KEY as a secret at run time; it is no secret, and Firebase starts on \
                 Android before Rust could hand it over"
            }
            Self::MinSdk => "its Android library needs a newer Android than the lowest Scion supports (API 24)",
            Self::Coordinates => "it needs the vendor's library and names none: the coordinates were never looked up",
        }
    }

    /// Whether the catalogue has to say it. The others are read from the entry, so they cannot go stale.
    const fn is_declared(self) -> bool {
        matches!(self, Self::NoView | Self::MinSdk | Self::Coordinates)
    }
}

/// A phone that a plugin can have a native half for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Phone {
    /// iOS.
    Ios,
    /// Android.
    Android,
}

impl Phone {
    /// The word for it in `catalog.toml` and in `scion-plugin.toml`.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Ios => "ios",
            Self::Android => "android",
        }
    }

    /// Its name.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Ios => "iOS",
            Self::Android => "Android",
        }
    }
}

/// Where a native half ran. Only [`Place::Phone`] is the real thing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    /// UIKit on a Mac (Catalyst).
    Mac,
    /// The iOS Simulator.
    Simulator,
    /// The Android emulator.
    Emulator,
    /// A phone.
    Phone,
}

impl Place {
    /// Those that `phone`'s half can run on.
    const fn of(phone: Phone) -> &'static [Self] {
        match phone {
            Phone::Ios => &[Self::Mac, Self::Simulator, Self::Phone],
            Phone::Android => &[Self::Emulator, Self::Phone],
        }
    }

    /// The word for it in `catalog.toml`.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Mac => "mac",
            Self::Simulator => "simulator",
            Self::Emulator => "emulator",
            Self::Phone => "phone",
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Mac => "a Mac",
            Self::Simulator => "the iOS Simulator",
            Self::Emulator => "the Android emulator",
            Self::Phone => "a phone",
        }
    }
}

/// One line of `ran_on`: the half for a phone, where it ran, and where that is written down.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    /// Whose half it is.
    pub phone: Phone,
    /// Where it ran.
    pub places: Vec<Place>,
    /// Where the evidence is.
    pub evidence: String,
}

impl Run {
    /// Reads `ios mac+simulator docs/evidence.md`.
    fn parse(text: &str) -> Result<Self, String> {
        let wrong = || format!("'{text}' is not \"ios\" or \"android\", where it ran (mac, simulator, emulator or phone, joined by +) and where the evidence is");
        let [phone, places, evidence] = text.split_whitespace().collect::<Vec<_>>()[..] else { return Err(wrong()) };
        let phone = [Phone::Ios, Phone::Android].into_iter().find(|it| it.key() == phone).ok_or_else(wrong)?;
        let mut found = Vec::new();
        for word in places.split('+') {
            let place = Place::of(phone).iter().find(|it| it.key() == word && !found.contains(*it));
            found.push(*place.ok_or_else(wrong)?);
        }
        Ok(Self { phone, places: found, evidence: evidence.to_string() })
    }

    fn was_on_a_phone(&self) -> bool {
        self.places.contains(&Place::Phone)
    }
}

/// Written by hand in `plugins/` of Scion, with a native half: `scion plugin add` takes them from there and generates nothing.
const WITH_SCION: [&str; 5] = ["storekit2", "play-billing", "revenuecat", "fcm", "material-expressive"];

/// What the catalogue says of an entry beyond its other fields: each is a line of `catalog.toml`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Caveats {
    /// `delegated_to`: the part of the framework that does this already.
    pub delegated_to: Option<String>,
    /// `unsupported`: what it needs that no Scion build makes.
    pub unsupported: Option<String>,
    /// `defects`: those that cannot be read from the entry.
    pub defects: Vec<Defect>,
    /// `verified`: where the evidence is that an HTTP client ran against the real service.
    pub verified: Option<String>,
    /// `ran_on`: the same for a native half, phone by phone and with the places. What ran on one says nothing of the
    /// other, and what ran on a simulator says little of a phone.
    pub ran_on: Vec<Run>,
    /// `note`: what somebody should know before choosing it, and no other field says.
    pub note: Option<String>,
}

/// How far an entry is from a plugin that works. Every entry has exactly one, and it is never assumed:
/// what nobody has run is not [`Standing::Verified`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standing {
    /// It ran against the real service, or on a phone of every kind it is for, and the evidence is on record.
    Verified {
        /// Where the evidence is.
        evidence: String,
    },
    /// Every call of it ran, and not on every phone it is for: on a simulator, an emulator or a Mac, or on one phone
    /// of the two.
    Ran {
        /// Where, with the evidence.
        runs: Vec<Run>,
        /// The one it is for as well, on which not every call of it ran, or none.
        not_on: Option<Phone>,
    },
    /// It is written and works as far as it was tried: an HTTP client against a mock that the same generator
    /// writes, a native half that both hosts bring, or one that compiles. Nobody has run it against the real thing.
    Partial,
    /// The entry itself is wrong.
    Defective(Vec<Defect>),
    /// The contract is there, and nobody has written the native half.
    Missing,
    /// The framework has it. A second implementation would only stay without an adapter.
    Delegated {
        /// The module of the framework, such as `sdk::camera`.
        to: String,
    },
    /// It needs something that no Scion build makes.
    Unsupported {
        /// What it needs.
        why: String,
    },
}

impl Standing {
    /// The word for it in listings and in `--json`.
    pub const fn key(&self) -> &'static str {
        match self {
            Self::Verified { .. } => "verified",
            Self::Ran { not_on: None, .. } => "ran",
            Self::Ran { not_on: Some(Phone::Ios), .. } => "ran-android",
            Self::Ran { not_on: Some(Phone::Android), .. } => "ran-ios",
            Self::Partial => "partial",
            Self::Defective(_) => "defective",
            Self::Missing => "missing",
            Self::Delegated { .. } => "delegated",
            Self::Unsupported { .. } => "unsupported",
        }
    }

    /// Whether `scion plugin add` generates it. What the framework has, and what cannot be built, is
    /// refused with the reason: a generated crate would look like a plugin and could never be one.
    pub const fn can_be_added(&self) -> bool {
        !matches!(self, Self::Delegated { .. } | Self::Unsupported { .. })
    }

    /// One sentence for a person.
    pub fn text(&self) -> String {
        match self {
            Self::Verified { evidence } => format!("verified: it ran on a phone or against the service ({evidence})"),
            Self::Ran { runs, not_on } => {
                let one = |run: &Run| {
                    let places: Vec<&str> = run.places.iter().map(|place| place.name()).collect();
                    let phone = if run.was_on_a_phone() { "" } else { " and on no phone" };
                    format!("the {} half on {}{phone} ({})", run.phone.name(), places.join(" and "), run.evidence)
                };
                let runs: Vec<String> = runs.iter().map(one).collect();
                let off = not_on.map(|phone| format!("; on {} not every call of it has run", phone.name())).unwrap_or_default();
                format!("ran: {}{off}", runs.join(", "))
            }
            Self::Partial => "partial: it is written and was tried against a generated mock, and not all of it has run against the real thing".to_string(),
            Self::Defective(defects) => {
                let what: Vec<&str> = defects.iter().map(|defect| defect.key()).collect();
                format!("defective ({}): the entry itself is wrong, and an adapter would inherit it", what.join(", "))
            }
            Self::Missing => "missing: the contract is there and nobody has written the native half".to_string(),
            Self::Delegated { to } => format!("delegated: Scion has this as `{to}`"),
            Self::Unsupported { why } => format!("unsupported: {why}"),
        }
    }
}

/// One plugin in the catalog.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PluginEntry {
    /// Unique identifier, such as `"paymongo"`.
    pub slug: String,
    /// Display name.
    pub name: String,
    /// Category.
    pub category: Category,
    /// Integration tier.
    pub tier: PluginTier,
    /// One-line description.
    pub summary: String,
    /// Supported platforms.
    pub platforms: Platforms,
    /// Frameworks or Swift modules linked on iOS.
    pub ios_frameworks: Vec<String>,
    /// `Info.plist` entries.
    pub ios_plist_keys: Vec<PlistEntry>,
    /// Entitlements.
    pub ios_entitlements: Vec<PlistEntry>,
    /// `<uses-permission>` names.
    pub android_permissions: Vec<String>,
    /// Maven coordinates.
    pub android_maven_deps: Vec<String>,
    /// The lowest Android its library runs on, when that is not Scion's own lowest.
    pub android_min_sdk: Option<u32>,
    /// XML fragments for the manifest's `<application>` element.
    pub android_components: Vec<String>,
    /// `SecureStorage` keys the plugin reads.
    pub env_secrets: Vec<String>,
    /// The subset of `env_secrets` the plugin can start without, such as a token that its own
    /// sign-in operation obtains.
    pub optional_secrets: Vec<String>,
    /// Tier A base URL; empty when the service is per-tenant.
    pub base_url: String,
    /// Tier A authentication.
    #[serde(skip)]
    pub auth: Vec<AuthSpec>,
    /// Methods on the generated plugin.
    pub operations: Vec<Operation>,
    /// Copy-paste Rust example.
    pub quickstart_snippet: String,
    /// What the catalogue says of it beyond the fields above. [`Self::standing`] is the answer.
    #[serde(skip)]
    pub caveats: Caveats,
}

impl PluginEntry {
    /// Generated crate name, such as `"scion-plugin-paymongo"`.
    pub fn crate_name(&self) -> String {
        format!("scion-plugin-{}", self.slug)
    }

    /// The secrets that must be in `SecureStorage` before the plugin can start.
    pub fn required_secrets(&self) -> impl Iterator<Item = &String> {
        self.env_secrets
            .iter()
            .filter(|key| !self.optional_secrets.contains(key))
    }

    /// What is wrong with the entry: what the catalogue says, and what its own fields show.
    pub fn defects(&self) -> Vec<Defect> {
        let asks = PlistValue::Text("development".to_string());
        let sets_push = self.ios_entitlements.iter().any(|entry| entry.key == "aps-environment" && entry.value != asks);
        let firebase = self.tier != PluginTier::TierA && self.env_secrets.iter().any(|key| key == "FIREBASE_API_KEY");
        Defect::ALL
            .into_iter()
            .filter(|defect| match defect {
                Defect::PushEnvironment => sets_push,
                Defect::FirebaseKey => firebase,
                declared => self.caveats.defects.contains(declared),
            })
            .collect()
    }

    /// How far the entry is from a plugin that works.
    ///
    /// What cannot be built comes first and what the framework has second: neither is helped by an
    /// adapter. A defect outranks evidence, because the evidence is of something that was wrong.
    pub fn standing(&self) -> Standing {
        let defects = self.defects();
        if let Some(why) = &self.caveats.unsupported {
            Standing::Unsupported { why: why.clone() }
        } else if let Some(to) = &self.caveats.delegated_to {
            Standing::Delegated { to: to.clone() }
        } else if !defects.is_empty() {
            Standing::Defective(defects)
        } else if let Some(evidence) = &self.caveats.verified {
            Standing::Verified { evidence: evidence.clone() }
        } else if let Some(standing) = self.ran() {
            standing
        } else if self.tier == PluginTier::TierA || self.slug == BUILT_IN || WITH_SCION.contains(&self.slug.as_str()) || crate::generator::is_written(self) {
            Standing::Partial
        } else {
            Standing::Missing
        }
    }

    /// The phones that it is for.
    fn phones(&self) -> impl Iterator<Item = Phone> {
        let phones = [(self.platforms.ios, Phone::Ios), (self.platforms.android, Phone::Android)];
        phones.into_iter().filter_map(|(on, phone)| on.then_some(phone))
    }

    /// What the evidence phone by phone comes to. It is [`Standing::Verified`] when each half ran on a phone.
    fn ran(&self) -> Option<Standing> {
        let runs = &self.caveats.ran_on;
        if runs.is_empty() {
            return None;
        }
        let not_on = self.phones().find(|phone| runs.iter().all(|run| run.phone != *phone));
        Some(if not_on.is_none() && runs.iter().all(Run::was_on_a_phone) {
            let evidence: Vec<&str> = runs.iter().map(|run| run.evidence.as_str()).collect();
            Standing::Verified { evidence: evidence.join(", ") }
        } else {
            Standing::Ran { runs: runs.clone(), not_on }
        })
    }

    /// Whether the native methods have types, and the plugin therefore the client that is awaited.
    pub fn is_typed(&self) -> bool {
        self.operations.iter().any(|op| matches!(op.kind, OperationKind::Typed(_)))
    }

    /// What the parser of one operation cannot see: that they fit each other and the rest of the entry.
    ///
    /// # Errors
    /// What does not fit.
    pub fn check_operations(&self) -> Result<(), String> {
        let untyped = |op: &&Operation| matches!(op.kind, OperationKind::Call | OperationKind::Stream);
        if self.is_typed() && let Some(op) = self.operations.iter().find(untyped) {
            return Err(format!("'{}' has no types and others have; give it '->' too", op.name));
        }
        for op in &self.operations {
            match &op.kind {
                OperationKind::Permission { .. } | OperationKind::View | OperationKind::Hook if !self.is_typed() => {
                    return Err(format!("'{}' needs an entry whose methods have types", op.name));
                }
                OperationKind::Permission { ios, android } => {
                    let plist = |key: &&String| !self.ios_plist_keys.iter().any(|entry| entry.key == **key);
                    let manifest = |name: &&String| !self.android_permissions.contains(name);
                    if let Some(missing) = ios.iter().find(plist).or_else(|| android.iter().find(manifest)) {
                        return Err(format!("permission '{}' names '{missing}', which the entry does not declare", op.name));
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// A caveat that the rest of the entry contradicts was true once and is stale now.
    fn check_caveats(&self) -> Result<(), String> {
        let has_view = self.operations.iter().any(|op| op.kind == OperationKind::View);
        if has_view && self.caveats.defects.contains(&Defect::NoView) {
            return Err("'no-view' is listed and the entry declares a view".to_string());
        }
        if self.caveats.defects.contains(&Defect::Coordinates) && !self.android_maven_deps.is_empty() {
            return Err("'coordinates' is listed and the entry names a library".to_string());
        }
        let http = self.tier == PluginTier::TierA;
        if self.caveats.verified.is_some() && !http {
            return Err("a native half runs phone by phone: write ran_on = [\"android emulator docs/..\"]".to_string());
        }
        if http && !self.caveats.ran_on.is_empty() {
            return Err("an HTTP entry has no native half to run on a phone: write 'verified'".to_string());
        }
        if let Some(run) = self.caveats.ran_on.iter().find(|run| self.phones().all(|phone| phone != run.phone)) {
            return Err(format!("it ran on {}, which the entry is not for", run.phone.key()));
        }
        if self.caveats.delegated_to.is_some() && self.caveats.unsupported.is_some() {
            return Err("an entry is delegated or unsupported, not both".to_string());
        }
        if self.tier == PluginTier::TierA && (self.caveats.delegated_to.is_some() || self.caveats.unsupported.is_some()) {
            return Err("an HTTP entry needs nothing from the framework or the build".to_string());
        }
        Ok(())
    }

    /// Relevance of this entry to a lowercase search `term` (`0` is no match).
    fn score(&self, term: &str) -> u32 {
        if self.slug == term {
            return 100;
        }
        if self.slug.starts_with(term) {
            return 60;
        }
        if self.slug.contains(term) || self.name.to_lowercase().contains(term) {
            return 40;
        }
        if self.category.as_str() == term {
            return 30;
        }
        if self.summary.to_lowercase().contains(term) {
            return 20;
        }
        let keywords = self
            .ios_frameworks
            .iter()
            .chain(self.ios_plist_keys.iter().map(|entry| &entry.key))
            .chain(&self.android_permissions)
            .chain(&self.android_maven_deps)
            .chain(&self.env_secrets);
        let operations = self.operations.iter().map(|op| &op.name);
        if keywords
            .chain(operations)
            .any(|keyword| keyword.to_lowercase().contains(term))
        {
            return 5;
        }
        0
    }
}

/// Error parsing a catalog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogError {
    /// 1-based line number.
    pub line: usize,
    /// What went wrong.
    pub message: String,
}

impl fmt::Display for CatalogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "plugin catalog line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for CatalogError {}

/// Parsed, searchable plugin catalog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginCatalog {
    entries: Vec<PluginEntry>,
}

impl PluginCatalog {
    /// The catalog embedded at compile time.
    pub fn builtin() -> Result<&'static Self, CatalogError> {
        static BUILTIN: OnceLock<Result<PluginCatalog, CatalogError>> = OnceLock::new();
        BUILTIN
            .get_or_init(|| Self::parse(CATALOG_TOML))
            .as_ref()
            .map_err(Clone::clone)
    }

    /// Parses catalog TOML, rejecting unknown keys, malformed values and duplicate slugs.
    pub fn parse(src: &str) -> Result<Self, CatalogError> {
        let mut entries: Vec<PluginEntry> = Vec::new();
        for table in parse_tables(src)? {
            let line = table.line;
            let entry = table
                .into_entry()
                .map_err(|message| CatalogError { line, message })?;
            if entries.iter().any(|e| e.slug == entry.slug) {
                return Err(CatalogError {
                    line,
                    message: format!("duplicate slug '{}'", entry.slug),
                });
            }
            entries.push(entry);
        }
        Ok(Self { entries })
    }

    /// Every entry, in catalog order.
    pub fn entries(&self) -> &[PluginEntry] {
        &self.entries
    }

    /// Returns the entry called `slug`.
    pub fn get(&self, slug: &str) -> Option<&PluginEntry> {
        self.entries.iter().find(|e| e.slug == slug)
    }

    /// Returns entries matching every word of `query`, most relevant first. An empty query matches
    /// everything.
    pub fn search(&self, query: &str) -> Vec<&PluginEntry> {
        let query = query.to_lowercase();
        let terms: Vec<&str> = query.split_whitespace().collect();
        let phrase = terms.join(" ");
        let mut scored: Vec<(u32, &PluginEntry)> = self
            .entries
            .iter()
            .filter_map(|entry| {
                let mut total = 0;
                for term in &terms {
                    let score = entry.score(term);
                    if score == 0 {
                        return None;
                    }
                    total += score;
                }
                // "face id" ranks Face ID above Facebook, which merely contains both words.
                let mentions_phrase = entry.name.to_lowercase().contains(&phrase)
                    || entry.summary.to_lowercase().contains(&phrase);
                if terms.len() > 1 && mentions_phrase {
                    total += 100;
                }
                Some((total, entry))
            })
            .collect();
        // A stable sort keeps catalog order between equally relevant entries.
        scored.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        scored.into_iter().map(|(_, entry)| entry).collect()
    }

    /// Returns every entry in `category`.
    pub fn by_category(&self, category: Category) -> Vec<&PluginEntry> {
        self.entries
            .iter()
            .filter(|e| e.category == category)
            .collect()
    }

    /// Returns every entry in `tier`.
    pub fn by_tier(&self, tier: PluginTier) -> Vec<&PluginEntry> {
        self.entries.iter().filter(|e| e.tier == tier).collect()
    }
}

// ---------------------------------------------------------------------------
// TOML subset: `[[plugin]]` tables of basic strings, single-line string arrays and multi-line
// `'''` literals.
// ---------------------------------------------------------------------------

#[derive(Debug)]
enum Field {
    Text(String),
    List(Vec<String>),
}

#[derive(Debug)]
struct Table {
    line: usize,
    fields: Vec<(String, Field)>,
}

impl Table {
    fn take(&mut self, key: &str) -> Option<Field> {
        let index = self.fields.iter().position(|(k, _)| k == key)?;
        Some(self.fields.remove(index).1)
    }

    fn text(&mut self, key: &str) -> Result<String, String> {
        match self.take(key) {
            Some(Field::Text(text)) => Ok(text),
            Some(Field::List(_)) => Err(format!("'{key}' must be a string")),
            None => Err(format!("missing '{key}'")),
        }
    }

    fn required(&mut self, key: &str) -> Result<String, String> {
        let text = self.text(key)?;
        if text.trim().is_empty() {
            return Err(format!("'{key}' must not be empty"));
        }
        Ok(text)
    }

    fn list(&mut self, key: &str) -> Result<Vec<String>, String> {
        match self.take(key) {
            Some(Field::List(items)) => Ok(items),
            Some(Field::Text(_)) => Err(format!("'{key}' must be an array")),
            None => Err(format!("missing '{key}'")),
        }
    }

    fn into_entry(mut self) -> Result<PluginEntry, String> {
        let slug = self.required("slug")?;
        let valid_slug = slug.starts_with(|c: char| c.is_ascii_lowercase())
            && slug
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if !valid_slug {
            return Err(format!("invalid slug '{slug}'"));
        }
        let entry = self.parse_entry(slug.clone());
        let entry = entry.map_err(|e| format!("{slug}: {e}"))?;
        match self.fields.first() {
            Some((key, _)) => Err(format!("{slug}: unknown key '{key}'")),
            None => Ok(entry),
        }
    }

    fn parse_entry(&mut self, slug: String) -> Result<PluginEntry, String> {
        let tier: PluginTier = self.required("tier")?.parse()?;
        let mut platforms = Platforms::default();
        for platform in self.list("platforms")? {
            match platform.as_str() {
                "ios" => platforms.ios = true,
                "android" => platforms.android = true,
                "web" => platforms.web = true,
                other => return Err(format!("unknown platform '{other}'")),
            }
        }
        let parse_plist = |items: Vec<String>| -> Result<Vec<PlistEntry>, String> {
            items.iter().map(|raw| PlistEntry::parse(raw)).collect()
        };
        let (base_url, auth) = if tier == PluginTier::TierA {
            let auth = self.list("auth")?;
            let auth: Result<Vec<_>, _> = auth.iter().map(|raw| AuthSpec::parse(raw)).collect();
            (self.text("base_url")?, auth?)
        } else {
            (String::new(), Vec::new())
        };
        let operations = self.list("operations")?;
        let mut env_secrets = self.list("env_secrets")?;
        let mut optional_secrets = Vec::new();
        for secret in &mut env_secrets {
            if let Some(name) = secret.strip_suffix('?').map(str::to_string) {
                optional_secrets.push(name.clone());
                *secret = name;
            }
        }
        let android_components = match self.take("android_components") {
            Some(Field::List(items)) => items,
            Some(Field::Text(_)) => return Err("'android_components' must be an array".into()),
            None => Vec::new(),
        };
        let caveats = self.caveats()?;
        let entry = PluginEntry {
            slug,
            name: self.required("name")?,
            category: self.required("category")?.parse()?,
            tier,
            summary: self.required("summary")?,
            platforms,
            ios_frameworks: self.list("ios_frameworks")?,
            android_min_sdk: match self.take("android_min_sdk") {
                None => None,
                Some(Field::Text(sdk)) => Some(sdk.parse().map_err(|_| format!("'android_min_sdk' is no number of an Android API: {sdk}"))?),
                Some(Field::List(_)) => return Err("'android_min_sdk' must be a string".to_string()),
            },
            ios_plist_keys: parse_plist(self.list("ios_plist_keys")?)?,
            ios_entitlements: parse_plist(self.list("ios_entitlements")?)?,
            android_permissions: self.list("android_permissions")?,
            android_maven_deps: self.list("android_maven_deps")?,
            android_components,
            env_secrets,
            optional_secrets,
            base_url,
            auth,
            operations: operations
                .iter()
                .map(|raw| Operation::parse(raw, tier))
                .collect::<Result<_, _>>()?,
            quickstart_snippet: self.required("quickstart_snippet")?,
            caveats,
        };
        entry.check_operations()?;
        entry.check_caveats()?;
        Ok(entry)
    }

    /// The optional lines that say how far an entry is from working.
    fn caveats(&mut self) -> Result<Caveats, String> {
        let mut text = |key: &str| match self.take(key) {
            Some(Field::Text(text)) if !text.trim().is_empty() => Ok(Some(text)),
            Some(_) => Err(format!("'{key}' must be a string that says something")),
            None => Ok(None),
        };
        let (delegated_to, unsupported, verified) = (text("delegated_to")?, text("unsupported")?, text("verified")?);
        let note = text("note")?;
        let mut defects = Vec::new();
        match self.take("defects") {
            Some(Field::List(items)) => {
                for item in items {
                    let defect = Defect::ALL.into_iter().find(|defect| defect.key() == item);
                    let defect = defect.ok_or_else(|| format!("unknown defect '{item}'"))?;
                    if !defect.is_declared() {
                        return Err(format!("'{item}' is read from the entry itself and is not written here"));
                    }
                    if defects.contains(&defect) {
                        return Err(format!("'{item}' is listed twice"));
                    }
                    defects.push(defect);
                }
            }
            Some(Field::Text(_)) => return Err("'defects' must be an array".into()),
            None => {}
        }
        let mut ran_on: Vec<Run> = Vec::new();
        match self.take("ran_on") {
            Some(Field::List(items)) if !items.is_empty() => {
                for item in items {
                    let run = Run::parse(&item)?;
                    if ran_on.iter().any(|listed| listed.phone == run.phone) {
                        return Err(format!("'{}' is listed twice in 'ran_on'", run.phone.key()));
                    }
                    ran_on.push(run);
                }
            }
            Some(_) => return Err("'ran_on' must be an array that says something".into()),
            None => {}
        }
        Ok(Caveats { delegated_to, unsupported, defects, verified, ran_on, note })
    }
}

fn parse_tables(src: &str) -> Result<Vec<Table>, CatalogError> {
    let mut tables: Vec<Table> = Vec::new();
    let mut lines = src.lines().enumerate();
    while let Some((index, raw)) = lines.next() {
        let line_number = index + 1;
        let error = |message: String| CatalogError {
            line: line_number,
            message,
        };
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line == "[[plugin]]" {
            tables.push(Table {
                line: line_number,
                fields: Vec::new(),
            });
            continue;
        }
        let (key, value) = line
            .split_once('=')
            .ok_or_else(|| error("expected `key = value` or `[[plugin]]`".into()))?;
        let (key, value) = (key.trim(), value.trim());
        let table = tables
            .last_mut()
            .ok_or_else(|| error(format!("'{key}' appears before the first [[plugin]]")))?;
        if table.fields.iter().any(|(k, _)| k == key) {
            return Err(error(format!("duplicate key '{key}'")));
        }

        let field = if value == "'''" {
            let mut body = String::new();
            loop {
                match lines.next() {
                    Some((_, text)) if text.trim_end() == "'''" => break,
                    Some((_, text)) => {
                        body.push_str(text);
                        body.push('\n');
                    }
                    None => return Err(error(format!("unterminated ''' string for '{key}'"))),
                }
            }
            Field::Text(body)
        } else {
            let mut cursor = Cursor { rest: value };
            let field = cursor.value().map_err(&error)?;
            cursor.skip_whitespace();
            if !cursor.rest.is_empty() && !cursor.rest.starts_with('#') {
                return Err(error(format!("unexpected '{}' after value", cursor.rest)));
            }
            field
        };
        table.fields.push((key.to_string(), field));
    }
    Ok(tables)
}

struct Cursor<'a> {
    rest: &'a str,
}

impl Cursor<'_> {
    fn skip_whitespace(&mut self) {
        self.rest = self.rest.trim_start();
    }

    fn eat(&mut self, token: char) -> bool {
        self.skip_whitespace();
        match self.rest.strip_prefix(token) {
            Some(rest) => {
                self.rest = rest;
                true
            }
            None => false,
        }
    }

    fn value(&mut self) -> Result<Field, String> {
        if !self.eat('[') {
            return self.string().map(Field::Text);
        }
        let mut items = Vec::new();
        while !self.eat(']') {
            items.push(self.string()?);
            if !self.eat(',') {
                if self.eat(']') {
                    break;
                }
                return Err("expected ',' or ']' in array".into());
            }
        }
        Ok(Field::List(items))
    }

    fn string(&mut self) -> Result<String, String> {
        if !self.eat('"') {
            return Err(format!("expected a quoted string at '{}'", self.rest));
        }
        let mut out = String::new();
        let mut chars = self.rest.char_indices();
        while let Some((index, c)) = chars.next() {
            match c {
                '"' => {
                    self.rest = &self.rest[index + 1..];
                    return Ok(out);
                }
                '\\' => match chars.next() {
                    Some((_, '"')) => out.push('"'),
                    Some((_, '\\')) => out.push('\\'),
                    Some((_, 'n')) => out.push('\n'),
                    Some((_, 't')) => out.push('\t'),
                    _ => return Err("unsupported escape sequence".into()),
                },
                _ => out.push(c),
            }
        }
        Err("unterminated string".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL: &str = r#"
# comment
[[plugin]]
slug = "demo"
name = "Demo \"quoted\"" # trailing comment
category = "media"
tier = "B"
summary = "A # is not a comment here"
platforms = ["ios", "web"]
ios_frameworks = ["UIKit",]
ios_plist_keys = ["NSCameraUsageDescription=Say [cheese], a=b", "UIBackgroundModes=[audio, voip]", "Flag=true"]
ios_entitlements = []
android_permissions = []
android_maven_deps = []
env_secrets = []
operations = ["shoot call", "watch stream"]
quickstart_snippet = '''
let a = "b";
  indented
'''
"#;

    #[test]
    fn parses_every_supported_construct() {
        let catalog = PluginCatalog::parse(MINIMAL).unwrap();
        let entry = catalog.get("demo").unwrap();
        assert_eq!(entry.name, "Demo \"quoted\"");
        assert_eq!(entry.summary, "A # is not a comment here");
        assert_eq!(entry.platforms.to_string(), "ios, web");
        assert_eq!(entry.ios_frameworks, ["UIKit"]);
        let values: Vec<_> = entry.ios_plist_keys.iter().map(|e| &e.value).collect();
        assert_eq!(
            values,
            [
                &PlistValue::Text("Say [cheese], a=b".into()),
                &PlistValue::List(vec!["audio".into(), "voip".into()]),
                &PlistValue::Bool(true),
            ]
        );
        assert_eq!(entry.operations[1].kind, OperationKind::Stream);
        assert_eq!(entry.quickstart_snippet, "let a = \"b\";\n  indented\n");
    }

    fn with_operations(operations: &str) -> Result<PluginCatalog, CatalogError> {
        PluginCatalog::parse(&MINIMAL.replace("\"shoot call\", \"watch stream\"", operations))
    }

    #[test]
    fn typed_operations_say_what_crosses_and_what_does_not() {
        let catalog = with_operations(
            r#""shoot call main deadline=none quality:float? tags:text[] -> photo:bytes size:int", "watch stream latest -> lux:float", "stop call -> nothing", "camera permission NSCameraUsageDescription", "finder view", "background hook""#,
        )
        .unwrap();
        let entry = catalog.get("demo").unwrap();
        assert!(entry.is_typed());
        let lines: Vec<_> = entry.operations.iter().filter_map(Operation::signature).collect();
        // The thread, the deadline and what may be lost are the app's own business: a change to one of
        // them must not make an adapter that is out there unsupported.
        assert_eq!(
            lines,
            [
                "shoot call quality:float? tags:text[] -> photo:bytes size:int",
                "watch stream -> lux:float",
                "stop call -> nothing",
            ]
        );
        let OperationKind::Typed(shoot) = &entry.operations[0].kind else { panic!("untyped") };
        assert!(shoot.main && !shoot.stream && shoot.deadline_ms.is_none());
        let OperationKind::Typed(watch) = &entry.operations[1].kind else { panic!("untyped") };
        assert_eq!((watch.flow, watch.deadline_ms), (Flow::Latest, Some(DEADLINE_MS)));
        assert_eq!(
            entry.operations[3].kind,
            OperationKind::Permission { ios: vec!["NSCameraUsageDescription".into()], android: Vec::new() }
        );
    }

    #[test]
    fn typed_operations_that_cannot_work_are_rejected() {
        for (operations, expected) in [
            (r#""shoot call a:text""#, "no '->'"),
            (r#""shoot call ->""#, "nothing follows"),
            (r#""shoot call a:number -> nothing""#, "malformed field"),
            (r#""shoot call a:text[]? -> nothing""#, "malformed field"),
            (r#""shoot call latest -> nothing""#, "malformed field"),
            (r#""shoot call deadline=soon -> nothing""#, "milliseconds"),
            (r#""watch stream -> nothing""#, "carry nothing"),
            (r#""shoot call -> nothing", "watch stream""#, "has no types"),
            (r#""shoot call", "finder view""#, "whose methods have types"),
            (r#""shoot call -> nothing", "sunset hook""#, "malformed operation"),
            (r#""shoot call -> nothing", "mic permission NSMicrophoneUsageDescription""#, "does not declare"),
            (r#""shoot call -> nothing", "mic permission android.permission.RECORD_AUDIO""#, "does not declare"),
        ] {
            let error = with_operations(operations).expect_err(expected);
            assert!(error.message.contains(expected), "{error} vs {expected}");
        }
    }

    #[test]
    fn rejects_malformed_catalogs_with_a_line_number() {
        let cases = [
            (MINIMAL.replace("tier = \"B\"", "tier = \"D\""), "unknown tier"),
            (MINIMAL.replace("\"media\"", "\"nope\""), "unknown category"),
            (MINIMAL.replace("\"demo\"", "\"../evil\""), "invalid slug"),
            (MINIMAL.replace("\"web\"", "\"tv\""), "unknown platform"),
            (MINIMAL.replace("shoot call", "shoot"), "malformed operation"),
            (MINIMAL.replace("env_secrets = []\n", ""), "missing 'env_secrets'"),
            (MINIMAL.replace("env_secrets", "extra = []\nenv_secrets"), "unknown key"),
            (MINIMAL.replace("env_secrets = []", "name = \"x\""), "duplicate key"),
            (MINIMAL.replace("[\"ios\", \"web\"]", "[\"ios\" \"web\"]"), "expected ','"),
            (MINIMAL.replace("\"B\"", "\"B"), "unterminated string"),
            (MINIMAL.replace("indented\n'''", "indented"), "unterminated '''"),
            (MINIMAL.replace("Flag=true", "Flag="), "empty key or value"),
            (format!("{MINIMAL}{MINIMAL}"), "duplicate slug"),
            ("slug = \"x\"".to_string(), "before the first"),
        ];
        for (src, expected) in cases {
            let error = PluginCatalog::parse(&src).expect_err(expected);
            assert!(error.message.contains(expected), "{error} vs {expected}");
            assert!(error.line > 0);
        }
    }
}
