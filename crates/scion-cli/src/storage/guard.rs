//! `scion storage guard`: runs a command only while the free-disk reserve is safe.
//!
//! [`preflight`](super::preflight) answers a question; this enforces the answer. It refuses to start
//! what is projected to break the reserve, watches the disk while the command runs, ends the whole
//! process group if the reserve is reached, and can clear what the build replaced.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use serde::Serialize;

use super::{GIB, estimate_build, free_disk_bytes, load_budget, own_target_roots};
use crate::build_lock;
use crate::cache::{self, PruneOptions};
use crate::paths::home_dir;
use crate::ship::format_bytes;

/// The guard refused or ended the command. `EX_TEMPFAIL`: the same command can succeed later.
pub const REFUSED: i32 = 75;

const WATCH_INTERVAL: Duration = Duration::from_secs(1);

const USAGE: &str = "usage: scion storage guard [--need-gb N] [--min-free-gb N] [--batch] [--clean] [--log <file>] \
                     [--json] [-- <command>...]";

/// What the free disk allows. Each level is a multiple of the reserve: 10, 15, 20 and 30 GiB for
/// the default one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Level {
    /// Below the reserve: nothing starts, and what runs is ended.
    Stop,
    /// Nothing new starts.
    Suspend,
    /// No further batch starts; a single build may.
    Pause,
    /// Everything may run, close to the limits.
    Monitor,
    /// Everything may run.
    Normal,
}

fn level(free: u64, reserve: u64) -> Level {
    let at_least = |tenths: u64| free >= reserve / 10 * tenths;
    match () {
        () if free < reserve => Level::Stop,
        () if !at_least(15) => Level::Suspend,
        () if !at_least(20) => Level::Pause,
        () if !at_least(30) => Level::Monitor,
        () => Level::Normal,
    }
}

/// Why nothing may start, or the level it starts at. An unknown amount of free disk is a refusal.
fn decide(free: Option<u64>, need: u64, reserve: u64, batch: bool) -> Result<Level, String> {
    if reserve == 0 {
        return Ok(Level::Normal);
    }
    let free = free.ok_or("free disk could not be measured with `df`")?;
    let level = level(free, reserve);
    let has = format!(
        "{} are free and {} must stay free",
        format_bytes(free),
        format_bytes(reserve)
    );
    if level == Level::Stop {
        return Err(has);
    }
    if level == Level::Suspend {
        return Err(format!(
            "{has}: no new builds below {}",
            format_bytes(reserve / 10 * 15)
        ));
    }
    if batch && level == Level::Pause {
        return Err(format!(
            "{has}: no further batch below {}",
            format_bytes(reserve / 10 * 20)
        ));
    }
    if free.saturating_sub(need) < reserve {
        return Err(format!("it may write {}, {has}", format_bytes(need)));
    }
    Ok(level)
}

#[derive(Default)]
struct Args {
    need_gb: Option<f64>,
    min_free_gb: f64,
    batch: bool,
    clean: bool,
    json: bool,
    log: Option<PathBuf>,
    command: Vec<String>,
}

fn parse(args: &[String]) -> Result<Args, String> {
    let mut out = Args::default();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut gb = || {
            let value = it
                .next()
                .and_then(|v| v.parse::<f64>().ok())
                .filter(|v| v.is_finite() && *v >= 0.0);
            value.ok_or(format!("{arg} needs a number of GiB\n{USAGE}"))
        };
        match arg.as_str() {
            "--need-gb" => out.need_gb = Some(gb()?),
            "--min-free-gb" => out.min_free_gb = gb()?,
            "--batch" => out.batch = true,
            "--clean" => out.clean = true,
            "--json" => out.json = true,
            "--log" => {
                out.log = Some(
                    it.next()
                        .ok_or(format!("--log needs a file\n{USAGE}"))?
                        .into(),
                )
            }
            "--" => {
                out.command = it.cloned().collect();
                break;
            }
            other => return Err(format!("unexpected argument `{other}`\n{USAGE}")),
        }
    }
    Ok(out)
}

/// What happened, as `--json` prints it and `--log` appends it.
#[derive(Debug, Serialize)]
struct Record {
    outcome: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    level: Option<Level>,
    reserve_bytes: u64,
    need_bytes: u64,
    need_basis: String,
    free_before: Option<u64>,
    /// The least that was seen while the command ran.
    free_lowest: Option<u64>,
    free_after: Option<u64>,
    /// What `--clean` removed: units that this or an earlier build replaced.
    cleaned_bytes: u64,
    seconds: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    exit: Option<i32>,
    command: Vec<String>,
}

/// Runs `scion storage guard` and returns the exit code: that of the command, [`REFUSED`] when the
/// reserve forbids it, 1 for a wrong call.
pub fn run(args: &[String]) -> i32 {
    if super::asks_for_help(args) {
        println!("{USAGE}");
        return 0;
    }
    let args = match parse(args) {
        Ok(args) => args,
        Err(err) => {
            eprintln!("{err}");
            return 1;
        }
    };
    let here = Path::new(".");
    // The flag can only ask for more than the budget does.
    let reserve = (load_budget().min_free_gb.max(args.min_free_gb) * GIB) as u64;
    let (need, basis) = match args.need_gb {
        Some(gb) => ((gb * GIB) as u64, "as given".to_string()),
        None => estimate_build(&own_target_roots(here), None),
    };
    let free = || free_disk_bytes(&home_dir());
    let mut record = Record {
        outcome: "allowed",
        reason: None,
        level: None,
        reserve_bytes: reserve,
        need_bytes: need,
        need_basis: basis,
        free_before: free(),
        free_lowest: None,
        free_after: None,
        cleaned_bytes: 0,
        seconds: 0.0,
        exit: None,
        command: args.command.clone(),
    };
    let mut verdict = decide(record.free_before, need, reserve, args.batch);
    if verdict.is_err() && args.clean {
        record.cleaned_bytes = clear_replaced(here);
        record.free_before = free();
        verdict = decide(record.free_before, need, reserve, args.batch);
    }
    let code = match verdict {
        Err(reason) => {
            eprintln!("scion storage guard: refused: {reason}; see `scion storage`");
            (record.outcome, record.reason) = ("refused", Some(reason));
            REFUSED
        }
        Ok(level) => {
            record.level = Some(level);
            if args.command.is_empty() {
                0
            } else {
                supervise(&args, reserve, &mut record)
            }
        }
    };
    if let Some(log) = &args.log
        && let Err(err) = append(log, &record)
    {
        eprintln!("scion storage guard: {}: {err}", log.display());
    }
    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&record).unwrap_or_default()
        );
    } else if args.command.is_empty() && code == 0 {
        println!(
            "ok: {} free, at most {} needed, {} must stay free",
            record
                .free_before
                .map_or_else(|| "unknown".to_string(), format_bytes),
            format_bytes(need),
            format_bytes(reserve)
        );
    }
    code
}

fn supervise(args: &Args, reserve: u64, record: &mut Record) -> i32 {
    let started = Instant::now();
    let mut lowest = record.free_before;
    let mut looked = Instant::now();
    let mut breach = None;
    let mut command = Command::new(&args.command[0]);
    command.args(&args.command[1..]);
    let status = build_lock::status_while(&mut command, &mut || {
        if looked.elapsed() < WATCH_INTERVAL {
            return true;
        }
        looked = Instant::now();
        let Some(free) = free_disk_bytes(&home_dir()) else {
            return true; // One failed look; the command started above the reserve.
        };
        lowest = Some(lowest.map_or(free, |low| low.min(free)));
        if free < reserve {
            breach = Some(free);
        }
        breach.is_none()
    });
    record.seconds = started.elapsed().as_secs_f64();
    let code = match (status, breach) {
        (_, Some(free)) => {
            let reason = format!(
                "{} free, {} must stay free",
                format_bytes(free),
                format_bytes(reserve)
            );
            eprintln!("scion storage guard: ended the command: {reason}; see `scion storage`");
            (record.outcome, record.reason) = ("stopped", Some(reason));
            REFUSED
        }
        (Ok(status), None) => {
            record.outcome = "ran";
            status.code().unwrap_or(1)
        }
        (Err(err), None) => {
            eprintln!("scion storage guard: {}: {err}", args.command[0]);
            (record.outcome, record.reason) = ("failed", Some(err.to_string()));
            127
        }
    };
    record.exit = Some(code);
    if args.clean {
        record.cleaned_bytes += clear_replaced(Path::new("."));
    }
    record.free_lowest = lowest;
    record.free_after = free_disk_bytes(&home_dir());
    code
}

/// Removes the units a newer build replaced, as `scion storage clean --build` does, and returns
/// their size. What cannot be cleared now stays for the next time.
fn clear_replaced(here: &Path) -> u64 {
    let Ok(build_dir) = build_lock::build_dir_of(here) else {
        return 0;
    };
    if build_lock::outer_cargo_uses(&build_dir) {
        return 0;
    }
    let Ok(_lock) = build_lock::hold(here, None, "scion storage guard --clean") else {
        return 0;
    };
    let opts = PruneOptions {
        max_age_days: None,
        max_bytes: None,
        all: false,
        dry_run: false,
    };
    let report = cache::prune_build_dir(&build_dir, Duration::ZERO, &opts);
    report.before_bytes.saturating_sub(report.after_bytes)
}

fn append(log: &Path, record: &Record) -> std::io::Result<()> {
    let mut line = serde_json::to_string(record)?;
    line.push('\n');
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)?
        .write_all(line.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    const G: u64 = 1 << 30;

    #[test]
    fn the_levels_are_10_15_20_and_30_gib_for_the_default_reserve() {
        let at = |gib: f64| level((gib * GIB) as u64, 10 * G);
        assert_eq!(at(0.1), Level::Stop);
        assert_eq!(at(9.99), Level::Stop);
        assert_eq!(at(10.0), Level::Suspend);
        assert_eq!(at(14.99), Level::Suspend);
        assert_eq!(at(15.0), Level::Pause);
        assert_eq!(at(19.99), Level::Pause);
        assert_eq!(at(20.0), Level::Monitor);
        assert_eq!(at(29.99), Level::Monitor);
        assert_eq!(at(30.0), Level::Normal);
    }

    #[test]
    fn nothing_starts_that_may_not_leave_the_reserve() {
        let ask = |free: u64, need: u64, batch| decide(Some(free * G), need * G, 10 * G, batch);
        assert_eq!(ask(40, 1, true), Ok(Level::Normal));
        assert_eq!(ask(17, 1, false), Ok(Level::Pause));
        assert!(ask(17, 1, true).unwrap_err().contains("no further batch"));
        assert!(ask(12, 0, false).unwrap_err().contains("no new builds"));
        assert!(ask(9, 0, false).is_err());
        // 40 GiB are plenty, unless the command needs 31 of them.
        assert_eq!(ask(40, 30, false), Ok(Level::Normal));
        assert!(ask(40, 31, false).unwrap_err().contains("may write"));
        assert!(
            decide(None, 0, 10 * G, false).is_err(),
            "unknown is not enough"
        );
        assert_eq!(
            decide(None, 0, 0, true),
            Ok(Level::Normal),
            "the owner turned the reserve off"
        );
    }

    #[test]
    fn the_command_starts_after_the_dashes() {
        let of = |text: &str| parse(&text.split(' ').map(str::to_string).collect::<Vec<_>>());
        let args = of("--need-gb 0.5 --clean -- cargo test --json").unwrap();
        assert_eq!(
            (args.need_gb, args.clean, args.json, args.command.len()),
            (Some(0.5), true, false, 3)
        );
        assert!(of("--need-gb nan").is_err());
        assert!(of("--need-gb -1").is_err());
        assert!(of("cargo test").is_err());
    }
}
