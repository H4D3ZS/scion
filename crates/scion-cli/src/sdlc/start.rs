//! `scion new --methodology <name>`: what a project starts with. One story that can be finished at once, about something
//! the new app does already, and what that story needs in this way of working. No empty directory and no template.

use std::fs;
use std::path::Path;

use super::{Kind, Methodology, SDLC_DIR, Settings};

/// The test of a story about an app that came without one. Writing it is the first thing to do.
const NO_TEST_YET: &str = "app::it_starts";

/// Lets the app at `root` work as `methodology`, and gives the files that are new.
///
/// # Errors
/// When the project has records or the setting already, or a file cannot be written.
pub fn begin(root: &Path, methodology: Methodology) -> Result<Vec<String>, String> {
    let is_begun = !matches!(Settings::read(root), Ok(None)) || !super::Records::read(root).all.is_empty();
    if is_begun {
        return Err(format!("this project keeps records already: change `methodology` in scion.toml ({SDLC_DIR} stays as it is)"));
    }
    let read = |file: &str| fs::read_to_string(root.join(file)).unwrap_or_default();
    let mut table = format!(
        "\n# How this project works. `scion check` says what is next, and where a record claims too much.\n[sdlc]\nmethodology = \"{}\"\n",
        methodology.name()
    );
    if matches!(methodology, Methodology::Kanban | Methodology::Devops) {
        table += "# How many stories may be in progress at once.\nwip = 3\n";
    }

    let mut files = vec![("scion.toml".to_string(), read("scion.toml") + &table)];
    let record = |kind: Kind, text: String| (format!("{SDLC_DIR}/{}/{}-0001.toml", kind.names().1, kind.names().0), text);
    let first = first_test(&read("tests/app.rs"));
    let (what, title, criterion) = match first {
        Some(_) => ("The home screen counts taps", "Tapping the button on Home counts", "One tap adds one"),
        None => ("The app starts", "The app starts", "Its first screen is there"),
    };
    let mut story = format!("title = \"{title}\"\nstate = \"in-progress\"\n");
    if methodology.needs(Kind::Requirement) {
        files.push(record(Kind::Requirement, format!("title = \"{what}\"\n")));
        story += "requirement = \"REQ-0001\"\n";
    }
    if methodology.needs(Kind::Iteration) {
        let title = if methodology == Methodology::Scrum { "First sprint" } else { "First phase" };
        files.push(record(Kind::Iteration, format!("title = \"{title}\"\nstate = \"open\"\norder = 1\n")));
        story += "iteration = \"ITER-0001\"\n";
    }
    let test = first.unwrap_or_else(|| NO_TEST_YET.to_string());
    story += &format!("\n[[criteria]]\nid = \"C1\"\ntext = \"{criterion}\"\ntest = \"{test}\"\n");
    files.push(record(Kind::Story, story));
    if !read("README.md").is_empty() {
        let line = format!(
            "- **How we work (`{}`):** what is to be done is in `{SDLC_DIR}/`, one short file each. `scion check` says what is next,\n  and `docs/PROCESS.md` in the Scion checkout explains the rest.\n",
            methodology.name()
        );
        files.push(("README.md".to_string(), read("README.md") + &line));
    }

    let mut made = Vec::new();
    for (file, text) in files {
        let path = root.join(&file);
        let is_new = !path.exists();
        let write = path.parent().map_or(Ok(()), fs::create_dir_all).and_then(|()| fs::write(&path, text));
        write.map_err(|e| format!("{}: {e}", path.display()))?;
        if is_new {
            made.push(file);
        }
    }
    Ok(made)
}

/// The first test in the source of `tests/app.rs`, as a criterion names it.
fn first_test(source: &str) -> Option<String> {
    let (_, after) = source.split_once("#[test]")?;
    let name = after.split_once("fn ")?.1.split('(').next()?.trim();
    Some(format!("app::{name}"))
}
