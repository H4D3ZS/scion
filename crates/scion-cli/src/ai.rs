//! `scion ai init`, which sets up nothing and says why, and `scion ai test`, which runs AI tests.
//!
//! `init` used to write two things. A `[ai]` section of `scion-plugin.toml` that named native archives for
//! Apple's on-device model and for llama.cpp, each with a placeholder for its digest: no such archive was
//! ever published, the engines they were for report themselves unsupported, and nothing reads the section.
//! And the increased-memory entitlement, into the app's `Entitlements.plist`: that one is read, so a store
//! build was signed for a capability the app has no use for and its profile may not allow. A command that
//! reports success for that is worse than one that refuses, so it refuses. `--with-local-ai` is refused for the
//! same reason ([`local_ai_refusal`]).

use std::path::Path;

use crate::build_cache::{BuildKind, ScionCargoRunner};
use crate::build_lock;

pub(crate) type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// An engine by the name `--backend` has for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiBackend {
    /// `HybridRouterEngine`: the engines of an app in an order, built in code.
    Hybrid,
    /// Apple's on-device model. The engine reports itself unsupported.
    AppleFm,
    /// llama.cpp. The engine reports itself unsupported.
    Llama,
    /// candle. There is no such engine.
    Candle,
    /// An OpenAI-compatible server, on the network. The one engine that answers.
    Remote,
}

impl AiBackend {
    /// Parses a `--backend` value.
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "hybrid" => Some(AiBackend::Hybrid),
            "apple-fm" | "apple_fm" | "apple" => Some(AiBackend::AppleFm),
            "llama" => Some(AiBackend::Llama),
            "candle" => Some(AiBackend::Candle),
            "remote" => Some(AiBackend::Remote),
            _ => None,
        }
    }

    /// Why `scion ai init` has nothing to set up for it.
    pub const fn nothing_to_set_up(self) -> &'static str {
        match self {
            Self::Remote => "needs no setup: build a `RemoteOpenAiEngine` with the server's address in code",
            Self::Hybrid => "needs no setup: `HybridRouterEngine::new(..)` takes the engines an app has, in code",
            Self::AppleFm => "is unsupported: Apple's on-device model has no Swift adapter yet, and the engine says so when asked",
            Self::Llama => "is unsupported: there is no binding to llama.cpp, and the engine says so when asked",
            Self::Candle => "is unsupported: there is no candle engine",
        }
    }

    /// The name `--backend` takes.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Hybrid => "hybrid",
            Self::AppleFm => "apple-fm",
            Self::Llama => "llama",
            Self::Candle => "candle",
            Self::Remote => "remote",
        }
    }
}

/// What `scion ai init` says instead of writing anything. With a backend, about that one; without, about all.
pub fn init_refusal(backend: Option<AiBackend>) -> String {
    let all = [AiBackend::Remote, AiBackend::Hybrid, AiBackend::AppleFm, AiBackend::Llama, AiBackend::Candle];
    let mut out = String::from("scion ai init: unsupported. There is nothing to set up, and nothing was written.\n");
    for engine in all.into_iter().filter(|engine| backend.is_none_or(|asked| asked == *engine)) {
        out.push_str(&format!("  {:<9} {}\n", engine.name(), engine.nothing_to_set_up()));
    }
    out.push_str(
        "It used to write a manifest that named archives nobody has published, and the increased-memory \
         entitlement, which a store build is then signed for. If an earlier run left \
         `com.apple.developer.kernel.increased-memory-limit` in Entitlements.plist, take it out unless the app \
         needs it for a reason of its own.",
    );
    out
}

/// What a `command` says to `--with-local-ai`, which `scion ship` and `scion build` take, and to
/// [`requests_local_ai`]. The flag is still known, so that a script which passes it is told this and not
/// that there is no such flag.
///
/// It turned on `local-llama`. The engines behind it were taken out, the feature is an empty list, and an
/// app that was shipped with the flag had no model in it and nothing that said so.
pub fn local_ai_refusal(command: &str) -> String {
    format!(
        "{command}: unsupported. Scion has no on-device model to build in, and nothing was built: the bindings to \
         llama.cpp did not match the library, so they were taken out, and the feature this turned on adds nothing. \
         `RemoteOpenAiEngine` is the engine that answers; it talks to an OpenAI-compatible server and needs no flag. \
         Leave out --with-local-ai (or --backend llama)"
    )
}

/// Whether `args` ask for native GGUF inference: `--with-local-ai` or `--backend llama`.
///
/// It is refused with [`local_ai_refusal`]. It used to answer a path ending in `.gguf` too, for a `--model <file.gguf>` that nothing read:
/// the suffix turned the feature on and the path went nowhere, and `--model qwen.bin` did nothing at
/// all. The tests pick their own model, so there was no one to give the path to.
pub fn requests_local_ai(args: &[String]) -> bool {
    args.iter().any(|a| a == "--with-local-ai")
        || flag_value(args, "--backend").and_then(|v| AiBackend::parse(&v))
            == Some(AiBackend::Llama)
}

/// Builds the `cargo` arguments for `scion ai test` in `root`: the project's own tests, or
/// `scion-ai`'s inside the framework workspace. Everything after `--` is passed to the tests.
pub fn ai_test_cargo_args(root: &Path, args: &[String]) -> Vec<String> {
    let split = args.iter().position(|a| a == "--").unwrap_or(args.len());
    let (own, passthrough) = args.split_at(split);
    let in_framework = root.join("crates/scion-ai/Cargo.toml").is_file();
    let package =
        flag_value(own, "--package").or_else(|| in_framework.then(|| "scion-ai".to_string()));
    let mut cargo = vec!["test".to_string()];
    if let Some(package) = package {
        cargo.extend(["-p".to_string(), package]);
    }
    cargo.extend_from_slice(passthrough);
    cargo
}

const USAGE: &str = "usage: scion ai init [path] [--backend hybrid|apple-fm|llama|candle|remote]   (sets up nothing, and says why)\n       \
                     scion ai test [--package <name>] [-- <test args>]   (--with-local-ai and --backend llama are unsupported, and it says why)";

/// Runs `scion ai init` or `scion ai test`.
pub fn run(args: &[String]) -> Result<()> {
    let [action, rest @ ..] = args else {
        return Err(USAGE.into());
    };
    match action.as_str() {
        "init" => run_init(rest),
        "test" => run_test(rest),
        _ => Err(format!("unknown `scion ai` subcommand '{action}'\n{USAGE}").into()),
    }
}

fn run_test(args: &[String]) -> Result<()> {
    if requests_local_ai(args.split(|arg| arg == "--").next().unwrap_or_default()) {
        return Err(local_ai_refusal("scion ai test").into());
    }
    let root = Path::new(".");
    let runner = ScionCargoRunner::detect(BuildKind::Host, root);
    let _lock = build_lock::hold(root, Some(runner.target_dir()), "scion ai test")?;
    let status = build_lock::status(runner.command().args(ai_test_cargo_args(root, args)))?;
    if status.success() {
        Ok(())
    } else {
        Err(crate::lockfile::why(root, "scion ai test failed".to_string()).into())
    }
}

/// Refuses, with the reason for the backend that was asked for. A wrong `--backend` is still a wrong one.
fn run_init(rest: &[String]) -> Result<()> {
    let backend = match flag_value(rest, "--backend") {
        Some(v) => Some(AiBackend::parse(&v).ok_or("invalid --backend (expected hybrid|apple-fm|llama|candle|remote)")?),
        None => None,
    };
    Err(init_refusal(backend).into())
}

fn flag_value(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .cloned()
}
