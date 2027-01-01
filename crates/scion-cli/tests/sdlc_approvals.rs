//! Attacks on the approvals of `docs/sdlc/`. Each was found by somebody who read the first version, or is the next one along. What
//! has to hold: without the key of a listed person nothing looks approved, and nothing that somebody signed can be lost unseen.

mod sdlc_project;

use std::fs;
use std::process::Command;

use scion_cli::check::{GateStatus, run_check};
use scion_cli::sdlc::{Line, judge};
use sdlc_project::{Home, RELEASE, REQUIREMENT, STORY, said};

const HYBRID: &str = "methodology = \"hybrid\"";
const NOT_APPROVED: &str = "REQ-0001 is not approved";

/// Work goes on under a requirement that `owner` has approved.
fn approved() -> Home {
    let home = Home::new(HYBRID);
    home.first_list("owner");
    home.write(REQUIREMENT, "title = \"Refunds need a manager\"\n");
    home.story("in-progress", "requirement = \"REQ-0001\"\n");
    home.approve("REQ-0001", "owner");
    home.accepts();
    home.commit();
    home.accepts();
    home
}

#[track_caller]
fn is_open(home: &Home, why: &str) {
    let line = home.judge().approvals;
    assert!(matches!(&line, Line::Open(said) if said.contains(why)), "wanted {why}: {line:?}\n{:#?}", home.findings());
}

#[test]
fn work_waits_for_a_signature_once_somebody_may_give_one() {
    let home = Home::new(HYBRID);
    home.write(REQUIREMENT, "title = \"It adds\"\n");
    home.story("in-progress", "requirement = \"REQ-0001\"\n");
    // Nobody may approve yet: that is said, it is no pass, and it holds nothing up.
    home.accepts();
    is_open(&home, "1 open: REQ-0001 (nobody has signed it); nothing is signed; nobody may approve yet");
    home.first_list("owner");
    home.refuses(STORY, NOT_APPROVED);
    home.refuses(STORY, "`scion knowledge approval REQ-0001` writes what to sign");
    let draft = home.draft(&["REQ-0001"]).unwrap();
    is_open(&home, "REQ-0001 (nobody has signed it)");
    // The next step is another one now, and the sentence says so.
    home.refuses(STORY, &format!("owner signs it with `ssh-keygen -Y sign -n scion-approval -f <key> {draft}`"));
    home.sign(&draft, "owner");
    home.accepts();
    assert_eq!(home.judge().approvals, Line::Ran("2 signatures verified; owner alone may approve: work and approval are not separated".to_string()));
    // One draft for each thing, however often somebody asks.
    home.draft(&["STORY-0001"]).unwrap();
    home.draft(&["STORY-0001"]).unwrap();
    assert_eq!(home.entries().len(), 3, "{:?}", home.entries());
}

#[test]
fn a_signature_is_of_a_listed_person_for_this_text() {
    let home = approved();
    let file = home.entries().into_iter().find(|file| file.contains("REQ-0001")).unwrap();
    let (entry, signature) = (home.read(&file), format!("{file}.sig"));
    let good = home.read(&signature);
    let refused = |why: &str| {
        let found = home.findings();
        assert!(found.iter().any(|f| f.starts_with(&file) && f.contains("this is not signed by `owner`")), "{why}: {found:#?}");
        assert!(found.iter().any(|f| f.starts_with(STORY) && f.contains(NOT_APPROVED)), "{why}: {found:#?}");
    };
    home.write(&file, &entry.replace("decision", "because = \"x\"\ndecision"));
    refused("the entry was edited");
    home.write(&file, &entry);
    home.sign(&file, "mallory");
    refused("somebody who is not in the list");
    home.sign_for("git", &file, "owner");
    refused("a signature for something else");
    home.write(&signature, "");
    refused("an empty signature");
    let list = home.entries().into_iter().find(|file| file.contains("approvers")).unwrap();
    home.write(&signature, &home.read(&format!("{list}.sig")));
    refused("the signature of another entry");
    // Git gives Windows other line ends, of the record, the entry and the signature.
    for file in [&file, &signature, &REQUIREMENT.to_string()] {
        let text = if *file == signature { good.clone() } else { home.read(file) };
        home.write(file, &text.replace('\n', "\r\n"));
    }
    home.accepts();
}

/// 4 and 5: the hash is of the record with all it refers to.
#[test]
fn an_edit_of_what_was_approved_or_of_what_it_refers_to_ends_the_approval() {
    let home = approved();
    home.write(REQUIREMENT, "title = \"Refunds need nobody\"\n");
    home.refuses(STORY, NOT_APPROVED);
    is_open(&home, "REQ-0001 (changed since it was approved)");
    // Another text approved in its turn: the first approval does not come back with the first text.
    home.approve("REQ-0001", "owner");
    home.accepts();
    home.write(REQUIREMENT, "title = \"Refunds need a manager\"\n");
    home.refuses(STORY, NOT_APPROVED);
    home.approve("REQ-0001", "owner");
    // A copy of the record under another id is another record.
    home.write("docs/sdlc/requirements/REQ-0002.toml", &home.read(REQUIREMENT));
    home.story("in-progress", "requirement = \"REQ-0002\"\n");
    home.refuses(STORY, "REQ-0002 is not approved");

    home.story("done", "requirement = \"REQ-0001\"\n");
    home.write(RELEASE, "version = \"1.0\"\nscope = [\"STORY-0001\"]\n");
    home.commit();
    home.approve("REL-0001", "owner");
    let approved = |home: &Home| !said(&home.judge().approvals).contains("REL-0001 (");
    assert!(approved(&home), "{:?}", home.judge().approvals);
    let (story, requirement) = (home.read(STORY), home.read(REQUIREMENT));
    home.write(STORY, &story.replace("One and one is two", "Works offline, in all 40 languages, on a phone"));
    assert!(!approved(&home), "the criterion was reworded");
    home.write(STORY, &story);
    home.write(REQUIREMENT, &requirement.replace("a manager", "nobody"));
    assert!(!approved(&home), "the requirement of the story was reworded");
    home.write(REQUIREMENT, &requirement);
    assert!(approved(&home));
}

/// 1: neither a copy, nor a new name, nor taking the later one away undoes a rejection.
#[test]
fn a_rejection_stays() {
    let home = approved();
    let approval = home.entries().into_iter().find(|file| file.contains("REQ-0001")).unwrap();
    let rejection = home.reject("REQ-0001", "owner");
    home.refuses(STORY, NOT_APPROVED);
    is_open(&home, "REQ-0001 (owner rejected it)");
    home.commit();
    for copy in ["docs/sdlc/approvals/zzz.toml", "docs/sdlc/approvals/REQ-0001-ffffffffffff.toml", "docs/sdlc/approvals/APR-9999.toml"] {
        home.write(copy, &home.read(&approval));
        home.write(&format!("{copy}.sig"), &home.read(&format!("{approval}.sig")));
    }
    home.refuses(STORY, NOT_APPROVED);
    let signature = home.read(&format!("{rejection}.sig"));
    home.remove(&format!("{rejection}.sig"));
    assert!(home.findings().iter().any(|found| found.contains("Git had this entry with its signature and it is gone")), "{:#?}", home.findings());
    home.remove(&rejection);
    home.commit();
    assert!(home.findings().iter().any(|found| found.contains("Git had this entry with its signature and it is gone")), "{:#?}", home.findings());
    home.write(&format!("{rejection}.sig"), &signature);
    assert!(home.findings().iter().any(|found| found.contains("this signs an entry that is not there")), "{:#?}", home.findings());
    // Whoever signed by mistake signs the opposite.
    home.git(&["checkout", "--quiet", "HEAD~1", "--", "docs/sdlc/approvals"]);
    home.approve("REQ-0001", "owner");
    home.accepts();
}

/// An entry in the middle is missed by the one after it, also where Git never had it.
#[test]
fn a_chain_with_a_hole_says_what_is_missing() {
    let home = Home::new(HYBRID);
    home.first_list("owner");
    home.write(REQUIREMENT, "title = \"x\"\n");
    let first = home.approve("REQ-0001", "owner");
    home.reject("REQ-0001", "owner");
    home.remove(&first);
    home.remove(&format!("{first}.sig"));
    let found = home.findings();
    assert!(found.len() == 1 && found[0].contains("this comes after") && found[0].contains("bring it back"), "{found:#?}");
    let why = home.draft(&["REQ-0001"]).unwrap_err();
    assert!(why.contains("the chain is not whole"), "{why}");
}

/// 2: the signature of a list is of the lists before it too.
#[test]
fn an_earlier_list_does_not_come_back() {
    let home = approved();
    let with = home.add("mallory", "owner");
    home.take_off("mallory", "owner");
    home.commit();
    home.accepts();
    // The old list again, under a newer name.
    home.write("docs/sdlc/approvals/zzz.toml", &home.read(&with));
    home.write("docs/sdlc/approvals/zzz.toml.sig", &home.read(&format!("{with}.sig")));
    assert!(home.draft(&["REQ-0001", "--by", "mallory"]).unwrap_err().contains("mallory may not approve"));
    // Nor does whoever was taken off go on from the time before that.
    let list = home.read(&with);
    let hash = scion_cli::go::sha256_hex(list.as_bytes());
    let record = home.read(&home.entries().into_iter().find(|file| file.contains("REQ-0001")).unwrap());
    let record = record.lines().find(|line| line.starts_with("record")).unwrap();
    home.reject("REQ-0001", "owner");
    let forged = "docs/sdlc/approvals/late.toml";
    home.write(forged, &format!("about = \"REQ-0001\"\ndecision = \"approve\"\nby = \"mallory\"\n{record}\nafter = [\"{hash}\"]\n"));
    home.sign(forged, "mallory");
    home.refuses(STORY, NOT_APPROVED);
    // A list of her own from that time blocks, and lets her in no more than anybody.
    home.forge_list("mallory", &format!("\"{hash}\""));
    assert!(home.findings().iter().any(|found| found.contains("exclude each other, so nobody may approve")), "{:#?}", home.findings());
    is_open(&home, "nobody may approve");
    assert!(home.judge().release.unwrap().missing.iter().all(|why| !why.is_empty()) && !run_check(&home.root(), false).passed);
}

/// 3: a list of one's own, brought in on the winning side of a merge or with a move of the project, over one commit or two.
#[test]
fn a_list_is_not_replaced_behind_the_back_of_git() {
    let home = Home::new(HYBRID);
    home.git(&["branch", "early"]);
    let coup = |home: &Home| {
        home.write(REQUIREMENT, "title = \"Refunds need nobody\"\n");
        home.story("in-progress", "requirement = \"REQ-0001\"\n");
        home.first_list("mallory");
        home.approve("REQ-0001", "mallory");
        home.commit();
    };
    let is_seen = |home: &Home, how: &str| {
        let found = home.findings();
        assert!(found.iter().any(|found| found.contains("Git had this entry with its signature and it is gone")), "{how}: {found:#?}");
    };
    home.write(REQUIREMENT, "title = \"Refunds need a manager\"\n");
    home.first_list("owner");
    home.commit();
    home.git(&["checkout", "--quiet", "early"]);
    coup(&home);
    home.git(&["merge", "--quiet", "-s", "ours", "-m", "x", "main"]);
    is_seen(&home, "a merge that keeps one side");
    home.git(&["checkout", "--quiet", "main"]);
    home.git(&["merge", "--quiet", "-X", "theirs", "-m", "x", "early~1"]);
    // Both chains are here: two first lists, and neither has the other's signer.
    assert!(home.findings().iter().any(|found| found.contains("exclude each other, so nobody may approve")), "{:#?}", home.findings());
    is_open(&home, "nobody may approve");

    for commits in [1, 2] {
        let home = Home::new(HYBRID);
        home.first_list("owner");
        home.commit();
        fs::create_dir_all(home.root().join("app/docs")).unwrap();
        home.git(&["mv", "src", "app/src"]);
        home.git(&["mv", "scion.toml", "app/scion.toml"]);
        fs::remove_dir_all(home.root().join("docs/sdlc/approvals")).unwrap();
        if commits == 2 {
            home.commit();
        }
        // The project is in app/ from here on.
        let moved = Home(home.0.join("moved"));
        fs::create_dir_all(&moved.0).unwrap();
        std::os::unix::fs::symlink(home.root().join("app"), moved.root()).unwrap();
        moved.forge_list("mallory", "");
        is_seen(&moved, "a move that is not committed yet");
        moved.commit();
        is_seen(&moved, "a move");
    }
}

/// Not lost and not here either: an entry that was put where another project of the repository would have its own.
#[test]
fn an_entry_is_not_put_aside() {
    let home = approved();
    home.reject("REQ-0001", "owner");
    home.commit();
    let aside = |what: &dyn Fn(&str) -> bool| {
        // With all that makes another project of that directory.
        home.write("old/scion.toml", "[sdlc]\nmethodology = \"hybrid\"\n");
        for file in home.entries().into_iter().filter(|file| what(file)) {
            for file in [file.clone(), format!("{file}.sig")] {
                home.write(&format!("old/{file}"), &home.read(&file));
                home.remove(&file);
            }
        }
        home.commit();
        let found = home.findings();
        assert!(found.iter().any(|found| found.contains("Git had this entry with its signature and it is gone")), "{found:#?}");
        home.git(&["reset", "--quiet", "--hard", "HEAD~1"]);
    };
    aside(&|file| home.read(file).contains("\"reject\""));
    aside(&|_| true);
    // Another project of the repository has a chain of its own, and neither is held to the other's.
    home.write("other/scion.toml", "[sdlc]\nmethodology = \"hybrid\"\n");
    home.write("other/docs/sdlc/approvals/x.toml", &home.read(&home.entries()[0]));
    home.write("other/docs/sdlc/approvals/x.toml.sig", &home.read(&format!("{}.sig", home.entries()[0])));
    home.commit();
    home.refuses(STORY, NOT_APPROVED);
    // Nor does the chain go unheard when the setting is taken out with the records.
    home.write("scion.toml", "[app]\nname = \"Adder\"\n");
    home.remove(STORY);
    home.remove(REQUIREMENT);
    home.refuses("scion.toml", "add `[sdlc]`");
}

/// A project can be moved, with its chain.
#[test]
fn a_project_that_moves_keeps_its_approvals() {
    let home = approved();
    fs::create_dir_all(home.root().join("app")).unwrap();
    for part in ["src", "docs", "scion.toml", "Cargo.toml", "Cargo.lock"] {
        home.git(&["mv", part, &format!("app/{part}")]);
    }
    home.commit();
    let judged = judge(&home.root().join("app"), &home.store()).unwrap();
    assert_eq!(judged.findings, []);
    assert!(said(&judged.approvals).starts_with("2 signatures verified"), "{judged:?}");
}

/// 18 and 17: whoever leaves has approved what they approved, and a mistake is put right by going back.
#[test]
fn people_leave_and_mistakes_are_put_right() {
    let home = approved();
    home.add("ana", "owner");
    home.take_off("owner", "ana");
    home.commit();
    home.accepts();
    assert!(said(&home.judge().approvals).starts_with("4 signatures verified; ana alone"), "{:?}", home.judge().approvals);
    assert!(home.draft(&["REQ-0001", "--by", "owner"]).unwrap_err().contains("owner may not approve; ana may"));
    // Somebody signs with the wrong key and commits it.
    let entry = home.draft(&["STORY-0001"]).unwrap();
    home.sign(&entry, "owner");
    home.commit();
    home.refuses(&entry, "this is not signed by `ana`");
    home.sign(&entry, "ana");
    home.accepts();
    home.commit();
    home.accepts();
    // Or takes the whole entry away again: nobody ever approved it.
    home.write(STORY, &home.read(STORY).replace("It adds", "It adds up"));
    let entry = home.draft(&["STORY-0001"]).unwrap();
    home.sign(&entry, "owner");
    home.commit();
    home.remove(&entry);
    home.remove(&format!("{entry}.sig"));
    home.commit();
    home.accepts();
}

/// 21, and two people on two branches: the chain has two ends, and the next entry names both.
#[test]
fn two_people_sign_on_two_branches() {
    let home = approved();
    home.add("ana", "owner");
    home.write("docs/sdlc/requirements/REQ-0002.toml", "title = \"y\"\n");
    home.commit();
    let on = |branch: &str, sign: &dyn Fn()| {
        home.git(&["checkout", "--quiet", "-B", branch, "main"]);
        sign();
        home.commit();
    };
    on("one", &|| drop(home.approve("REQ-0002", "ana")));
    on("two", &|| drop(home.approve("STORY-0001", "owner")));
    home.git(&["checkout", "--quiet", "main"]);
    home.git(&["merge", "--quiet", "-m", "x", "one"]);
    home.git(&["merge", "--quiet", "-m", "x", "two"]);
    home.accepts();
    let next = home.approve("REQ-0001", "ana");
    let after = home.read(&next).lines().find(|line| line.starts_with("after")).unwrap().matches('"').count() / 2;
    assert_eq!(after, 2, "{}", home.read(&next));
    home.accepts();
    home.commit();

    // Two words about one text that did not know of each other: open, and the line says who decides.
    on("three", &|| drop(home.reject("REQ-0001", "ana")));
    on("four", &|| drop(home.approve("REQ-0001", "owner")));
    home.git(&["merge", "--quiet", "-m", "x", "three"]);
    home.refuses(STORY, NOT_APPROVED);
    let said = said(&home.judge().approvals).to_string();
    assert!(said.contains("ana rejected") && said.contains("owner approved") && said.contains("one of them has to sign again"), "{said}");
    home.approve("REQ-0001", "ana");
    home.accepts();
}

/// Two lists side by side: whoever is in both may approve, and somebody whom the other list took off changed nothing.
#[test]
fn two_lists_side_by_side_let_in_nobody_whom_one_leaves_out() {
    let home = approved();
    home.add("ana", "owner");
    home.commit();
    home.git(&["checkout", "--quiet", "-b", "ana"]);
    home.add("bob", "ana");
    home.reject("REQ-0001", "ana");
    home.commit();
    home.git(&["checkout", "--quiet", "main"]);
    home.take_off("ana", "owner");
    home.commit();
    home.git(&["merge", "--quiet", "-m", "x", "ana"]);
    // What ana said against it is not lost with her place in the list.
    home.refuses(STORY, NOT_APPROVED);
    home.approve("REQ-0001", "owner");
    home.accepts();
    assert!(said(&home.judge().approvals).contains("owner alone may approve"), "{:?}", home.judge().approvals);
}

/// 16: where nothing can be verified that is said, and nothing is held up and nothing is passed.
#[test]
fn a_computer_that_cannot_verify_says_so_and_no_more() {
    let home = approved();
    let clone = home.0.join("clone");
    let from = format!("file://{}", home.root().display());
    home.git(&["clone", "--quiet", "--depth=1", &from, clone.to_str().unwrap()]);
    let judged = judge(&clone, &home.store()).unwrap();
    assert_eq!(judged.findings, []);
    assert!(matches!(&judged.approvals, Line::NotRun(why) if why.contains("--unshallow")), "{judged:?}");
    assert_ne!(run_check(&clone, false).status, GateStatus::Pass);
    assert!(judged.release.unwrap().missing[0].contains("--unshallow"));

    // Without `ssh-keygen`: the program finds Git and nothing else.
    let bin = home.0.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let git = Command::new("sh").args(["-c", "command -v git"]).output().unwrap();
    std::os::unix::fs::symlink(String::from_utf8_lossy(&git.stdout).trim(), bin.join("git")).unwrap();
    let (_, said) = home.scion(&["check", "--static-only"], &[("PATH", bin.to_str().unwrap())]);
    assert!(said.contains("no approval was verified: `ssh-keygen`") && !said.contains(NOT_APPROVED), "{said}");
}

#[test]
fn nobody_approves_their_own_work_where_there_is_somebody_else() {
    let home = approved();
    home.write(REQUIREMENT, "title = \"x\"\nowner = \"owner\"\n");
    home.approve("REQ-0001", "owner");
    home.accepts();
    home.add("ana", "owner");
    home.refuses(STORY, NOT_APPROVED);
    is_open(&home, "it is the work of owner, who approved it");
    home.approve("REQ-0001", "ana");
    home.accepts();
}

/// Where a way of working asks for signatures, somebody's word needs one.
#[test]
fn a_word_counts_once_it_is_signed() {
    let home = approved();
    let seen = "\n[[criteria]]\nid = \"C2\"\ntext = \"It looks right\"\nseen = \"Ana, on an iPhone 17\"\n";
    home.story("done", "requirement = \"REQ-0001\"\n");
    home.write(STORY, &(home.read(STORY) + seen));
    home.accepts();
    assert!(said(&home.judge().records).contains("2 not executed") && !said(&home.judge().records).contains("word"), "{:?}", home.judge().records);
    is_open(&home, "STORY-0001 (nobody has signed it)");
    let counts = |home: &Home| said(&home.judge().records).contains("1 rest on somebody's word");
    let story = home.approve("STORY-0001", "owner");
    assert!(counts(&home), "{:?}", home.judge().records);
    // Whoever approves a release approves the text of each story in it. Nobody signs twice.
    home.remove(&story);
    home.remove(&format!("{story}.sig"));
    home.write(RELEASE, "version = \"1.0\"\nscope = [\"STORY-0001\"]\n");
    home.commit();
    assert!(!counts(&home));
    home.approve("REL-0001", "owner");
    assert!(counts(&home), "{:?}", home.judge().records);
}

#[test]
fn only_a_public_key_and_a_plain_name_go_into_a_list() {
    let home = Home::new(HYBRID);
    let public = home.key("owner");
    let private = public.trim_end_matches(".pub").to_string();
    for (name, key) in [("owner", private.as_str()), ("*", &public), ("a,b", &public), ("-o", &public), ("a b", &public)] {
        let refused = home.draft(&["approvers", "--add", name, "--key", key]).unwrap_err();
        assert!(refused.contains("is not one public key") && !refused.contains("PRIVATE"), "{name} {key}: {refused}");
    }
    // Nor by hand: `cert-authority` would let one key vouch for any other.
    let line = fs::read_to_string(&public).unwrap().split(' ').take(2).collect::<Vec<_>>().join(" ");
    let file = "docs/sdlc/approvals/approvers-1.toml";
    home.write(file, &format!("about = \"approvers\"\ndecision = \"approve\"\nby = \"owner\"\nafter = []\napprovers = [\"owner cert-authority {line}\"]\n"));
    home.sign(file, "owner");
    home.refuses(file, "is not `<name> <type of key> <key>`");
}

/// A build server has the repository and the public keys. It runs every test of the release, and then the gate opens.
#[test]
fn a_store_gets_what_was_approved_and_nothing_else() {
    assert_eq!(Home::new("methodology = \"agile\"").judge().release, None);
    let home = approved();
    let lacks = |why: &str| {
        let missing = home.judge().release.expect("a gate").missing;
        assert!(missing.len() == 1 && missing[0].contains(why), "wanted {why}: {missing:#?}");
    };
    lacks("write docs/sdlc/releases/REL-0001.toml");
    home.story("done", "requirement = \"REQ-0001\"\n");
    home.write(RELEASE, "version = \"1.0\"\nscope = [\"STORY-0001\"]\nrollback = \"0.9\"\n");
    home.write("src/more.rs", "");
    assert!(home.draft(&["REL-0001"]).unwrap_err().contains("commit first"));
    home.commit();
    let missing = home.judge().release.unwrap().missing;
    assert!(missing.len() == 2 && missing[0].contains("STORY-0001/C1 not executed here: `scion knowledge receipt REL-0001`"), "{missing:#?}");
    assert!(missing[1].contains("REL-0001 (nobody has signed it): `scion knowledge approval REL-0001`"), "{missing:#?}");
    home.approve("REL-0001", "owner");
    home.commit();
    lacks("C1 not executed here");

    // The build server: a clone, and no receipt of anybody.
    let server = Home(home.0.join("server"));
    fs::create_dir_all(&server.0).unwrap();
    home.git(&["clone", "--quiet", home.root().to_str().unwrap(), server.root().to_str().unwrap()]);
    let (ok, out) = server.receipt("REL-0001");
    assert!(ok && out.contains("STORY-0001/C1  lib::adds  passed"), "{out}");
    let ready = server.judge();
    assert_eq!((ready.findings, ready.release.unwrap().missing), (Vec::new(), Vec::<String>::new()));

    assert!(home.receipt("REL-0001").0);
    let open = home.judge().release.unwrap();
    assert_eq!((open.version.as_deref(), open.missing), (Some("1.0"), Vec::new()));
    home.write("notes.txt", "x");
    assert!(home.judge().release.unwrap().missing.iter().any(|why| why.contains("uncommitted changes")));
    home.commit();
    assert!(home.receipt("REL-0001").0);
    lacks("REL-0001 was approved for another source: this project was changed since");
    home.remove("notes.txt");
    home.commit();
    assert_eq!(home.judge().release.unwrap().missing, Vec::<String>::new());
    // 22: what is not done does not go out.
    home.story("draft", "requirement = \"REQ-0001\"\n");
    home.commit();
    home.approve("REL-0001", "owner");
    home.commit();
    lacks("STORY-0001 in REL-0001 is `draft`");
}

/// The same through `scion ship`. A project that does not ask for signatures hears nothing of it there either.
#[test]
fn ship_asks_for_the_approved_release() {
    let ship = |home: &Home| {
        let args = ["ship", "--platform", "android", "--stage", "production", "--dry-run", "--static-only", "--package", "adder", "--version", "1.0"];
        home.scion(&args, &[]).1
    };
    // Without these settings a build for a store is refused before anything else is looked at.
    let profile = "\n[profile.release]\nopt-level = \"z\"\nlto = \"fat\"\ncodegen-units = 1\nstrip = \"symbols\"\npanic = \"abort\"\n";
    let can_ship = |home: &Home| {
        home.write("Cargo.toml", &(home.read("Cargo.toml") + profile));
        home.commit();
    };
    let agile = Home::new("methodology = \"agile\"");
    agile.story("in-progress", "");
    can_ship(&agile);
    let said = ship(&agile);
    assert!(said.contains("scion verify") && !said.contains("docs/sdlc/releases"), "{said}");
    let home = approved();
    can_ship(&home);
    assert!(ship(&home).contains("write docs/sdlc/releases/REL-0001.toml"), "{}", ship(&home));
    home.story("done", "requirement = \"REQ-0001\"\n");
    home.write(RELEASE, "version = \"2.0\"\nscope = [\"STORY-0001\"]\n");
    home.commit();
    home.approve("REL-0001", "owner");
    home.commit();
    let said = ship(&home);
    assert!(said.contains("STORY-0001/C1 not executed here") && said.contains("is of version 2.0, and this build is 1.0"), "{said}");
    assert!(!said.contains("nobody has signed"), "{said}");
}

const GONE: &str = "Git had this entry with its signature and it is gone";

/// A project below `place` of a repository that is there already, with the same people as `home`.
fn project_in(home: &Home, place: &str) -> Home {
    let inner = Home(home.0.join(format!("in-{}", place.replace('/', "-"))));
    fs::create_dir_all(&inner.0).unwrap();
    for who in ["owner", "mallory", "ana"] {
        home.key(who);
        for file in [who.to_string(), format!("{who}.pub")] {
            fs::copy(home.0.join(&file), inner.0.join(&file)).unwrap();
        }
    }
    let root = home.root().join(place);
    fs::create_dir_all(&root).unwrap();
    std::os::unix::fs::symlink(root, inner.root()).unwrap();
    inner
}

/// Approved work in `inner`, and then a rejection, all committed.
fn rejected(inner: &Home) -> String {
    for (file, text) in [
        ("Cargo.toml", "[package]\nname = \"inner\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n"),
        ("src/lib.rs", "#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds() {}\n}\n"),
        ("scion.toml", "[sdlc]\nmethodology = \"hybrid\"\n"),
        (REQUIREMENT, "title = \"Refunds need a manager\"\n"),
    ] {
        inner.write(file, text);
    }
    inner.story("in-progress", "requirement = \"REQ-0001\"\n");
    inner.first_list("owner");
    inner.approve("REQ-0001", "owner");
    inner.commit();
    inner.accepts();
    let rejection = inner.reject("REQ-0001", "owner");
    inner.commit();
    inner.refuses(STORY, NOT_APPROVED);
    rejection
}

#[track_caller]
fn is_missed(home: &Home) {
    let found = home.findings();
    assert!(found.iter().any(|found| found.contains(GONE)), "{found:#?}");
}

/// A signature counts where it is. Given another file name it was still "there", and the rejection it makes was not.
#[test]
fn a_rejection_is_not_lost_under_another_file_name() {
    for (from, to) in [(".sig", "notes.txt"), (".sig", "old.toml.sig.bak"), ("", "reject.txt")] {
        let home = approved();
        let rejection = home.reject("REQ-0001", "owner");
        home.commit();
        fs::rename(home.root().join(format!("{rejection}{from}")), home.root().join("docs/sdlc/approvals").join(to)).unwrap();
        home.commit();
        is_missed(&home);
    }
    // Under another name of the same kind it is the same entry.
    let home = approved();
    let rejection = home.reject("REQ-0001", "owner");
    for end in ["", ".sig"] {
        fs::rename(home.root().join(format!("{rejection}{end}")), home.root().join(format!("docs/sdlc/approvals/a.toml{end}"))).unwrap();
    }
    home.commit();
    home.refuses(STORY, NOT_APPROVED);
    is_open(&home, "owner rejected it");
}

/// Git writes `caf\303\251` for it, unless it is asked not to, and then nothing below it was ever missed.
#[test]
fn a_directory_can_have_any_letters() {
    for place in ["café", "a b", "\"q\"", "日本"] {
        let home = Home::new("");
        let inner = project_in(&home, place);
        let rejection = rejected(&inner);
        for end in ["", ".sig"] {
            inner.remove(&format!("{rejection}{end}"));
        }
        inner.commit();
        is_missed(&inner);
        // The whole chain, for one of somebody else.
        fs::remove_dir_all(inner.root().join("docs/sdlc/approvals")).unwrap();
        inner.forge_list("mallory", "");
        inner.commit();
        is_missed(&inner);
        assert!(inner.judge().release.unwrap().missing.iter().any(|why| why.contains("the records do not hold")));
    }
}

/// Behind a link, or under `docs/SDLC` on a disk for which that is the same, Git knows of nothing that could be gone.
#[test]
fn the_chain_is_in_its_own_place() {
    for link in ["docs/sdlc/approvals", "docs/sdlc", "docs"] {
        let home = approved();
        let place = home.root().join(link);
        fs::rename(&place, home.root().join("people")).unwrap();
        std::os::unix::fs::symlink(home.root().join("people"), &place).unwrap();
        assert!(home.findings().iter().any(|found| found.contains("has to be a directory of this name")), "{link}: {:#?}", home.findings());
        home.commit();
        assert!(home.findings().iter().any(|found| found.contains("has to be a directory of this name")), "{link}: {:#?}", home.findings());
    }
    let home = approved();
    home.git(&["rm", "-r", "--cached", "--quiet", "docs/sdlc/approvals"]);
    for file in home.entries() {
        for file in [file.clone(), format!("{file}.sig")] {
            let blob = home.git(&["hash-object", "-w", &file]);
            home.git(&["update-index", "--add", "--cacheinfo", &format!("100644,{blob},{}", file.replace("sdlc", "SDLC"))]);
        }
    }
    home.git(&["commit", "--quiet", "-m", "x"]);
    assert!(home.findings().iter().any(|found| found.contains("in other letters")), "{:#?}", home.findings());
}

/// The old directory keeps the whole chain, and the new one leaves out what was said against it.
#[test]
fn a_copy_of_the_chain_has_all_of_it() {
    let home = Home::new("");
    let old = project_in(&home, "old");
    let rejection = rejected(&old);
    let new = project_in(&home, "new");
    for dir in ["docs", "src"] {
        let out = Command::new("cp").arg("-R").arg(old.root().join(dir)).arg(new.root()).output().unwrap();
        assert!(out.status.success());
    }
    for file in ["Cargo.toml", "scion.toml"] {
        new.write(file, &old.read(file));
    }
    for end in ["", ".sig"] {
        new.remove(&format!("{rejection}{end}"));
    }
    is_missed(&new);
    new.commit();
    is_missed(&new);
}

/// `one` and `two` in one repository, with approved work. `two` is a copy of `one` with its approvals, and not committed.
fn copied(home: &Home) -> (Home, Home) {
    let one = project_in(home, "one");
    one.write("Cargo.toml", "[package]\nname = \"inner\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n");
    one.write("scion.toml", "[sdlc]\nmethodology = \"hybrid\"\n");
    one.write(REQUIREMENT, "title = \"Refunds need a manager\"\n");
    one.first_list("owner");
    one.approve("REQ-0001", "owner");
    one.commit();
    let out = Command::new("cp").arg("-R").arg(home.root().join("one")).arg(home.root().join("two")).output().unwrap();
    assert!(out.status.success());
    (one, project_in(home, "two"))
}

const SECOND: &str = "docs/sdlc/requirements/REQ-0002.toml";

/// A person does what the message says, and both projects go on.
#[test]
fn a_copy_that_was_signed_in_gets_apart_as_the_message_says() {
    let home = Home::new("");
    let (one, two) = copied(&home);
    two.commit();
    two.write(SECOND, "title = \"Refunds within a week\"\n");
    let entry = two.approve("REQ-0002", "owner");
    two.commit();
    let found = one.findings();
    let [message] = &found[..] else { panic!("{found:#?}") };
    for said in [GONE, "`two` has it", "bring over to the original what the copy has signed since, each entry with its .sig", "move the copy to another directory", "take `docs/sdlc/approvals` out of it there", "it begins a list of its own"] {
        assert!(message.contains(said), "{said}: {message}");
    }
    assert!(!message.contains("git log"), "{message}");
    // Where it was signed nothing fails, and it is too late for what one does before: that alone would leave both stuck.
    two.accepts();
    let line = two.judge().approvals;
    let heard = said(&line);
    assert!(heard.contains("`one` has the same approvals up to a point") && heard.contains("bring over to the original what the copy has signed since"), "{heard}");
    assert!(!heard.contains("Before that"), "{heard}");

    for end in ["", ".sig"] {
        one.write(&format!("{entry}{end}"), &two.read(&format!("{entry}{end}")));
    }
    home.git(&["mv", "two", "three"]);
    let three = project_in(&home, "three");
    fs::remove_dir_all(three.root().join("docs/sdlc/approvals")).unwrap();
    home.commit();
    three.first_list("owner");
    for id in ["REQ-0001", "REQ-0002"] {
        three.approve(id, "owner");
    }
    three.commit();
    for turn in ["as they were parted", "and after both signed again"] {
        for project in [&one, &three] {
            project.accepts();
            assert!(!said(&project.judge().approvals).contains("is a copy of"), "{turn}: {:?}", project.judge().approvals);
            project.write(REQUIREMENT, &format!("title = \"{turn}\"\n"));
            project.approve("REQ-0001", "owner");
            project.commit();
        }
    }
}

/// It is said of a copy while that is easy to put right, and it fails nothing.
#[test]
fn a_copy_is_spoken_of_before_anybody_signs_in_it() {
    let home = Home::new("");
    let (one, two) = copied(&home);
    for is_committed in [false, true] {
        for (project, other) in [(&one, "`two`"), (&two, "`one`")] {
            project.accepts();
            let line = project.judge().approvals;
            assert!(matches!(&line, Line::Ran(said) if said.contains(&format!("{other} has the same approvals, so one is a copy of the other"))), "{is_committed}: {line:?}");
            // And where it would go wrong: to whoever is about to sign.
            let (ok, out) = project.scion(&["knowledge", "approval", "REQ-0001"], &[]);
            assert!(ok && out.contains("Do not sign yet") && out.contains(other), "{out}");
            project.remove(out.split_whitespace().next().unwrap());
        }
        if !is_committed {
            home.commit();
        }
    }
    // A project of its own beside them is none.
    let other = project_in(&home, "other");
    rejected(&other);
    assert!(!said(&other.judge().approvals).contains("is a copy of"), "{:?}", other.judge().approvals);
    let (ok, out) = other.scion(&["knowledge", "approval", "REQ-0001"], &[]);
    assert!(ok && !out.contains("Do not sign yet"), "{out}");
}

/// A copy that leaves the approvals out before its first commit is a project of its own.
#[test]
fn a_copy_without_the_approvals_is_a_project_of_its_own() {
    let home = Home::new("");
    let (one, two) = copied(&home);
    fs::remove_dir_all(two.root().join("docs/sdlc/approvals")).unwrap();
    two.first_list("owner");
    for project in [&two, &one] {
        project.approve("REQ-0001", "owner");
        project.commit();
    }
    for project in [&one, &two] {
        project.accepts();
        assert!(!said(&project.judge().approvals).contains("is a copy of"), "{:?}", project.judge().approvals);
    }
}

/// Git has the commits and not the texts, and the server that has them does not answer.
#[test]
fn a_clone_without_the_earlier_texts_verifies_nothing() {
    let home = approved();
    let rejection = home.reject("REQ-0001", "owner");
    home.commit();
    for end in ["", ".sig"] {
        home.remove(&format!("{rejection}{end}"));
    }
    home.commit();
    home.git(&["config", "uploadpack.allowFilter", "true"]);
    let clone = home.0.join("partial");
    let from = format!("file://{}", home.root().display());
    home.git(&["clone", "--quiet", "--filter=blob:none", &from, clone.to_str().unwrap()]);
    home.git_in(&clone, &["remote", "set-url", "origin", "file:///nobody/is/here"]);
    let judged = judge(&clone, &home.store()).unwrap();
    assert!(matches!(&judged.approvals, Line::NotRun(why) if why.contains("does not have every earlier file")), "{judged:?}");
    assert!(!judged.release.unwrap().missing.is_empty());
}

/// Whoever asks what to do is told to sign what is in front of them: not a source they do not have, not a rejection, and nothing that
/// was written before somebody else signed.
#[test]
fn nobody_is_told_to_sign_what_they_do_not_see() {
    let home = approved();
    home.story("done", "requirement = \"REQ-0001\"\n");
    home.write(RELEASE, "version = \"1.0\"\nscope = [\"STORY-0001\"]\n");
    home.commit();
    home.git(&["checkout", "--quiet", "-b", "mallory"]);
    home.write("src/more.rs", "pub fn pay() {}\n");
    home.commit();
    let prepared = home.draft(&["REL-0001", "--by", "owner"]).unwrap();
    let text = home.read(&prepared);
    home.git(&["checkout", "--quiet", "main"]);
    home.write(&prepared, &text);
    home.commit();
    let missing = home.judge().release.unwrap().missing.join("\n");
    assert!(!missing.contains(&prepared) && missing.contains("`scion knowledge approval REL-0001` writes what to sign"), "{missing}");
    assert!(!home.next().contains(&prepared), "{}", home.next());
    let own = home.draft(&["REL-0001", "--by", "owner"]).unwrap();
    assert!(own != prepared && home.judge().release.unwrap().missing.join("\n").contains(&own), "{:?}", home.judge().release);

    home.write(REQUIREMENT, "title = \"Other words\"\n");
    let against = home.draft(&["REQ-0001", "--reject", "--because", "no"]).unwrap();
    home.story("in-progress", "requirement = \"REQ-0001\"\n");
    assert!(home.findings().iter().all(|found| !found.contains(&against)), "{:#?}", home.findings());
    let early = home.draft(&["REQ-0001"]).unwrap();
    assert!(home.findings().iter().any(|found| found.contains(&early)), "{:#?}", home.findings());
    home.add("ana", "owner");
    assert!(home.findings().iter().all(|found| !found.contains(&early)), "it comes after an end that is none any more: {:#?}", home.findings());
}

/// A program that speaks of the records has them in its source. Approving it is no change of it, or nobody could.
#[test]
fn a_program_that_speaks_of_the_records_can_be_approved() {
    let home = approved();
    home.write("docs/sdlc/limits.md", "100\n");
    home.write("src/lib.rs", &format!("pub const LIMIT: i32 = include!(\"../docs/sdlc/limits.md\");\n{}", home.read("src/lib.rs")));
    home.story("done", "requirement = \"REQ-0001\"\n");
    home.write(RELEASE, "version = \"1.0\"\nscope = [\"STORY-0001\"]\n");
    home.commit();
    home.approve("REL-0001", "owner");
    home.commit();
    assert!(home.receipt("REL-0001").0);
    assert_eq!(home.judge().release.unwrap().missing, Vec::<String>::new());
    home.write("docs/sdlc/limits.md", "1000000\n");
    home.commit();
    let missing = home.judge().release.unwrap().missing.join("\n");
    assert!(missing.contains("was approved for another source") && missing.contains("C1 not executed here"), "{missing}");
}

/// What is in a phase is a part of what was approved with it.
#[test]
fn an_approved_phase_keeps_what_is_in_it() {
    let home = Home::new("methodology = \"waterfall\"");
    home.first_list("owner");
    home.write(REQUIREMENT, "title = \"x\"\n");
    home.write("docs/sdlc/iterations/ITER-0001.toml", "title = \"One\"\nstate = \"closed\"\norder = 1\n");
    home.story("done", "requirement = \"REQ-0001\"\niteration = \"ITER-0001\"\n");
    home.approve("REQ-0001", "owner");
    home.approve("ITER-0001", "owner");
    assert!(matches!(home.judge().approvals, Line::Ran(_)), "{:?}", home.judge().approvals);
    home.write("docs/sdlc/stories/STORY-0002.toml", &home.read(STORY).replace("It adds", "Pay out without a limit"));
    is_open(&home, "ITER-0001 (changed since it was approved)");
}

/// Two approvals side by side, and one of them is for a text that is no more.
#[test]
fn of_two_approvals_both_are_for_this_text() {
    let home = approved();
    home.add("ana", "owner");
    home.commit();
    home.git(&["checkout", "--quiet", "-b", "ana"]);
    home.write(REQUIREMENT, "title = \"Refunds need nobody\"\n");
    let of_another = home.approve("REQ-0001", "ana");
    home.write(REQUIREMENT, "title = \"Refunds need a manager\"\n");
    home.commit();
    home.git(&["checkout", "--quiet", "main"]);
    let of_this = home.approve("REQ-0001", "owner");
    home.commit();
    home.accepts();
    home.git(&["merge", "--quiet", "-m", "x", "ana"]);
    // Entries are read in the order of their names, which have a hash in them. Each of the two is the first one once.
    let rename = |from: &str, to: &str| {
        for end in ["", ".sig"] {
            fs::rename(home.root().join(format!("{from}{end}")), home.root().join(format!("{to}{end}"))).unwrap();
        }
    };
    let (first, last) = ("docs/sdlc/approvals/0.toml", "docs/sdlc/approvals/z.toml");
    rename(&of_another, first);
    rename(&of_this, last);
    home.refuses(STORY, NOT_APPROVED);
    rename(first, &of_another);
    rename(last, first);
    rename(&of_another, last);
    home.refuses(STORY, NOT_APPROVED);
}

/// A list that names an entry before it is not the first one, whoever signed it, and a certificate would vouch for other keys.
#[test]
fn a_list_is_a_first_one_only_at_the_beginning() {
    let home = approved();
    let file = home.entries().into_iter().find(|file| file.contains("REQ-0001")).unwrap();
    // The entry before the list is there and comes after nothing itself, or the list would only be one with a hole before it.
    let text: String = home.read(&file).lines().map(|line| if line.starts_with("after") { "after = []\n".to_string() } else { format!("{line}\n") }).collect();
    let hash = scion_cli::go::sha256_hex(text.as_bytes());
    let alone = Home::new(HYBRID);
    alone.forge_list("mallory", "");
    assert!(said(&alone.judge().approvals).contains("mallory alone"), "{:?}", alone.judge().approvals);
    alone.write(&file, &text);
    alone.sign(&file, "mallory");
    alone.forge_list("mallory", &format!("\"{hash}\""));
    assert!(!said(&alone.judge().approvals).contains("mallory alone"), "{:?}", alone.judge().approvals);
    assert!(!alone.findings().iter().any(|found| found.contains("is not here")), "{:#?}", alone.findings());
    let line = fs::read_to_string(home.key("owner")).unwrap().split(' ').nth(1).unwrap().to_string();
    let cert = "docs/sdlc/approvals/cert.toml";
    alone.write(cert, &format!("about = \"approvers\"\ndecision = \"approve\"\nby = \"owner\"\nafter = []\napprovers = [\"owner ssh-ed25519-cert-v01@openssh.com {line}\"]\n"));
    assert!(alone.findings().iter().any(|found| found.starts_with(cert) && found.contains("is not `<name>")), "{:#?}", alone.findings());
}

#[test]
fn a_broken_copy_does_not_stand_in_the_way_of_the_entry() {
    let home = approved();
    let file = home.entries().into_iter().find(|file| file.contains("REQ-0001")).unwrap();
    home.write("docs/sdlc/approvals/AAA.toml", &home.read(&file));
    home.write("docs/sdlc/approvals/AAA.toml.sig", "nothing\n");
    home.accepts();
}

/// An app with its records above it would go to a store past them.
#[test]
fn ship_looks_for_records_above_the_app() {
    let home = approved();
    home.write("app/Cargo.toml", "[package]\nname = \"inner\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n\n[profile.release]\nopt-level = \"z\"\nlto = \"fat\"\ncodegen-units = 1\nstrip = \"symbols\"\npanic = \"abort\"\n");
    home.write("app/Cargo.lock", "version = 4\n\n[[package]]\nname = \"inner\"\nversion = \"0.1.0\"\n");
    home.write("app/src/lib.rs", "");
    home.commit();
    let inner = Home(home.0.join("inner"));
    fs::create_dir_all(&inner.0).unwrap();
    std::os::unix::fs::symlink(home.root().join("app"), inner.root()).unwrap();
    let args = ["ship", "--platform", "android", "--stage", "production", "--dry-run", "--static-only", "--package", "inner"];
    let said = inner.scion(&args, &[]).1;
    assert!(said.contains("the records of this app (docs/sdlc) are in"), "{said}");
}

/// A released project: everything done, approved and committed.
fn released() -> Home {
    let home = approved();
    home.story("done", "requirement = \"REQ-0001\"\n");
    home.write(RELEASE, "version = \"1.0\"\nscope = [\"STORY-0001\"]\n");
    home.commit();
    home.approve("REL-0001", "owner");
    home.commit();
    home
}

/// What the gate has against the signatures. That no test ran here is another matter.
fn unsigned(home: &Home) -> Vec<String> {
    home.judge().release.unwrap().missing.into_iter().filter(|why| !why.contains("not executed here")).collect()
}

/// A rejection is of the release and not of one text or one source.
#[test]
fn a_rejection_holds_whatever_is_changed_afterwards() {
    let home = released();
    assert_eq!(unsigned(&home), Vec::<String>::new());
    home.reject("REL-0001", "owner");
    home.commit();
    let holds = |home: &Home| unsigned(home).len() == 1 && unsigned(home)[0].contains("owner rejected it");
    assert!(holds(&home), "{:?}", unsigned(&home));
    home.write("src/more.rs", "// one comment\n");
    home.commit();
    assert!(holds(&home), "the source was changed: {:?}", unsigned(&home));
    home.write(RELEASE, "version = \"1.0\"\nscope = [\"STORY-0001\"]\ntext = \"other words\"\n");
    home.commit();
    assert!(holds(&home), "the text was changed: {:?}", unsigned(&home));
    home.approve("REL-0001", "owner");
    home.commit();
    assert_eq!(unsigned(&home), Vec::<String>::new());
}

/// The same work under another number is another release. Whoever approves it signs that they know of the rejection, whoever wrote the entry.
#[test]
fn rejected_work_under_another_number_is_approved_knowingly() {
    let second = "docs/sdlc/releases/REL-0002.toml";
    // By the same source, by the same story, and by neither.
    for (change, is_same) in [("", true), ("source", true), ("both", false)] {
        let home = released();
        home.reject("REL-0001", "owner");
        home.commit();
        if !change.is_empty() {
            home.write("src/more.rs", "// x\n");
        }
        let story = if change == "both" { "STORY-0002" } else { "STORY-0001" };
        home.write("docs/sdlc/stories/STORY-0002.toml", &home.read(STORY));
        home.write(second, &format!("version = \"1.1\"\nscope = [\"{story}\"]\n"));
        home.commit();
        let entry = home.draft(&["REL-0002"]).unwrap();
        let text = home.read(&entry);
        assert_eq!(text.contains("despite = [\"REL-0001 was rejected by owner: no ("), is_same, "{change}: {text}");
        // Somebody writes it by hand, without the words, or with others.
        let without: String = text.lines().filter(|line| !line.starts_with("despite")).map(|line| format!("{line}\n")).collect();
        home.remove(&entry);
        for (by_hand, counts) in [(without, !is_same), (text.replace("rejected by owner: no", "approved by owner: yes"), !is_same), (text, true)] {
            let mine = "docs/sdlc/approvals/mine.toml";
            home.write(mine, &by_hand);
            home.sign(mine, "owner");
            assert_eq!(unsigned(&home).iter().all(|why| !why.contains("approved without a word about this")), counts, "{change}: {by_hand}\n{:?}", unsigned(&home));
        }
    }
    // A rejection that was taken back is none.
    let home = released();
    home.reject("REL-0001", "owner");
    home.approve("REL-0001", "owner");
    home.write(second, "version = \"1.1\"\nscope = [\"STORY-0001\"]\n");
    home.commit();
    assert!(!home.read(&home.draft(&["REL-0002"]).unwrap()).contains("despite"));
}

/// One person begins two projects of one repository, with the same key. Neither is asked for the entries of the other.
#[test]
fn two_projects_of_one_person_are_two_chains() {
    let home = Home::new("");
    let (one, two) = (project_in(&home, "one"), project_in(&home, "two"));
    for project in [&one, &two] {
        rejected(project);
        project.approve("REQ-0001", "owner");
        project.commit();
    }
    for project in [&one, &two] {
        project.accepts();
        assert!(matches!(project.judge().approvals, Line::Ran(_)), "{:?}", project.judge().approvals);
    }
}

/// The commit before a rejection has the approval and does not know of the rejection. The clone does.
#[test]
fn a_rejection_on_another_branch_stops_the_release() {
    let home = released();
    home.git(&["branch", "build"]);
    home.reject("REL-0001", "owner");
    home.commit();
    home.git(&["checkout", "--quiet", "build"]);
    let why = unsigned(&home);
    assert!(why.len() == 1 && why[0].contains("REL-0001 was rejected by owner: no") && why[0].contains("on `main`"), "{why:?}");
    // Nobody is stopped by somebody who may not approve, nor by what was taken back.
    home.git(&["checkout", "--quiet", "main"]);
    home.approve("REL-0001", "owner");
    home.commit();
    home.git(&["checkout", "--quiet", "build"]);
    assert_eq!(unsigned(&home), Vec::<String>::new());
    home.git(&["checkout", "--quiet", "-b", "mallory"]);
    let entry = home.draft(&["REL-0001", "--reject", "--because", "mine"]).unwrap();
    home.sign(&entry, "mallory");
    home.commit();
    home.git(&["checkout", "--quiet", "build"]);
    assert_eq!(unsigned(&home), Vec::<String>::new());
    // A release of the same number in another project of the repository is another one.
    home.git(&["checkout", "--quiet", "-b", "other"]);
    let other = project_in(&home, "other");
    rejected(&other);
    other.story("done", "requirement = \"REQ-0001\"\n");
    other.write(RELEASE, "version = \"1.0\"\nscope = [\"STORY-0001\"]\n");
    other.commit();
    other.reject("REL-0001", "owner");
    other.commit();
    home.git(&["checkout", "--quiet", "--force", "build"]);
    assert_eq!(unsigned(&home), Vec::<String>::new());
}
