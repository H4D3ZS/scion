//! `scion knowledge approval`: writes what a person signs, and prints the line that signs it. Nobody copies a hash.
//! And what `scion knowledge receipt STORY-0001` and `REL-0001` stand for.

use std::fs;
use std::path::Path;

use super::chain::{APPROVERS, Chain, DIR, NAMESPACE, People, is_person};
use super::rules::{criterion_hash, stories_of};
use super::text::text;
use super::{Kind, Records, Settings, source};
use crate::go::sha256_hex;
use crate::receipts::git;

const USAGE: &str = "usage: scion knowledge approval <REQ-0001|ITER-0001|STORY-0001|REL-0001> [--by <name>] [--because <why>] [--reject]
       scion knowledge approval approvers --add <name> --key <key.pub> | --remove <name> [--by <name>] [--because <why>]
Writes what is to be signed, for the record as it is now, and prints the command that signs it. It signs nothing itself.
Takes --root <dir> (default: the current directory).";

/// The command with which a person signs `file`.
pub(super) fn how_to_sign(file: &str) -> String {
    format!("`ssh-keygen -Y sign -n {NAMESPACE} -f <key> {file}`")
}

/// Whether `named` is a story, one of its criteria or a release: something whose tests can be run.
pub(crate) fn is_record(named: &str) -> bool {
    matches!(Kind::of(named.split('/').next().unwrap_or(named)), Some(Kind::Story | Kind::Release))
}

/// The tests that `named` stands for: the criterion, what a receipt of it is bound to, and the test.
///
/// # Errors
/// When there is no such record, or nothing in it names a test.
pub(crate) fn tests_of(root: &Path, named: &str) -> Result<Vec<(String, String, String)>, String> {
    let records = Records::read(root);
    let id = named.split('/').next().unwrap_or(named);
    if records.find(id).is_none() {
        let broken = records.broken.iter().find(|(file, _)| file.contains(id));
        return Err(broken.map_or_else(|| format!("there is no {id} in docs/sdlc"), |(file, why)| format!("{file}: {why}")));
    }
    let mut found = Vec::new();
    for story in stories_of(&records, id) {
        for criterion in &story.criteria {
            let whole = format!("{}/{}", story.id, text(criterion, "id").unwrap_or_default());
            if let Some(test) = text(criterion, "test").filter(|_| named == id || named == whole) {
                found.push((whole, criterion_hash(&story.id, criterion), test.to_string()));
            }
        }
    }
    if found.is_empty() { Err(format!("{named} names no test: add `test = \"module::test_name\"` to a criterion")) } else { Ok(found) }
}

/// Runs `scion knowledge approval`.
///
/// # Errors
/// On bad usage, when the chain is not whole, or when what is to be approved is not there or not committed.
pub fn approval(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let (mut root, mut about, mut is_reject) = (Path::new(".").to_path_buf(), None, false);
    let [mut by, mut because, mut add, mut key, mut remove]: [Option<String>; 5] = Default::default();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let mut value = || rest.next().cloned().ok_or_else(|| format!("{arg} needs a value\n{USAGE}"));
        match arg.as_str() {
            "--root" => root = value()?.into(),
            "--by" => by = Some(value()?),
            "--because" => because = Some(value()?),
            "--add" => add = Some(value()?),
            "--key" => key = Some(value()?),
            "--remove" => remove = Some(value()?),
            "--reject" => is_reject = true,
            other if about.is_none() && !other.starts_with('-') => about = Some(other.to_string()),
            other => return Err(format!("unexpected argument `{other}`\n{USAGE}").into()),
        }
    }
    let about = about.ok_or(USAGE)?;
    if !matches!(Settings::read(&root), Ok(Some(_))) {
        return Err("this project keeps no records: add `[sdlc]` with `methodology = \"agile\"` to scion.toml".into());
    }
    let chain = Chain::read(&root);
    if let Some(why) = chain.trouble.clone().or_else(|| chain.findings.first().map(|found| format!("{}: {}", found.file, found.message))) {
        return Err(format!("the next entry has to name all before it, and the chain is not whole. {why}").into());
    }
    let names = |people: &People| people.iter().filter_map(|person| person.split(' ').next()).map(str::to_string).collect::<Vec<_>>();
    let may = names(&chain.people);
    let by = match (by, &may[..]) {
        (Some(by), _) => by,
        (None, [one]) => one.clone(),
        (None, []) => add.clone().ok_or("nobody may approve yet: `scion knowledge approval approvers --add <name> --key <key.pub>` makes the first list")?,
        (None, _) => return Err(format!("say who signs: --by {}", may.join(" or --by ")).into()),
    };
    if !may.is_empty() && !may.contains(&by) {
        return Err(format!("{by} may not approve; {} may", may.join(" and ")).into());
    }
    let mut lines = vec![("about", quoted(&about)), ("decision", quoted(if is_reject { "reject" } else { "approve" })), ("by", quoted(&by))];
    if is_reject && because.is_none() {
        return Err("say why: --because \"...\"".into());
    }
    let mut knows = String::new();
    let what = if about == APPROVERS {
        let mut people = chain.people.clone();
        match (add, key, remove) {
            (Some(name), Some(key), None) => {
                let public = fs::read_to_string(&key).map_err(|e| format!("{key}: {e}"))?;
                let person = format!("{name} {}", public.split_whitespace().take(2).collect::<Vec<_>>().join(" "));
                if !is_person(&person) {
                    return Err(format!("{key} is not one public key, as in `ssh-ed25519 AAAA...`, or `{name}` is not a name of letters and digits").into());
                }
                people.insert(person);
            }
            (None, None, Some(name)) if may.contains(&name) => people.retain(|person| person.split(' ').next() != Some(name.as_str())),
            (None, None, Some(name)) => return Err(format!("{name} is not in the list").into()),
            _ => return Err(USAGE.into()),
        }
        if people.is_empty() || is_reject {
            return Err("a list has at least one name in it, and is changed by the next list".into());
        }
        if chain.ends().is_empty() {
            // The same person begins each of their projects with the same words. Without this, two chains in one repository would be one.
            let mut bytes = [0_u8; 16];
            getrandom::getrandom(&mut bytes).map_err(|e| format!("no randomness to begin the chain with: {e}"))?;
            lines.push(("begins", quoted(&sha256_hex(&bytes)[..32])));
        }
        lines.push((APPROVERS, list(&people.iter().cloned().collect::<Vec<_>>())));
        format!("that {} may approve", names(&people).join(", "))
    } else {
        let records = Records::read(&root);
        let record = records.find(&about).ok_or_else(|| format!("there is no {about} in docs/sdlc\n{USAGE}"))?;
        lines.push(("record", quoted(&records.digest(record))));
        if record.kind == Kind::Release {
            let changed = git(&root, &["status", "--porcelain", "--", ".", ":(exclude)docs/sdlc"])?;
            if !changed.trim().is_empty() {
                return Err(format!("a release is of a source that others can have too: commit first\n{}", changed.trim_end()).into());
            }
            let (now, stories) = (source(&root)?, super::list(&record.keys, "scope").into_iter().map(str::to_string).collect::<Vec<_>>());
            let despite = if is_reject { Vec::new() } else { chain.rejected_before(&about, &stories, &now) };
            lines.extend([("source", list(&now)), ("stories", list(&stories))]);
            if !despite.is_empty() {
                knows = format!("\nThe same work was rejected, and whoever signs this says that they know:\n  {}", despite.join("\n  "));
                lines.push(("despite", list(&despite)));
            }
        }
        let with: Vec<&str> = stories_of(&records, &about).into_iter().filter(|story| story.id != about).map(|story| story.id.as_str()).collect();
        let with = if with.is_empty() { String::new() } else { format!(" with {}", with.join(", ")) };
        format!("{} as it is now{with}", record.file)
    };
    if let Some(because) = because {
        lines.push(("because", quoted(&because)));
    }
    lines.push(("after", list(&chain.ends())));
    let entry = lines.into_iter().map(|(key, value)| format!("{key} = {value}\n")).collect::<String>();
    // Another draft of the same is of a text or a chain that is no more.
    for draft in chain.drafts.iter().filter(|draft| draft.about == about && draft.by == by) {
        fs::remove_file(root.join(&draft.file)).map_err(|e| format!("{}: {e}", draft.file))?;
    }
    let file = format!("{DIR}/{about}-{}.toml", &sha256_hex(entry.as_bytes())[..12]);
    fs::create_dir_all(root.join(DIR)).and_then(|()| fs::write(root.join(&file), entry)).map_err(|e| format!("{file}: {e}"))?;
    let copy = chain.of_twins();
    let copy = if copy.is_empty() { copy } else { format!("\nDo not sign yet: {copy}.") };
    println!("{file} {} {what}. It counts once {by} has signed it:\n  {}\nThen commit it with its .sig.{knows}{copy}", if is_reject { "rejects" } else { "approves" }, how_to_sign(&file).trim_matches('`'));
    Ok(())
}

fn quoted(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', " "))
}

fn list(values: &[String]) -> String {
    format!("[{}]", values.iter().map(|value| quoted(value)).collect::<Vec<_>>().join(", "))
}
