//! `[links]` deep-link configuration from `scion.toml`, auto-emitted into the iOS
//! `CFBundleURLTypes` (`Info.plist`) and Android `<intent-filter>` (`AndroidManifest.xml`) during
//! `scion ship`.
//!
//! Minimal hand-parsed TOML subset (no `toml` dependency): only the `[links]` table's
//! `scheme = "..."` and `hosts = ["...", ...]` keys are read.

use std::path::Path;

use crate::ship::xml_escape;

/// Parsed `[links]` deep-link configuration.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeepLinkConfig {
    /// Custom URL scheme (e.g. `"lippie"` for `lippie://...`).
    pub scheme: Option<String>,
    /// Universal/App Link hosts served over `https` (e.g. `"app.lippie.com"`).
    pub hosts: Vec<String>,
}

impl DeepLinkConfig {
    /// `true` when there is nothing to emit.
    pub fn is_empty(&self) -> bool {
        self.scheme.is_none() && self.hosts.is_empty()
    }
}

/// Reads `<project_root>/scion.toml` and returns its `[links]` config (empty if the file or
/// section is absent).
pub fn load_scion_links(project_root: &Path) -> DeepLinkConfig {
    match std::fs::read_to_string(project_root.join("scion.toml")) {
        Ok(src) => parse_scion_links(&src),
        Err(_) => DeepLinkConfig::default(),
    }
}

/// Parses the `[links]` table out of a `scion.toml` source string.
pub fn parse_scion_links(toml_src: &str) -> DeepLinkConfig {
    let mut cfg = DeepLinkConfig::default();
    let mut in_links = false;
    for raw in toml_src.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_links = line == "[links]";
            continue;
        }
        if !in_links {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        match key {
            "scheme" => {
                let s = value.trim_matches(['"', '\'']).trim();
                if !s.is_empty() {
                    cfg.scheme = Some(s.to_string());
                }
            }
            "hosts" => {
                cfg.hosts = parse_string_array(value);
            }
            _ => {}
        }
    }
    cfg
}

fn parse_string_array(value: &str) -> Vec<String> {
    value
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .split(',')
        .map(|s| s.trim().trim_matches(['"', '\'']).trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Renders the `CFBundleURLTypes` plist fragment for the custom scheme (empty if none).
pub fn ios_url_types_xml(cfg: &DeepLinkConfig) -> String {
    let Some(scheme) = cfg.scheme.as_deref() else {
        return String::new();
    };
    let scheme = xml_escape(scheme);
    format!(
        r#"    <key>CFBundleURLTypes</key>
    <array>
        <dict>
            <key>CFBundleURLName</key>
            <string>{scheme}</string>
            <key>CFBundleURLSchemes</key>
            <array>
                <string>{scheme}</string>
            </array>
        </dict>
    </array>
"#
    )
}

/// Renders the Android `<intent-filter>` fragment(s): a custom-scheme filter plus one
/// auto-verified `https` App Links filter per host (empty if none).
pub fn android_intent_filters_xml(cfg: &DeepLinkConfig) -> String {
    let mut out = String::new();
    if let Some(scheme) = cfg.scheme.as_deref() {
        let scheme = xml_escape(scheme);
        out.push_str(&format!(
            r#"            <intent-filter>
                <action android:name="android.intent.action.VIEW" />
                <category android:name="android.intent.category.DEFAULT" />
                <category android:name="android.intent.category.BROWSABLE" />
                <data android:scheme="{scheme}" />
            </intent-filter>
"#
        ));
    }
    for host in &cfg.hosts {
        let host = xml_escape(host);
        out.push_str(&format!(
            r#"            <intent-filter android:autoVerify="true">
                <action android:name="android.intent.action.VIEW" />
                <category android:name="android.intent.category.DEFAULT" />
                <category android:name="android.intent.category.BROWSABLE" />
                <data android:scheme="https" android:host="{host}" />
            </intent-filter>
"#
        ));
    }
    out
}

/// Splices [`ios_url_types_xml`] into a generated `Info.plist` (before the closing `</dict>`).
pub fn inject_ios_url_types(plist: &str, cfg: &DeepLinkConfig) -> String {
    let fragment = ios_url_types_xml(cfg);
    if fragment.is_empty() {
        return plist.to_string();
    }
    match plist.rfind("</dict>") {
        Some(idx) => {
            let mut out = String::with_capacity(plist.len() + fragment.len());
            out.push_str(&plist[..idx]);
            out.push_str(&fragment);
            out.push_str(&plist[idx..]);
            out
        }
        None => plist.to_string(),
    }
}

/// Splices [`android_intent_filters_xml`] into a generated `AndroidManifest.xml` (before the
/// closing `</activity>`).
pub fn inject_android_intent_filters(manifest: &str, cfg: &DeepLinkConfig) -> String {
    let fragment = android_intent_filters_xml(cfg);
    if fragment.is_empty() {
        return manifest.to_string();
    }
    match manifest.rfind("</activity>") {
        Some(idx) => {
            let mut out = String::with_capacity(manifest.len() + fragment.len());
            out.push_str(&manifest[..idx]);
            out.push_str(&fragment);
            out.push_str(&manifest[idx..]);
            out
        }
        None => manifest.to_string(),
    }
}

/// What the app takes in Android's share sheet: `[android] share = ["text/plain", "image/*"]`, as MIME types.
pub fn load_share(project_root: &Path) -> Vec<String> {
    crate::scion_toml::ScionToml::load(project_root).map(|toml| toml.list("android.share")).unwrap_or_default()
}

/// Puts the app into the share sheet for `types`, and says so to the runner, which takes nothing without it.
pub fn inject_android_share(manifest: &str, types: &[String]) -> String {
    let Some(end) = manifest.rfind("</activity>").filter(|_| !types.is_empty()) else { return manifest.to_owned() };
    let types: String =
        types.iter().map(|kind| format!("                <data android:mimeType=\"{}\" />\n", xml_escape(kind))).collect();
    let filter = format!(
        "            <intent-filter>\n                <action android:name=\"android.intent.action.SEND\" />\n                \
         <action android:name=\"android.intent.action.SEND_MULTIPLE\" />\n                \
         <category android:name=\"android.intent.category.DEFAULT\" />\n{types}            </intent-filter>\n            \
         <meta-data android:name=\"scion.share\" android:value=\"true\" />\n"
    );
    let at = manifest[..end].rfind('\n').map_or(end, |line| line + 1);
    format!("{}{filter}{}", &manifest[..at], &manifest[at..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_scheme_and_hosts() {
        let cfg = parse_scion_links(
            r#"
[app]
name = "demo"

[links]
scheme = "lippie"   # custom scheme
hosts = ["app.lippie.com", "lippie.com"]
"#,
        );
        assert_eq!(cfg.scheme.as_deref(), Some("lippie"));
        assert_eq!(cfg.hosts, ["app.lippie.com", "lippie.com"]);
    }

    #[test]
    fn absent_section_is_empty() {
        let cfg = parse_scion_links("[app]\nname = \"demo\"\n");
        assert!(cfg.is_empty());
    }

    #[test]
    fn ios_injection_adds_url_types() {
        let cfg = DeepLinkConfig {
            scheme: Some("lippie".into()),
            hosts: vec![],
        };
        let plist = "<plist>\n<dict>\n    <key>X</key>\n</dict>\n</plist>\n";
        let out = inject_ios_url_types(plist, &cfg);
        assert!(out.contains("CFBundleURLSchemes"));
        assert!(out.contains("<string>lippie</string>"));
        // fragment sits before the closing dict
        assert!(out.find("CFBundleURLTypes").unwrap() < out.rfind("</dict>").unwrap());
    }

    #[test]
    fn android_injection_adds_intent_filters() {
        let cfg = DeepLinkConfig {
            scheme: Some("lippie".into()),
            hosts: vec!["app.lippie.com".into()],
        };
        let manifest = "<manifest>\n<application>\n<activity>\n</activity>\n</application>\n</manifest>\n";
        let out = inject_android_intent_filters(manifest, &cfg);
        assert!(out.contains("android:scheme=\"lippie\""));
        assert!(out.contains("android:host=\"app.lippie.com\""));
        assert!(out.contains("android:autoVerify=\"true\""));
        assert!(out.find("<intent-filter").unwrap() < out.rfind("</activity>").unwrap());
    }

    #[test]
    fn only_an_app_that_takes_something_is_in_the_share_sheet() {
        let manifest = "<application>\n        <activity>\n        </activity>\n</application>\n";
        assert_eq!(inject_android_share(manifest, &[]), manifest);
        let out = inject_android_share(manifest, &["text/plain".into(), "image/*".into()]);
        assert_eq!((out.matches("android:mimeType").count(), out.matches("SEND_MULTIPLE").count()), (2, 1));
        assert!(out.find("scion.share").unwrap() < out.find("</activity>").unwrap(), "{out}");
    }

    #[test]
    fn empty_config_injects_nothing() {
        let cfg = DeepLinkConfig::default();
        assert_eq!(inject_ios_url_types("<dict></dict>", &cfg), "<dict></dict>");
        assert_eq!(
            inject_android_intent_filters("<activity></activity>", &cfg),
            "<activity></activity>"
        );
    }
}
