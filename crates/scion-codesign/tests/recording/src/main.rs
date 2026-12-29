//! `cargo run -- <empty directory>`. Exits with the number of cases that differ.

use std::path::{Path, PathBuf};

mod after;
mod before;

type Case = (&'static str, fn(&Path) -> PathBuf, fn(&Path) -> PathBuf);

const CASES: [Case; 3] = [
    ("ad_hoc", before::cases::ad_hoc, after::cases::ad_hoc),
    ("rsa_p12", before::cases::rsa_p12, after::cases::rsa_p12),
    (
        "apple_issued",
        before::cases::apple_issued,
        after::cases::apple_issued,
    ),
];

fn main() {
    let root = PathBuf::from(std::env::args().nth(1).expect("the directory to sign in"));
    let mut different = 0;
    for (name, old, new) in CASES {
        let old = before::cases::digests(&old(&root.join("old").join(name)));
        let new = after::cases::digests(&new(&root.join("new").join(name)));
        println!(
            "{name}: {}",
            if old == new { "identical" } else { "DIFFERENT" }
        );
        for (path, digest) in &old {
            println!("  {digest}  {path}");
        }
        if old != new {
            different += 1;
            for (path, digest) in &new {
                println!("  now {digest}  {path}");
            }
        }
    }
    std::process::exit(different);
}
