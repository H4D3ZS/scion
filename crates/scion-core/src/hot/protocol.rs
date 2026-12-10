//! `scion dev` hot-reload messages, sent as binary WebSocket frames to the on-device `DevTools`
//! server (port 9339), and the JSON result the device posts back.
//!
//! Frame layout: `b"SCHT"`, a version byte, a kind byte, a little-endian `u64` build id, then the
//! kind's fields (`u32` length-prefixed byte strings).

/// Frame magic.
pub const MAGIC: &[u8; 4] = b"SCHT";
/// Protocol version.
pub const VERSION: u8 = 1;
/// Largest hot-reload frame the device accepts (a debug guest `.wasm` plus headroom).
pub const MAX_FRAME: usize = 96 << 20;

/// Shader source language.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShaderLang {
    /// Metal Shading Language: replaces the whole shader library on iOS.
    Metal,
    /// AGSL: replaces one preset's `main` on Android 13+.
    Agsl,
}

/// A shader source to swap in live.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShaderSource {
    /// Language.
    pub lang: ShaderLang,
    /// File stem (`aurora`, `ripple`, `foil`, `grain` for AGSL presets; any name for Metal).
    pub name: String,
    /// Source text.
    pub source: String,
}

/// Where a diagnostic came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiagnosticKind {
    /// `rustc` rejected the guest.
    Build,
    /// The new guest trapped or failed to instantiate.
    Trap,
    /// A shader failed to compile on device.
    Shader,
    /// A token file could not be read.
    Token,
}

impl DiagnosticKind {
    const fn code(self) -> u8 {
        match self {
            Self::Build => 0,
            Self::Trap => 1,
            Self::Shader => 2,
            Self::Token => 3,
        }
    }

    const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Build),
            1 => Some(Self::Trap),
            2 => Some(Self::Shader),
            3 => Some(Self::Token),
            _ => None,
        }
    }

    /// Short label for banners and terminals.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Build => "build failed",
            Self::Trap => "reload trapped",
            Self::Shader => "shader error",
            Self::Token => "token error",
        }
    }
}

/// A build or runtime problem shown in the dismissible on-device banner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HotDiagnostic {
    /// Origin.
    pub kind: DiagnosticKind,
    /// Source file (empty when unknown).
    pub file: String,
    /// 1-based line (0 when unknown).
    pub line: u32,
    /// 1-based column (0 when unknown).
    pub column: u32,
    /// Message.
    pub message: String,
}

impl HotDiagnostic {
    /// A diagnostic with no source location.
    #[must_use]
    pub fn new(kind: DiagnosticKind, message: impl Into<String>) -> Self {
        Self { kind, file: String::new(), line: 0, column: 0, message: message.into() }
    }

    /// `file:line:column` (or empty).
    #[must_use]
    pub fn location(&self) -> String {
        match (self.file.is_empty(), self.line) {
            (true, _) => String::new(),
            (false, 0) => self.file.clone(),
            (false, line) => format!("{}:{line}:{}", self.file, self.column.max(1)),
        }
    }
}

impl std::fmt::Display for HotDiagnostic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.location().as_str() {
            "" => write!(f, "{}: {}", self.kind.label(), self.message),
            at => write!(f, "{}: {at}: {}", self.kind.label(), self.message),
        }
    }
}

/// A `scion dev` control message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HotMessage {
    /// Snapshot state, swap in the new guest, rehydrate, patch views in place.
    ReloadWasm {
        /// Build id echoed in the result.
        build_id: u64,
        /// Guest module.
        wasm: Vec<u8>,
    },
    /// Cancel tasks, drop all state, run the new guest from scratch, patch views in place.
    RestartWasm {
        /// Build id echoed in the result.
        build_id: u64,
        /// Guest module.
        wasm: Vec<u8>,
    },
    /// Swap design tokens and / or shader sources with no Rust compile.
    PatchAssets {
        /// Build id echoed in the result.
        build_id: u64,
        /// `(token name, value)`; values are `#RRGGBB[AA]`, `0xRRGGBBAA` or a number.
        tokens: Vec<(String, String)>,
        /// Shader sources.
        shaders: Vec<ShaderSource>,
    },
    /// Show a build error in the on-device banner.
    BuildError {
        /// Build id echoed in the result.
        build_id: u64,
        /// The first error.
        diagnostic: HotDiagnostic,
    },
}

impl HotMessage {
    /// Build id carried by every message.
    #[must_use]
    pub const fn build_id(&self) -> u64 {
        match self {
            Self::ReloadWasm { build_id, .. }
            | Self::RestartWasm { build_id, .. }
            | Self::PatchAssets { build_id, .. }
            | Self::BuildError { build_id, .. } => *build_id,
        }
    }

    /// Result `kind` label.
    #[must_use]
    pub const fn label(&self) -> &'static str {
        match self {
            Self::ReloadWasm { .. } => "reload",
            Self::RestartWasm { .. } => "restart",
            Self::PatchAssets { .. } => "assets",
            Self::BuildError { .. } => "build_error",
        }
    }

    /// Encodes a binary frame payload.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        out.push(VERSION);
        let kind = match self {
            Self::ReloadWasm { .. } => 1,
            Self::RestartWasm { .. } => 2,
            Self::PatchAssets { .. } => 3,
            Self::BuildError { .. } => 4,
        };
        out.push(kind);
        out.extend_from_slice(&self.build_id().to_le_bytes());
        match self {
            Self::ReloadWasm { wasm, .. } | Self::RestartWasm { wasm, .. } => put(&mut out, wasm),
            Self::PatchAssets { tokens, shaders, .. } => {
                out.extend_from_slice(&(tokens.len() as u32).to_le_bytes());
                for (name, value) in tokens {
                    put(&mut out, name.as_bytes());
                    put(&mut out, value.as_bytes());
                }
                out.extend_from_slice(&(shaders.len() as u32).to_le_bytes());
                for shader in shaders {
                    out.push(match shader.lang {
                        ShaderLang::Metal => 0,
                        ShaderLang::Agsl => 1,
                    });
                    put(&mut out, shader.name.as_bytes());
                    put(&mut out, shader.source.as_bytes());
                }
            }
            Self::BuildError { diagnostic, .. } => {
                out.push(diagnostic.kind.code());
                put(&mut out, diagnostic.file.as_bytes());
                out.extend_from_slice(&diagnostic.line.to_le_bytes());
                out.extend_from_slice(&diagnostic.column.to_le_bytes());
                put(&mut out, diagnostic.message.as_bytes());
            }
        }
        out
    }

    /// Decodes [`Self::encode`] output; `None` for anything else (it came from the network, so
    /// every length is checked).
    #[must_use]
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let mut r = Reader(bytes);
        if r.take(4)? != MAGIC || r.u8()? != VERSION {
            return None;
        }
        let kind = r.u8()?;
        let build_id = u64::from_le_bytes(r.take(8)?.try_into().ok()?);
        let message = match kind {
            1 => Self::ReloadWasm { build_id, wasm: r.bytes()?.to_vec() },
            2 => Self::RestartWasm { build_id, wasm: r.bytes()?.to_vec() },
            3 => {
                let n = r.u32()? as usize;
                let mut tokens = Vec::with_capacity(n.min(1024));
                for _ in 0..n {
                    tokens.push((r.string()?, r.string()?));
                }
                let n = r.u32()? as usize;
                let mut shaders = Vec::with_capacity(n.min(64));
                for _ in 0..n {
                    let lang = match r.u8()? {
                        0 => ShaderLang::Metal,
                        1 => ShaderLang::Agsl,
                        _ => return None,
                    };
                    shaders.push(ShaderSource { lang, name: r.string()?, source: r.string()? });
                }
                Self::PatchAssets { build_id, tokens, shaders }
            }
            4 => Self::BuildError {
                build_id,
                diagnostic: HotDiagnostic {
                    kind: DiagnosticKind::from_code(r.u8()?)?,
                    file: r.string()?,
                    line: r.u32()?,
                    column: r.u32()?,
                    message: r.string()?,
                },
            },
            _ => return None,
        };
        r.0.is_empty().then_some(message)
    }
}

fn put(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(bytes);
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, tail) = self.0.split_at_checked(n)?;
        self.0 = tail;
        Some(head)
    }
    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn bytes(&mut self) -> Option<&'a [u8]> {
        let n = self.u32()? as usize;
        self.take(n)
    }
    fn string(&mut self) -> Option<String> {
        String::from_utf8(self.bytes()?.to_vec()).ok()
    }
}

/// What the device did with a [`HotMessage`], posted back as a `{"type":"hot_result",...}` JSON
/// message.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HotResult {
    /// Echoed build id.
    pub build_id: u64,
    /// [`HotMessage::label`].
    pub kind: String,
    /// Whether the new code or assets are live.
    pub ok: bool,
    /// Time on device from taking the message to the patched frame, in microseconds.
    pub apply_us: u64,
    /// Signals restored.
    pub preserved: u32,
    /// Signals that fell back to their initial value.
    pub defaulted: u32,
    /// Views kept / created / destroyed / patched by the in-place diff.
    pub reused: u32,
    /// Views created.
    pub created: u32,
    /// Views destroyed.
    pub destroyed: u32,
    /// Property ops re-sent.
    pub patched: u32,
    /// Concise warnings.
    pub warnings: Vec<String>,
    /// The failure, when `ok` is false.
    pub error: Option<HotDiagnostic>,
}

impl HotResult {
    /// The JSON message posted to `DevTools` clients.
    #[must_use]
    pub fn to_json(&self) -> String {
        use crate::devtools::json::string;
        let warnings: Vec<String> = self.warnings.iter().map(|w| string(w)).collect();
        let error = self.error.as_ref().map_or_else(
            || "null".to_string(),
            |e| format!(
                "{{\"kind\":{},\"file\":{},\"line\":{},\"column\":{},\"message\":{}}}",
                string(e.kind.label()), string(&e.file), e.line, e.column, string(&e.message)
            ),
        );
        format!(
            "{{\"type\":\"hot_result\",\"build_id\":{},\"kind\":{},\"ok\":{},\"apply_us\":{},\"preserved\":{},\"defaulted\":{},\"reused\":{},\"created\":{},\"destroyed\":{},\"patched\":{},\"warnings\":[{}],\"error\":{error}}}",
            self.build_id, string(&self.kind), self.ok, self.apply_us, self.preserved, self.defaulted,
            self.reused, self.created, self.destroyed, self.patched, warnings.join(",")
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_message_round_trips() {
        let messages = [
            HotMessage::ReloadWasm { build_id: 7, wasm: vec![0, 97, 115, 109] },
            HotMessage::RestartWasm { build_id: u64::MAX, wasm: Vec::new() },
            HotMessage::PatchAssets {
                build_id: 3,
                tokens: vec![("accent".into(), "#FF5A5F".into()), ("l".into(), "18".into())],
                shaders: vec![ShaderSource { lang: ShaderLang::Agsl, name: "aurora".into(), source: "half4 main(float2 p) {}".into() }],
            },
            HotMessage::BuildError {
                build_id: 9,
                diagnostic: HotDiagnostic { kind: DiagnosticKind::Build, file: "src/lib.rs".into(), line: 12, column: 5, message: "expected `;`".into() },
            },
        ];
        for message in messages {
            assert_eq!(HotMessage::decode(&message.encode()), Some(message));
        }
    }

    #[test]
    fn truncated_or_foreign_frames_are_rejected() {
        let full = HotMessage::ReloadWasm { build_id: 1, wasm: vec![1, 2, 3] }.encode();
        for cut in 0..full.len() {
            assert_eq!(HotMessage::decode(&full[..cut]), None, "cut at {cut}");
        }
        let mut trailing = full.clone();
        trailing.push(0);
        assert_eq!(HotMessage::decode(&trailing), None);
        assert_eq!(HotMessage::decode(b"GET / HTTP/1.1"), None);
    }

    #[test]
    fn results_are_json() {
        let result = HotResult {
            build_id: 4,
            kind: "reload".into(),
            ok: false,
            warnings: vec!["a \"quoted\" warning".into()],
            error: Some(HotDiagnostic::new(DiagnosticKind::Trap, "unreachable")),
            ..HotResult::default()
        };
        let json = result.to_json();
        assert!(json.starts_with("{\"type\":\"hot_result\",\"build_id\":4"), "{json}");
        assert!(json.contains("\\\"quoted\\\""), "{json}");
        assert!(json.contains("\"kind\":\"reload trapped\""), "{json}");
    }
}
