//! What a component keeps for itself is made with `component_state`. In an ordinary signal it counts as something that somebody typed:
//! if there is one component more when the app is built again for the dark, the whole screen starts afresh, and the draft beside the
//! component is gone with it. This reads the source, so it finds a component that no other test uses.

use std::path::Path;

/// Where a component makes an ordinary signal, and why that is right.
const ORDINARY: [(&str, &str, &str); 11] = [
    ("contracts.rs", "", "all of it: examples, written as an app writes them"),
    ("controls.rs", "let turned_to = cx.use_state(", "restored where it fits, and never missed"),
    ("kit/command_palette.rs", "let query = cx.create_signal(", "somebody typed it"),
    ("kit/data_table.rs", "let filter = cx.create_signal(", "somebody typed it"),
    ("validate.rs", "value: cx.create_signal(", "somebody typed it"),
    ("validate.rs", "showing: cx.create_signal(", "goes with what was typed in the field"),
    ("validate.rs", "external: cx.create_signal(", "goes with what was typed in the field"),
    ("validate.rs", "rules: cx.create_signal(", "the app gives it at every build"),
    ("validate.rs", "fields: cx.create_signal(", "the app gives it at every build"),
    ("components.rs", "let open = cx.create_signal(", "a switch is bound to it"),
    ("bench.rs", "let ticker = cx.use_state(", "a page of its own, and no component"),
];

fn sources(folder: &Path, into: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, into);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            into.push(path);
        }
    }
}

#[test]
fn what_a_component_keeps_for_itself_is_made_with_component_state() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&src, &mut files);
    assert!(files.len() > 20, "{} files", files.len());
    let (mut unknown, mut used) = (Vec::new(), [false; ORDINARY.len()]);
    for file in files {
        let name = file.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
        let text = std::fs::read_to_string(&file).unwrap();
        // The tests of a file are its last part.
        for (number, line) in text.split("\nmod tests {").next().unwrap().lines().enumerate() {
            let line = line.trim();
            let makes_one = ["create_signal(", "create_signal::<", "use_state(", "use_state::<"].iter().any(|makes| line.contains(makes));
            if !makes_one || line.starts_with("//") {
                continue;
            }
            match ORDINARY.iter().position(|(file, start, _)| *file == name && line.contains(start)) {
                Some(at) => used[at] = true,
                None => unknown.push(format!("src/{name}:{}: {line}", number + 1)),
            }
        }
    }
    assert!(
        unknown.is_empty(),
        "an ordinary signal in a component. If the component keeps it for itself, make it with `cx.component_state(..)`: otherwise one \
         component more costs what somebody typed on the same screen. If it holds what somebody typed or a control is bound to it, add \
         it to ORDINARY with the reason:\n{}",
        unknown.join("\n")
    );
    let gone: Vec<_> = ORDINARY.iter().zip(used).filter(|(_, is_used)| !is_used).map(|(entry, _)| entry).collect();
    assert!(gone.is_empty(), "no longer in the source, so take it off the list: {gone:?}");
}
