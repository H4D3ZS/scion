//! App Intents: what Siri, Spotlight and the Shortcuts app can ask the app for.
//!
//! An intent here does one thing: it opens a link in the app's router, as a tapped notification does. So all of it
//! fits into `scion.toml`, and nobody writes Swift:
//!
//! ```toml
//! [ios.intents.track]
//! title = "Track an order"
//! link = "shop://orders/{number:int}"          # a parameter that Siri asks for; also `text`
//! phrases = ["Track an order in {app}"]        # Siri takes only phrases that name the app
//! symbol = "shippingbox"
//! ```
//!
//! Apple's compiler reads the intents out of the Swift of the app target itself, so only a build with Xcode has them.

use std::fmt::Write as _;
use std::path::Path;

use super::shape::camel;
use crate::scion_toml::ScionToml;

/// The file of the project that they are written to.
pub(super) const FILE: &str = "ScionIntents.swift";
/// The most shortcuts that an app may offer.
const MOST: usize = 10;

/// One `[ios.intents.<name>]` of an app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Intent {
    /// Its name.
    pub name: String,
    title: String,
    description: String,
    /// The link, in pieces.
    link: Vec<Piece>,
    phrases: Vec<String>,
    symbol: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Piece {
    Text(String),
    /// A parameter, and whether it is a number.
    Parameter { name: String, is_number: bool },
}

/// The intents that the app at `root` declares.
///
/// # Errors
/// With the setting that is wrong.
pub fn load(root: &Path) -> Result<Vec<Intent>, String> {
    let config = ScionToml::load(root)?;
    let mut names: Vec<&str> = config.keys("ios.intents").filter_map(|key| Some(key.rsplit_once('.')?.0)).collect();
    names.dedup();
    let intents: Vec<Intent> = names.into_iter().map(|name| read(&config, name)).collect::<Result<_, _>>()?;
    if intents.len() > MOST {
        return Err(format!("scion.toml [ios.intents]: {} intents, and iOS takes {MOST} shortcuts of an app", intents.len()));
    }
    Ok(intents)
}

fn read(config: &ScionToml, name: &str) -> Result<Intent, String> {
    let table = format!("ios.intents.{name}");
    let fail = |why: String| format!("scion.toml [{table}]: {why}");
    if !name.starts_with(|c: char| c.is_ascii_alphabetic()) || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err(fail(format!("'{name}' may only have letters, digits, '-' and '_', and begins with a letter")));
    }
    let settings = ["title", "description", "link", "phrases", "symbol"];
    if let Some(unknown) = config.keys(&table).find(|key| !settings.contains(key)) {
        return Err(fail(format!("unknown setting '{unknown}' (it takes {})", settings.join(", "))));
    }
    let text = |key: &str| {
        let text = config.get(&format!("{table}.{key}")).unwrap_or_default();
        // It goes into a Swift string.
        if text.contains(['"', '\\', '\n']) { Err(fail(format!("{key} may not have a quote, a backslash or a line break"))) } else { Ok(text) }
    };
    let title = text("title")?;
    if title.is_empty() {
        return Err(fail("it needs a title, which people see in the Shortcuts app".to_string()));
    }
    let link = pieces(&text("link")?).map_err(&fail)?;
    let phrases = config.list(&format!("{table}.phrases"));
    for phrase in &phrases {
        if phrase.contains(['"', '\\', '\n']) || phrase.matches("{app}").count() != 1 {
            return Err(fail(format!("phrase '{phrase}': Siri takes only phrases that say the app's name, as {{app}}, once")));
        }
    }
    let description = text("description")?;
    let symbol = text("symbol")?;
    Ok(Intent {
        name: name.to_string(),
        description: if description.is_empty() { title.clone() } else { description },
        phrases: if phrases.is_empty() { vec![format!("{title} in {{app}}")] } else { phrases },
        symbol: if symbol.is_empty() { "arrow.up.forward.app".to_string() } else { symbol },
        title,
        link,
    })
}

fn pieces(link: &str) -> Result<Vec<Piece>, String> {
    if !link.contains("://") {
        return Err(format!("link '{link}' has to be one of the app's own, such as shop://orders/{{number:int}}"));
    }
    let mut pieces = Vec::new();
    let mut rest = link;
    while let Some((before, after)) = rest.split_once('{') {
        let (parameter, after) = after.split_once('}').ok_or(format!("link '{link}': a {{ is not closed"))?;
        let (name, kind) = parameter.split_once(':').unwrap_or((parameter, "text"));
        let is_number = match kind {
            "int" => true,
            "text" => false,
            other => return Err(format!("link '{link}': '{other}' is no kind of parameter; there are int and text")),
        };
        if !name.starts_with(|c: char| c.is_ascii_lowercase()) || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(format!("link '{link}': '{name}' is no name for a parameter"));
        }
        pieces.push(Piece::Text(before.to_string()));
        pieces.push(Piece::Parameter { name: name.to_string(), is_number });
        rest = after;
    }
    pieces.push(Piece::Text(rest.to_string()));
    Ok(pieces)
}

/// Refuses an app with intents on a path that would leave them out without a word.
pub fn refuse_without_xcode(root: &Path) -> Result<(), String> {
    match load(root)?.first() {
        None => Ok(()),
        Some(intent) => Err(format!(
            "unsupported: Xcode's compiler reads the App Intent '{}' for Siri, and this build has none; use `scion ship --stage \
             post-dev` with [ios] team_id and no certificate file, or `scion open ios`",
            intent.name
        )),
    }
}

/// What a development build says when it leaves them out.
pub fn left_out(root: &Path) -> Result<Option<String>, String> {
    let names: Vec<String> = load(root)?.into_iter().map(|intent| intent.name).collect();
    Ok((!names.is_empty())
        .then(|| format!("not in this build: App Intent {}. Only a build with Xcode has it: `scion open ios`", names.join(", "))))
}

/// The Swift of `intents`.
pub(super) fn swift(intents: &[Intent]) -> String {
    let mut out = String::from(
        "// Generated by Scion from [ios.intents] in scion.toml. Change it there: this file is written again.\n\n\
         import AppIntents\nimport Foundation\n\n\
         /// `scion_ios::brownfield::open_url`: the way a deep link comes in, also before the first screen is there.\n\
         @_silgen_name(\"scion_embed_open_url\")\n\
         private func scionOpen(_ url: UnsafePointer<CChar>)\n",
    );
    for intent in intents {
        let name = camel(&intent.name, true);
        let _ = write!(
            out,
            "\n@available(iOS 16.0, *)\nstruct {name}Intent: AppIntent {{\n    static let title: LocalizedStringResource = \"{}\"\n    \
             static let description = IntentDescription(\"{}\")\n    /// The answer is a screen.\n    static let openAppWhenRun = true\n",
            intent.title, intent.description
        );
        let mut link = String::new();
        for piece in &intent.link {
            match piece {
                Piece::Text(text) => link += text,
                Piece::Parameter { name, is_number } => {
                    let (shown, kind) = (camel(name, false), if *is_number { "Int" } else { "String" });
                    let mut title = name.replace('_', " ");
                    title[..1].make_ascii_uppercase();
                    let _ = write!(out, "\n    @Parameter(title: \"{title}\")\n    var {shown}: {kind}\n");
                    link += &if *is_number { format!("\\({shown})") } else { format!("\\(escaped({shown}))") };
                }
            }
        }
        let _ = write!(
            out,
            "\n    @MainActor\n    func perform() async throws -> some IntentResult {{\n        scionOpen(\"{link}\")\n        \
             return .result()\n    }}\n}}\n"
        );
    }
    if intents.iter().flat_map(|intent| &intent.link).any(|piece| matches!(piece, Piece::Parameter { is_number: false, .. })) {
        out += "\n/// What somebody says becomes one part of a link, and never more of it.\nprivate func escaped(_ text: String) -> String {\n    \
                text.addingPercentEncoding(withAllowedCharacters: .alphanumerics) ?? \"\"\n}\n";
    }
    out += "\n@available(iOS 16.0, *)\nstruct ScionShortcuts: AppShortcutsProvider {\n    static var appShortcuts: [AppShortcut] {\n";
    for intent in intents {
        let phrases: Vec<String> =
            intent.phrases.iter().map(|phrase| format!("\"{}\"", phrase.replace("{app}", "\\(.applicationName)"))).collect();
        let _ = write!(
            out,
            "        AppShortcut(\n            intent: {}Intent(),\n            phrases: [{}],\n            shortTitle: \"{}\",\n            \
             systemImageName: \"{}\"\n        )\n",
            camel(&intent.name, true),
            phrases.join(", "),
            intent.title,
            intent.symbol
        );
    }
    out += "    }\n}\n";
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn from(toml: &str) -> Result<Vec<Intent>, String> {
        let dir = crate::ship::TempDirGuard::new("intents").unwrap();
        std::fs::write(dir.path().join("scion.toml"), toml).unwrap();
        load(dir.path())
    }

    #[test]
    fn an_intent_opens_a_link_with_what_was_said() {
        let toml = "[ios.intents.track-order]\ntitle = \"Track an order\"\nlink = \"shop://orders/{number:int}?q={what}\"\n\
                    phrases = [\"Track an order in {app}\"]\nsymbol = \"shippingbox\"\n";
        let swift = swift(&from(toml).unwrap());
        for expected in [
            "struct TrackOrderIntent: AppIntent {",
            "@Parameter(title: \"Number\")\n    var number: Int\n",
            "scionOpen(\"shop://orders/\\(number)?q=\\(escaped(what))\")",
            "phrases: [\"Track an order in \\(.applicationName)\"]",
            "withAllowedCharacters: .alphanumerics",
        ] {
            assert!(swift.contains(expected), "{expected} not in {swift}");
        }
    }

    #[test]
    fn what_siri_or_swift_would_refuse_is_refused_here() {
        let one = |settings: &str| from(&format!("[ios.intents.track]\n{settings}\n")).unwrap_err();
        assert!(one("link = \"shop://a\"").contains("needs a title"));
        assert!(one("title = \"T\"\nlink = \"/orders\"").contains("one of the app's own"));
        assert!(one("title = \"T\"\nlink = \"shop://{a:date}\"").contains("'date' is no kind"));
        assert!(one("title = \"T\"\nlink = \"shop://a\"\nphrases = [\"Track it\"]").contains("the app's name"));
        assert!(one("title = \"T\"\nlink = \"shop://a\\\\(x)\"").contains("backslash"));
        assert!(one("title = \"T\"\nlink = \"shop://a\"\nurl = \"x\"").contains("unknown setting 'url'"));
        assert_eq!(from("[app]\nname = \"Demo\"\n"), Ok(Vec::new()));
    }
}
