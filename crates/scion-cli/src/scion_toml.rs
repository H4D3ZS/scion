//! Read-only view of an app's `scion.toml`, hand-parsed like the rest of Scion's TOML subset.

use std::collections::BTreeMap;
use std::path::Path;

use crate::plugin::{
    parse_toml_scalar, parse_toml_string_array, strip_toml_comment, table_header, unquote_toml_key,
};

/// The settings in a `scion.toml`, addressed by dotted path (`"ios.team_id"`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScionToml {
    /// Raw TOML value of each path.
    entries: BTreeMap<String, String>,
}

impl ScionToml {
    /// Reads `<project_root>/scion.toml`. A project without one has no settings.
    pub fn load(project_root: &Path) -> Result<Self, String> {
        let path = project_root.join("scion.toml");
        match std::fs::read_to_string(&path) {
            Ok(src) => Ok(Self::parse(&src)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(format!("failed to read {}: {e}", path.display())),
        }
    }

    /// Parses `scion.toml` source.
    pub fn parse(src: &str) -> Self {
        let mut entries = BTreeMap::new();
        let mut table = String::new();
        let mut array_tables: BTreeMap<String, usize> = BTreeMap::new();
        let mut lines = src.lines();
        while let Some(line) = lines.next() {
            if let Some(header) = table_header(line) {
                table = match header.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
                    Some(name) => {
                        let index = array_tables.entry(name.to_string()).or_default();
                        *index += 1;
                        format!("{name}.{index}")
                    }
                    None => header.to_string(),
                };
                continue;
            }
            let Some((key, value)) = strip_toml_comment(line).split_once('=') else {
                continue;
            };
            let mut value = value.trim().to_string();
            if value.starts_with('[') {
                while !value.ends_with(']') {
                    let Some(next) = lines.next() else { break };
                    value.push(' ');
                    value.push_str(strip_toml_comment(next).trim());
                    value.truncate(value.trim_end().len());
                }
            }
            let key = unquote_toml_key(key.trim());
            let path = if table.is_empty() { key } else { format!("{table}.{key}") };
            entries.insert(path, value);
        }
        Self { entries }
    }

    /// The string, number or boolean at `path`, unless it is empty.
    pub fn get(&self, path: &str) -> Option<String> {
        let value = parse_toml_scalar(self.entries.get(path)?).ok()?;
        (!value.trim().is_empty()).then_some(value)
    }

    /// The array of strings at `path`.
    pub fn list(&self, path: &str) -> Vec<String> {
        self.entries
            .get(path)
            .and_then(|raw| parse_toml_string_array(raw).ok())
            .unwrap_or_default()
    }

    /// The names of the settings in `table`.
    pub fn keys<'a>(&'a self, table: &str) -> impl Iterator<Item = &'a str> + 'a {
        let prefix = format!("{table}.");
        self.entries.keys().filter_map(move |path| path.strip_prefix(&prefix))
    }

    /// Every setting as `path = value`, sorted, without comments or layout.
    pub fn settings(&self) -> impl Iterator<Item = String> + '_ {
        self.entries.iter().map(|(path, raw)| {
            let value = match (parse_toml_scalar(raw), parse_toml_string_array(raw)) {
                (Ok(scalar), _) => serde_json::json!(scalar),
                (_, Ok(list)) => serde_json::json!(list),
                _ => serde_json::json!(raw),
            };
            format!("{path} = {value}")
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_scalars_lists_and_tables() {
        let config = ScionToml::parse(
            "top = 1\n[ios] # note\nteam_id = \"ABC#1\" # why\nxcframeworks = [\n  \"a\", # one\n  'b',\n]\n\
             [[x]]\nk = \"1\"\n[[x]]\nk = \"2\"\n[ota.channels]\nstaging = \"\"\n",
        );
        assert_eq!(config.get("top").as_deref(), Some("1"));
        assert_eq!(config.get("ios.team_id").as_deref(), Some("ABC#1"));
        assert_eq!(config.list("ios.xcframeworks"), ["a", "b"]);
        assert_eq!(config.get("x.2.k").as_deref(), Some("2"));
        assert_eq!(config.get("ota.channels.staging"), None);
        assert_eq!(config.get("absent"), None);
    }

    #[test]
    fn settings_ignore_order_comments_and_quoting() {
        let a = ScionToml::parse("[a]\nx = \"1\"\ny = [\"p\", \"q\"]\n[b]\nz = true\n");
        let b = ScionToml::parse("# hi\n[b]\nz=true\n\n[a]\ny = [\n'p',\n'q' ]\nx = '1' # c\n");
        assert_eq!(a.settings().collect::<Vec<_>>(), b.settings().collect::<Vec<_>>());
    }

    #[test]
    fn unterminated_arrays_do_not_hang() {
        assert!(ScionToml::parse("[a]\nx = [\n\"p\",\n").list("a.x").is_empty());
    }
}
