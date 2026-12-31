//! What Gradle may load: the SHA-256 of every file, joined from two lists that are each in a repository.
//!
//! The first is Scion's own ([`toolchain`]): the Android Gradle plugin and all it pulls in, for macOS, Linux and
//! Windows. Its version is Scion's choice, so its checksums are too. The second is the app's `verification-metadata.xml`
//! and has what the app's libraries bring. Neither can change what the other says.
//!
//! The app's file is Gradle's own format, and Gradle's format can also switch the check off, for everything or for
//! what a rule names. So it is never handed to Gradle. It is read here, element by element, and whatever is no
//! checksum is refused by name; Gradle gets a file that is written from the two lists.

use std::collections::BTreeMap;
use std::fmt::Write;

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use crate::ship::xml_escape;

/// One line for each file: `group:name:version file sha256`.
const TOOLCHAIN: &str = include_str!("../../bundled/android-gradle/toolchain.sha256");

/// A file of a Maven repository.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct File {
    /// `group:name:version`.
    component: String,
    name: String,
}

/// The SHA-256 of files, each in lowercase hex.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Checksums(BTreeMap<File, String>);

/// Those of the Android Gradle plugin that Scion uses, and of what it pulls in.
pub(crate) fn toolchain() -> Result<Checksums, String> {
    from_lines(TOOLCHAIN)
}

/// The SHA-256 of the list itself.
pub(crate) fn toolchain_sha256() -> String {
    scion_ota::sha256_hex(TOOLCHAIN.as_bytes())
}

pub(crate) fn from_lines(text: &str) -> Result<Checksums, String> {
    let mut all = Checksums::default();
    for line in text.lines().filter(|line| !line.starts_with('#') && !line.is_empty()) {
        let [component, name, sha256] = line.split(' ').collect::<Vec<_>>()[..] else {
            return Err(format!("Scion's list of the Android Gradle plugin has a line that is none: {line}"));
        };
        all.add(component, name, sha256)?;
    }
    Ok(all)
}

impl Checksums {
    fn add(&mut self, component: &str, name: &str, sha256: &str) -> Result<(), String> {
        let sha256 = sha256.to_ascii_lowercase();
        if sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!("{component} {name} has a SHA-256 that is none: \"{sha256}\""));
        }
        let file = File { component: component.to_string(), name: name.to_string() };
        match self.0.insert(file, sha256.clone()) {
            Some(other) if other != sha256 => Err(format!("{component} {name} has two checksums, and one file has one")),
            _ => Ok(()),
        }
    }

    /// Reads Gradle's verification file. Everything in it has to be a checksum, or the switch that has them checked.
    pub(crate) fn read(xml: &str) -> Result<Self, String> {
        let fail = |why: String| Err(why);
        let mut reader = Reader::from_str(xml);
        let mut path: Vec<String> = Vec::new();
        let (mut all, mut component, mut file) = (Self::default(), String::new(), None::<String>);
        // What `verify-metadata` says, and how many checksums the file and the component have so far.
        let mut verifies: Option<String> = None;
        let (mut sums, mut files) = (0, 0);
        loop {
            let event = reader.read_event().map_err(|e| format!("it is no well-formed XML: {e}"))?;
            let (tag, closes) = match event {
                Event::Start(tag) => (tag, false),
                Event::Empty(tag) => (tag, true),
                Event::End(_) => {
                    match path.join("/").as_str() {
                        "verification-metadata/components/component/artifact" if sums == 0 => {
                            return fail(format!("{component} {} has no SHA-256", file.unwrap_or_default()));
                        }
                        "verification-metadata/components/component" if files == 0 => {
                            return fail(format!("{component} has no checksum"));
                        }
                        _ => {}
                    }
                    path.pop();
                    continue;
                }
                Event::Text(text) => {
                    let text = text.trim().to_string();
                    match path.last().map(String::as_str) {
                        _ if text.is_empty() => {}
                        Some("verify-metadata") if verifies.is_none() => verifies = Some(text),
                        Some("verify-metadata") => return fail("it says verify-metadata twice".to_string()),
                        Some("verify-signatures") if text == "false" => {}
                        at => return fail(format!("`{text}` in <{}> is no checksum", at.unwrap_or_default())),
                    }
                    continue;
                }
                Event::Comment(_) | Event::Decl(_) => continue,
                Event::Eof => break,
                other => return fail(format!("it has something that is no checksum: {other:?}")),
            };
            path.push(tag.name().as_ref().to_string());
            let required = |name: &str| attribute(&tag, name).filter(|value| !value.is_empty()).ok_or_else(|| format!("a <{}> has no {name}", tag.name().as_ref()));
            match path.join("/").as_str() {
                "verification-metadata" | "verification-metadata/configuration" | "verification-metadata/components" => {}
                "verification-metadata/configuration/verify-metadata" | "verification-metadata/configuration/verify-signatures" if !closes => {}
                "verification-metadata/components/component" => {
                    component = format!("{}:{}:{}", required("group")?, required("name")?, required("version")?);
                    files = 0;
                }
                "verification-metadata/components/component/artifact" => {
                    file = Some(required("name")?);
                    files += 1;
                    sums = 0;
                }
                "verification-metadata/components/component/artifact/sha256" => {
                    all.add(&component, file.as_deref().unwrap_or_default(), &required("value")?)?;
                    sums += 1;
                }
                _ => return fail(refusal(&tag, &component)),
            }
            if closes {
                if path.ends_with(&["artifact".to_string()]) || path.ends_with(&["component".to_string()]) {
                    return fail(format!("{component} has no SHA-256"));
                }
                path.pop();
            }
        }
        match verifies.as_deref() {
            Some("true") => Ok(all),
            Some(other) => fail(format!("its verify-metadata is `{other}`, which has nothing checked")),
            None => fail("it does not say <verify-metadata>true</verify-metadata>".to_string()),
        }
    }

    /// These and `app`'s. A file that is in both has to have one checksum.
    pub(crate) fn joined(&self, app: &Self) -> Result<Self, String> {
        let mut all = self.clone();
        for (file, sha256) in &app.0 {
            all.add(&file.component, &file.name, sha256)?;
        }
        Ok(all)
    }

    /// The files that `known` has with another checksum than these.
    pub(crate) fn changed_from(&self, known: &Self) -> Vec<String> {
        let differs = |(file, sha256): &(&File, &String)| known.0.get(*file).is_some_and(|other| other != *sha256);
        self.0.iter().filter(differs).map(|(file, _)| format!("{} {}", file.component, file.name)).collect()
    }

    /// These without the files that `known` has.
    pub(crate) fn without(&self, known: &Self) -> Self {
        Self(self.0.iter().filter(|(file, _)| !known.0.contains_key(file)).map(|(file, sha256)| (file.clone(), sha256.clone())).collect())
    }

    /// The components that these have and `known` does not, each once.
    pub(crate) fn components_beside(&self, known: &Self) -> Vec<String> {
        let all: std::collections::BTreeSet<&String> = self.0.keys().map(|file| &file.component).collect();
        all.into_iter().filter(|component| !known.has(component)).cloned().collect()
    }

    /// The files that these have of a component that is in `known` without them, as `<component> <file>`.
    pub(crate) fn files_beside(&self, known: &Self) -> Vec<String> {
        let new = self.0.keys().filter(|file| known.has(&file.component) && !known.0.contains_key(file));
        new.map(|file| format!("{} {}", file.component, file.name)).collect()
    }

    pub(crate) fn has(&self, component: &str) -> bool {
        self.0.keys().any(|file| file.component == component)
    }

    /// As Gradle reads them.
    pub(crate) fn to_xml(&self) -> String {
        let mut components: BTreeMap<&str, Vec<(&str, &str)>> = BTreeMap::new();
        for (file, sha256) in &self.0 {
            components.entry(&file.component).or_default().push((&file.name, sha256));
        }
        let mut out = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<verification-metadata xmlns=\"https://schema.gradle.org/dependency-verification\">\n   \
             <configuration>\n      <verify-metadata>true</verify-metadata>\n      <verify-signatures>false</verify-signatures>\n   \
             </configuration>\n   <components>\n",
        );
        for (component, files) in components {
            let mut parts = component.splitn(3, ':').map(xml_escape);
            let (group, name, version) = (parts.next(), parts.next(), parts.next());
            let _ = writeln!(
                out,
                "      <component group=\"{}\" name=\"{}\" version=\"{}\">",
                group.unwrap_or_default(),
                name.unwrap_or_default(),
                version.unwrap_or_default()
            );
            for (name, sha256) in files {
                let _ = writeln!(out, "         <artifact name=\"{}\">\n            <sha256 value=\"{sha256}\"/>\n         </artifact>", xml_escape(name));
            }
            out.push_str("      </component>\n");
        }
        out + "   </components>\n</verification-metadata>\n"
    }

    /// As [`toolchain`] reads them.
    #[cfg(test)]
    pub(crate) fn to_lines(&self) -> String {
        self.0.iter().map(|(file, sha256)| format!("{} {} {sha256}\n", file.component, file.name)).collect()
    }
}

fn attribute(tag: &BytesStart<'_>, name: &str) -> Option<String> {
    let attribute = tag.try_get_attribute(name).ok().flatten()?;
    quick_xml::escape::unescape(&attribute.value).ok().map(|value| value.into_owned())
}

/// Why an element that is no checksum has no place in the file.
fn refusal(tag: &BytesStart<'_>, component: &str) -> String {
    let name = tag.name().as_ref().to_string();
    let what = attribute(tag, "group").or_else(|| attribute(tag, "file")).or_else(|| attribute(tag, "id")).map(|of| format!(" for {of}")).unwrap_or_default();
    match name.as_str() {
        "trusted-artifacts" | "trust" => format!("it has a <{name}> rule{what}: what a rule trusts is loaded without a checksum"),
        "trusted-keys" | "trusted-key" | "ignored-keys" | "ignored-key" | "trusting" | "pgp" | "key-servers" | "keyring-format" => {
            format!("it has <{name}>{what}, and Scion checks SHA-256 and no signatures")
        }
        "also-trust" => format!("{component} has a second checksum (<also-trust>), and one file has one"),
        "md5" | "sha1" | "sha512" => format!("{component} has a <{name}>, and Scion checks SHA-256"),
        _ => format!("<{name}> is not known in it"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUM: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    fn file(configuration: &str, sums: &str) -> String {
        format!(
            "<?xml version=\"1.0\"?>\n<verification-metadata xmlns=\"https://schema.gradle.org/dependency-verification\">\n<configuration>{configuration}</configuration>\n\
             <components><component group=\"com.pay\" name=\"sdk\" version=\"1.0\"><artifact name=\"sdk-1.0.aar\">{sums}</artifact></component></components></verification-metadata>"
        )
    }

    const ON: &str = "<verify-metadata>true</verify-metadata><verify-signatures>false</verify-signatures>";

    #[test]
    fn a_file_of_checksums_is_read_and_written_as_it_was() {
        let sha256 = format!("<sha256 value=\"{SUM}\" origin=\"Generated by Gradle\"/>");
        let read = Checksums::read(&file(ON, &sha256)).unwrap();
        assert!(read.has("com.pay:sdk:1.0") && !read.has("com.pay:sdk:1.1"));
        assert_eq!(Checksums::read(&read.to_xml()), Ok(read.clone()));
        // An escaped name stays the name it is.
        let odd = file(ON, &sha256).replace("sdk-1.0.aar", "sdk&amp;&quot;1.aar");
        let odd = Checksums::read(&odd).unwrap();
        assert!(odd.to_lines().contains("sdk&\"1.aar") && Checksums::read(&odd.to_xml()) == Ok(odd.clone()));
    }

    /// Each of these has Gradle load something without a checksum.
    #[test]
    fn whatever_is_no_checksum_is_refused_by_name() {
        let sha256 = format!("<sha256 value=\"{SUM}\"/>");
        let trust = "<trusted-artifacts><trust group=\"com.pay\"/></trusted-artifacts>";
        for (xml, why) in [
            (file("<verify-metadata>false</verify-metadata>", &sha256), "its verify-metadata is `false`"),
            // Both strings that a search would look for are there, and neither is said.
            (file("<!-- <verify-metadata>true</verify-metadata> --><verify-metadata>false</verify-metadata>", &sha256), "its verify-metadata is `false`"),
            (file("<!-- <verify-metadata>true</verify-metadata> -->", &sha256), "does not say <verify-metadata>true"),
            (file(&format!("{ON}<verify-metadata>false</verify-metadata>"), &sha256), "verify-metadata twice"),
            (file(&format!("{ON}{trust}"), &sha256), "a <trusted-artifacts> rule"),
            (file(ON, &sha256).replace("<components>", &format!("{trust}<components>")), "a <trusted-artifacts> rule"),
            (file(&format!("{ON}<ignored-keys><ignored-key id=\"AB\"/></ignored-keys>"), &sha256), "it has <ignored-keys>"),
            (file(&format!("{ON}<trusted-keys/>"), &sha256), "it has <trusted-keys>"),
            (file(ON, ""), "com.pay:sdk:1.0 sdk-1.0.aar has no SHA-256"),
            (file(ON, "<!-- <sha256 value=\"a\"/> -->"), "has no SHA-256"),
            (file(ON, "<sha256 value=\"\"/>"), "a <sha256> has no value"),
            (file(ON, "<sha256 value=\"abc\"/>"), "a SHA-256 that is none"),
            (file(ON, &format!("<md5 value=\"{SUM}\"/>")), "com.pay:sdk:1.0 has a <md5>"),
            (file(ON, &format!("<sha256 value=\"{SUM}\"><also-trust value=\"{SUM}\"/></sha256>")), "a second checksum (<also-trust>)"),
            (file(ON, &format!("{sha256}<sha256 value=\"{}\"/>", "b".repeat(64))), "has two checksums"),
            (file(ON, &sha256).replace("<artifact name=\"sdk-1.0.aar\">", "<artifact name=\"sdk-1.0.aar\"/><artifact name=\"x\">"), "has no SHA-256"),
            (file(ON, &sha256).replace("<?xml version=\"1.0\"?>", "<!DOCTYPE a [<!ENTITY t \"true\">]>"), "something that is no checksum"),
            (file(ON, &sha256).replace("</components>", ""), "no well-formed XML"),
        ] {
            let error = Checksums::read(&xml).unwrap_err();
            assert!(error.contains(why), "{why}: {error}\n{xml}");
        }
    }

    #[test]
    fn the_app_cannot_change_what_scion_says_of_its_tools() {
        let tools = toolchain().unwrap();
        let aapt2 = |system: &str| tools.0.keys().filter(|file| file.component.starts_with("com.android.tools.build:aapt2:") && file.name.ends_with(&format!("-{system}.jar"))).count();
        // One lock for every system: the one tool that is a program is there for each.
        assert_eq!(["osx", "linux", "windows"].map(aapt2), [1, 1, 1]);
        assert!(tools.has("com.android.application:com.android.application.gradle.plugin:9.2.1"));
        assert_eq!(tools.to_lines(), TOOLCHAIN.lines().filter(|line| !line.starts_with('#')).map(|line| format!("{line}\n")).collect::<String>(), "in order, each once");

        let (known, _) = tools.0.first_key_value().unwrap();
        let mut app = Checksums::default();
        app.add(&known.component, &known.name, SUM).unwrap();
        let error = tools.joined(&app).unwrap_err();
        assert!(error.contains(&known.component) && error.contains("two checksums"), "{error}");
        assert_eq!(app.changed_from(&tools), [format!("{} {}", known.component, known.name)]);
        assert_eq!(app.without(&tools), Checksums::default());
    }
}
