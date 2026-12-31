//! Per-command `--help` and the unknown-command message, cut from the full help text so an agent
//! reads a few lines instead of all of it.

/// Commands that print a more detailed `--help` themselves.
const OWN_HELP: &[&str] = &["api", "deploy", "devices", "knowledge", "phonycode", "run", "storage"];

/// The usage lines of `args[0]` when `args` asks for its help and the command has none of its own.
///
/// `full` is the text of `scion --help`: commands start at column 4, their continuation is deeper.
#[must_use]
pub fn requested<'a>(full: &'a str, args: &'a [String]) -> Option<String> {
    let (command, rest) = args.split_first()?;
    // What follows `--` belongs to the command `build-lock run` starts.
    let mut own = rest.iter().take_while(|a| *a != "--");
    if OWN_HELP.contains(&command.as_str()) || !own.any(|a| a == "-h" || a == "--help") {
        return None;
    }
    let mut out = String::new();
    let mut inside = false;
    for line in commands_section(full).lines() {
        if let Some(name) = command_name(line) {
            inside = name == command;
        }
        if inside {
            out.push_str(line);
            out.push('\n');
        }
    }
    (!out.is_empty()).then(|| format!("USAGE: scion\n{out}"))
}

/// The message for a command that does not exist: the closest one and the names of the rest.
#[must_use]
pub fn unknown_command(full: &str, given: &str) -> String {
    let mut names: Vec<&str> = commands_section(full).lines().filter_map(command_name).collect();
    names.dedup();
    let near = names
        .iter()
        .map(|name| (crate::api::edit_distance(given, name), *name))
        .min()
        .filter(|(distance, name)| *distance <= 2 && *distance < name.len())
        .map_or(String::new(), |(_, name)| format!("; did you mean `scion {name}`?"));
    format!(
        "error: unknown subcommand '{given}'{near}\ncommands: {}\n`scion <command> --help` for one of them",
        names.join(" ")
    )
}

fn commands_section(full: &str) -> &str {
    full.split_once("COMMANDS:\n").map_or("", |(_, section)| section)
}

fn command_name(line: &str) -> Option<&str> {
    let line = line.strip_prefix("    ")?;
    line.starts_with(|c: char| c.is_ascii_lowercase()).then(|| line.split_whitespace().next())?
}

/// The options of the commands that read them one by one and would not notice one they do not know:
/// `scion verify --root app` would audit something else and pass. The other commands refuse those
/// themselves. `=` after a name: it takes a value; `#`: a number. The last part is how many arguments
/// that are no options it takes. `--with-local-ai` is known here so that its command can say why it is
/// unsupported ([`crate::ai::local_ai_refusal`]).
const OPTIONS: &[(&str, &[&str], usize)] = &[
    ("add", &["--list"], usize::MAX),
    ("ai init", &["--backend="], 1),
    ("ai test", &["--package=", "--with-local-ai", "--backend="], 0),
    (
        "bench",
        &["--platform=", "--seconds#", "--max-p99-ms#", "--max-dropped#", "--budget-multiplier#", "--hz#", "--package=", "--json", "--debug"],
        usize::MAX,
    ),
    ("build", &["--release", "--platform=", "--package=", "--dir=", "--abi=", "--with-local-ai"], 0),
    ("check", &["--strict", "--static-only", "--json", "--require-tools", "--backend="], 1),
    (
        "dev",
        &[
            "--dir=", "--package=", "--device=", "--host=", "--port#", "--platform=", "--once", "--screen=", "--backend=", "--qr",
            "--no-watch", "--no-install", "--window=", "--guest=", "--entry=", "--keys=", "--token=",
        ],
        0,
    ),
    ("device boot", &["--platform=", "--id="], 0),
    ("device list", &[], 0),
    ("device screenshot", &["--platform=", "--id=", "--out="], 0),
    ("device tap", &["--platform=", "--id=", "--x#", "--y#"], 0),
    ("devices", &["--ios", "--json"], 0),
    (
        "devtools",
        &[
            "--port#", "--http-port#", "--tui", "--json", "--seconds#", "--no-open", "--snapshot", "--inspect=", "--inspect-mode=",
            "--overlay=",
        ],
        0,
    ),
    ("doctor", &["--dir=", "--json"], 0),
    ("gc", &["--max-age-days#", "--dry-run"], 0),
    ("go", &["--dir=", "--package=", "--host=", "--port#", "--once"], 1),
    ("identity", &["--tolerance#", "--width#", "--json"], 0),
    ("mcp", &["--root=", "--read-only", "--allow-network", "--host=", "--port#"], 0),
    ("lock", &["--dir=", "--check", "--store"], 0),
    ("new", &["--dir=", "--scion-path=", "--template=", "--architecture=", "--methodology=", "--with-skills"], 1),
    ("new feature", &[], 1),
    ("new screen", &["--feature="], 1),
    ("sdk import-ios", &["--dir=", "--json"], 1),
    ("sdk ios-status", &["--dir=", "--json"], 0),
    ("sdk pin", &["--dir=", "--json"], 0),
    ("sdk status", &["--dir=", "--json"], 0),
    ("sdk verify", &["--dir=", "--json"], 0),
    (
        "ship",
        &[
            "--platform=", "--stage=", "--status", "--json", "--go", "--guest=", "--wasm=", "--force-rebuild", "--dir=", "--package=",
            "--out-dir=", "--version=", "--build-number#", "--bundle-id=", "--format=", "--abi=", "--ad-hoc", "--dry-run", "--strict",
            "--static-only", "--with-local-ai", "--cloud", "--tart-image=", "--upload", "--export-archive", "--p12=", "--cert=", "--key=",
            "--provisioning-profile=", "--identity=", "--team-id=", "--keystore=", "--ks-alias=",
            "--allow-provisioning-updates",
        ],
        0,
    ),
    ("skills install", &["--target=", "--skill="], 1),
    ("skills list", &[], 0),
    ("ui eject", &["--force", "--path="], 1),
    ("ui list", &[], 0),
    ("verify", &["--dir=", "--all-screens", "--screen=", "--gate", "--reference", "--summary", "--native", "--device=", "--look=", "--out=", "--baseline=", "--write-baseline"], 0),
    ("web", &["--release", "--dev-bridge", "--features="], 3),
];

/// The arguments of a command that are no options and no values of them, in order.
///
/// `args` starts with the command. `Ok(None)` for a command that is not in [`OPTIONS`].
///
/// # Errors
/// When there is an option the command does not have, one without its value or with two, or an argument
/// too many.
pub fn operands(args: &[String]) -> Result<Option<Vec<&str>>, String> {
    let [command, rest @ ..] = args else { return Ok(None) };
    let entry = |name: &str| OPTIONS.iter().find(|(known, ..)| *known == name);
    let with_action = rest.first().and_then(|action| entry(&format!("{command} {action}")));
    let Some((name, options, most)) = with_action.or_else(|| entry(command)) else { return Ok(None) };
    // `scion build --ios` has another parser, which knows its options.
    let has_other_parser = command == "build" && rest.iter().any(|a| a == "--ios");
    let prints_its_help = OWN_HELP.contains(&command.as_str()) && rest.iter().any(|a| a == "-h" || a == "--help");
    if has_other_parser || prints_its_help {
        return Ok(None);
    }

    let mut found = Vec::new();
    let mut given_before = Vec::new();
    let mut rest = rest[usize::from(with_action.is_some())..].iter();
    while let Some(arg) = rest.next() {
        if *name == "ai test" && arg == "--" {
            break;
        }
        if !arg.starts_with('-') {
            found.push(arg.as_str());
            continue;
        }
        // What follows `=` can be a secret.
        let given = arg.split('=').next().unwrap_or_default();
        let Some(option) = options.iter().find(|option| option.trim_end_matches(['=', '#']) == given) else {
            let known: Vec<&str> = options.iter().map(|option| option.trim_end_matches(['=', '#'])).collect();
            let known = if known.is_empty() { "it has none".to_string() } else { format!("expected one of: {}", known.join(" ")) };
            return Err(format!("unknown option '{given}' for `scion {name}` ({known})"));
        };
        if arg.len() > given.len() {
            return Err(format!("write the value of {given} as an argument of its own: `{given} <value>`"));
        }
        if option.ends_with(['=', '#']) {
            let Some(value) = rest.next().filter(|value| !value.starts_with("--")) else {
                return Err(format!("{given} expects a value"));
            };
            if option.ends_with('#') && value.parse::<f64>().is_err() {
                return Err(format!("{given} expects a number, not '{value}'"));
            }
            // The commands read the first one, and would drop the other without a word.
            if given_before.contains(&given) {
                return Err(format!("{given} is given twice"));
            }
            given_before.push(given);
        }
    }
    if let Some(extra) = found.get(*most) {
        return Err(format!("unexpected argument '{extra}' for `scion {name}`"));
    }
    Ok(Some(found))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(line: &str) -> Result<Option<Vec<String>>, String> {
        let args: Vec<String> = line.split_whitespace().map(str::to_string).collect();
        operands(&args).map(|found| found.map(|found| found.into_iter().map(str::to_string).collect()))
    }

    #[test]
    fn what_a_command_does_not_know_is_refused() {
        for (line, reason) in [
            ("verify --root app", "unknown option '--root' for `scion verify` (expected one of: --dir --all-screens --screen"),
            ("verify app", "unexpected argument 'app' for `scion verify`"),
            ("verify --dir", "--dir expects a value"),
            ("verify --dir --summary", "--dir expects a value"),
            ("verify --dir=app", "write the value of --dir as an argument of its own"),
            ("check --strikt", "unknown option '--strikt'"),
            ("check one two", "unexpected argument 'two'"),
            ("identity --tolerance 0,5", "--tolerance expects a number, not '0,5'"),
            ("bench --max-p99-ms fast", "--max-p99-ms expects a number"),
            ("gc --dryrun", "unknown option '--dryrun'"),
            ("skills list --all", "unknown option '--all' for `scion skills list` (it has none)"),
            ("new demo --architecture", "--architecture expects a value"),
        ] {
            assert!(read(line).unwrap_err().starts_with(reason), "{line}: {:?}", read(line));
        }
        assert!(!read("ship --keystore-password=hunter2").unwrap_err().contains("hunter2"));
    }

    #[test]
    fn a_value_is_not_taken_for_an_argument() {
        let found = |line: &str| read(line).unwrap().unwrap();
        assert_eq!(found("check --backend cargo"), [""; 0]);
        assert_eq!(found("check --backend cargo app --strict"), ["app"]);
        assert_eq!(found("skills install --target claude"), [""; 0]);
        assert_eq!(found("new screen notes --feature home"), ["notes"]);
        assert_eq!(found("device tap --platform ios --id x --x -5 --y 7.5"), [""; 0]);
        assert_eq!(found("ai test --package app -- --nocapture name"), [""; 0]);
        assert_eq!(read("build --ios --whatever"), Ok(None));
        assert_eq!(read("knowledge --whatever"), Ok(None));
        assert_eq!(read("devices --help"), Ok(None));
    }
}
