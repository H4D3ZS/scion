//! The embedded 150-entry plugin catalog (`plugins/catalog.toml`), its hand-written TOML-subset
//! parser, and search.

use std::fmt;
use std::str::FromStr;
use std::sync::OnceLock;

use scion_platform::http::HttpMethod;
use serde::{Serialize, Serializer};

const CATALOG_TOML: &str = include_str!("../../../plugins/catalog.toml");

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
}

impl Category {
    /// Every category, in catalog order.
    pub const ALL: [Self; 12] = [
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
    /// Tier B or C one-shot native call.
    Call,
    /// Tier B or C native event stream.
    Stream,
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
    fn parse(raw: &str, tier: PluginTier) -> Result<Self, String> {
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
            _ => return Err(format!("malformed operation '{raw}'")),
        };
        Ok(Self {
            name: words[0].to_string(),
            kind,
        })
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
        Ok(PluginEntry {
            slug,
            name: self.required("name")?,
            category: self.required("category")?.parse()?,
            tier,
            summary: self.required("summary")?,
            platforms,
            ios_frameworks: self.list("ios_frameworks")?,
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
        })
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
