//! Whose phone it is, over real starts of a process: what the app says before it is up never takes the place of what is kept.
#![cfg(feature = "sdk-notifications")]

use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use scion_core::Failure;
use scion_platform::PlatformError;
use scion_platform::sdk::PermissionStatus;
use scion_platform::sdk::push::{self, Fetched, LocalNotification, PushProvider};

struct Phone;

impl PushProvider for Phone {
    fn request_permission(&self) -> PermissionStatus {
        PermissionStatus::Granted
    }
    fn permission_status(&self) -> PermissionStatus {
        PermissionStatus::Granted
    }
    fn register(&self) -> Result<(), PlatformError> {
        Ok(())
    }
    fn schedule_local(&self, _: &LocalNotification) -> Result<(), PlatformError> {
        Ok(())
    }
    fn cancel_local(&self, _: u32) {}
    fn cancel_all(&self) -> Result<(), Failure> {
        Ok(())
    }
    fn set_badge(&self, _: u32) {}
}

/// One start: `early` is what `on_launch` says, and `late` what the app says once it is up. Prints who pushes are for before
/// the app is up, after it, and at the end, which pushes reach a handler, and which answers.
fn start(folder: &Path, early: &str, late: &str) {
    let heard = Arc::new(Mutex::new(Vec::new()));
    let (answers, silent) = (Arc::clone(&heard), Arc::clone(&heard));
    push::on_response(move |response| answers.lock().unwrap().push(response.text.unwrap_or_default()));
    push::on_background_push(move |push| {
        silent.lock().unwrap().push(push.payload_json);
        Fetched::New
    });
    if !early.is_empty() {
        assert_eq!(push::signed_in(early), Ok(None), "nothing is known yet");
    }
    push::keep_in(folder);
    // Answers are given on a thread of their own. One that is given before the last person is cleared away has a second here
    // to show itself, or the order would be seen only when that thread is the quicker one.
    let slips = Arc::clone(&heard);
    scion_core::forgets("a part that takes its time", move || {
        let until = Instant::now() + Duration::from_secs(1);
        while Instant::now() < until && slips.lock().unwrap().is_empty() {
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(())
    });
    let mut who = vec![push::person()];
    push::install(Phone);
    who.push(push::person());
    match late {
        "" => {}
        "out" => drop(scion_core::signed_out()),
        name => println!("CLEARED {}", push::signed_in(name).unwrap().is_some()),
    }
    who.push(push::person());
    for name in ["mia", "ben"] {
        let (tell, told) = std::sync::mpsc::channel();
        push::run_background(format!("{{\"scion_for\":\"{name}\"}}"), move |_| tell.send(()).unwrap());
        told.recv_timeout(Duration::from_secs(5)).unwrap();
    }
    // What an earlier process left is given on a thread of its own.
    let until = Instant::now() + Duration::from_millis(300);
    while Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    println!("WHO {who:?}");
    println!("HEARD {:?}", heard.lock().unwrap());
}

#[test]
fn what_is_said_before_the_app_is_up_never_takes_the_place_of_who_is_kept() {
    if let (Some(folder), Ok(says)) = (std::env::var_os("WHOSE_PHONE"), std::env::var("WHOSE_PHONE_SAYS")) {
        let (early, late) = says.split_once('/').unwrap();
        return start(Path::new(&folder), early, late);
    }
    let folder = std::env::temp_dir().join(format!("scion-whose-phone-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let run = |says: &str| {
        let out = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "what_is_said_before_the_app_is_up_never_takes_the_place_of_who_is_kept", "--nocapture"])
            .env("WHOSE_PHONE", &folder)
            .env("WHOSE_PHONE_SAYS", says)
            .output()
            .unwrap();
        let (said, log) = (String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned());
        assert!(out.status.success(), "{says}: {said}{log}");
        let line = |name: &str| said.lines().find_map(|line| line.split_once(name)).map(|(_, rest)| rest.trim().to_owned()).unwrap_or_default();
        (line("WHO "), line("HEARD "), line("CLEARED "), log)
    };
    let who = |before: &str, up: &str, end: &str| {
        let some = |name: &str| if name == "-" { "None".to_owned() } else { format!("Some({name:?})") };
        format!("[{}, {}, {}]", some(before), some(up), some(end))
    };
    let for_one = |name: &str| format!("{:?}", [format!("{{\"scion_for\":\"{name}\"}}")]);
    let types = |text: &str| {
        let answer = format!(r#"{{"what":"button","id":"chat","button":"answer","text":"{text}","link":"","payload":"{{}}","came":1,"given":0}}"#);
        std::fs::write(folder.join("a-1.json"), answer).unwrap();
    };

    // An app that never says it gets everything.
    let (whose, heard, ..) = run("/");
    assert_eq!((whose, heard.matches("scion_for").count()), (who("-", "-", "-"), 2));
    // Mia signs in, and the name is kept without another word.
    assert_eq!(run("/mia").0, who("-", "-", "mia"));
    let (whose, heard, ..) = run("/");
    assert_eq!((whose, heard), (who("mia", "mia", "mia"), for_one("mia")));
    assert_eq!(run("mia/").0, who("mia", "mia", "mia"), "saying it again changes nothing");

    // She signs out and Ben signs in. The next start has a default name in `on_launch`, because the app could not read its own.
    assert_eq!(run("/out").0, who("mia", "mia", ""));
    let (whose, heard, _, log) = run("mia/");
    assert_eq!((whose.as_str(), heard.as_str()), (who("", "", "").as_str(), "[]"), "a sign-out is not undone");
    assert!(log.contains("does not count") && !log.contains("mia"), "{log}");
    assert_eq!(run("/ben").0, who("", "", "ben"));
    let (whose, heard, _, log) = run("mia/");
    assert_eq!((whose.as_str(), heard.as_str()), (who("", "", "").as_str(), "[]"), "Mia's pushes do not come back to Ben's phone");
    assert!(log.contains("Nobody is signed in until") && !log.contains("ben"), "{log}");

    // Mia left an answer that no handler has finished, and nobody called `signed_out()`. It is not Ben's to send.
    run("/mia");
    types("I love you");
    let (whose, heard, ..) = run("ben/ben");
    assert_eq!((whose, heard), (who("", "", "ben"), for_one("ben")));
    assert!(!folder.join("a-1.json").exists());
    // The same while the app runs: it is cleared there, and the app hears that it was.
    let (whose, _, cleared, _) = run("/mia");
    assert_eq!((whose, cleared.as_str()), (who("ben", "ben", "mia"), "true"));
    types("Mia's own");
    let (_, heard, cleared, _) = run("/mia");
    assert!(heard.contains("Mia's own") && cleared == "false", "{heard}");
    std::fs::remove_dir_all(folder).unwrap();
}

/// A name said before the app is up signs the last person out where there is no screen yet. What a screen names cannot go there.
/// The log says so, and so does the next `signed_in`, once. **It clears nothing**: what the new person has saved by then would go
/// with it, which is what a correction of this did.
#[test]
fn what_a_screen_named_is_told_and_nothing_of_the_next_person_is_lost() {
    let Ok(case) = std::env::var("WHOSE_DRAFT") else {
        for case in ["says it", "signs out first", "from a thread"] {
            let out = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "what_a_screen_named_is_told_and_nothing_of_the_next_person_is_lost", "--nocapture"])
                .env("WHOSE_DRAFT", case)
                .env("SCION_APP_DATA_DIR", std::env::temp_dir().join(format!("scion-whose-draft-data-{}", std::process::id())))
                .output()
                .unwrap();
            let log = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "{case}: {}{log}", String::from_utf8_lossy(&out.stdout));
            assert!(log.contains("NOT EVERYTHING OF THEIRS IS CLEARED") && !log.contains("mia"), "{log}");
            assert!(log.contains("push::person() was asked before the app was up"), "{log}");
        }
        let _ = std::fs::remove_dir_all(std::env::temp_dir().join(format!("scion-whose-draft-data-{}", std::process::id())));
        return;
    };
    let folder = std::env::temp_dir().join(format!("scion-whose-draft-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(folder.join("push")).unwrap();
    std::fs::write(folder.join("push/who"), "mia").unwrap();
    let saved = folder.join("session.txt");
    std::fs::write(&saved, "Mia's").unwrap();

    assert_eq!(push::person(), None, "where the name is kept is not known yet");
    push::signed_in("guest").unwrap();
    push::keep_in(folder.join("push"));
    push::install(Phone);
    let mut app = scion_core::Runtime::new();
    scion_platform::storage::owed::app_is_about_to_be_built();
    let file = saved.clone();
    app.build(move |cx| {
        let file = file.clone();
        cx.forgets("the session", move || Ok(std::fs::remove_file(&file)?));
    });
    // The first frame. What this start signed out is not made up for: the file may be of the one who was named in `on_launch`.
    scion_platform::storage::owed::finish();
    assert!(saved.exists() && !scion_core::take_rebuild_request(), "there was no screen to ask");
    assert!(scion_platform::may_hold_former_data());
    let names_it = |answer: &Option<scion_core::SignedOut>| {
        answer.as_ref().is_some_and(|it| it.left.iter().any(|part| part.what.contains("cx.forgets")))
    };
    match case.as_str() {
        "signs out first" => {
            // As the guide has it. What was left goes now, and there is nothing to tell.
            assert!(scion_core::signed_out().left.iter().all(|part| part.what != "the screens"));
            assert!(!saved.exists());
            std::fs::write(&saved, "Ben's").unwrap();
            assert_eq!(push::signed_in("ben").unwrap(), None);
        }
        "from a thread" => {
            std::fs::write(&saved, "Ben's").unwrap();
            for turn in 0..4 {
                let answer = std::thread::spawn(|| push::signed_in("ben").unwrap()).join().unwrap();
                assert_eq!((names_it(&answer), answer.is_some()), (turn == 0, turn == 0), "told once");
                assert_eq!(push::person().as_deref(), Some("ben"), "turn {turn}: it holds");
            }
        }
        _ => {
            // His session first, and then who he is.
            std::fs::write(&saved, "Ben's").unwrap();
            assert!(names_it(&push::signed_in("ben").unwrap()), "the app has to hear it");
            assert_eq!((push::signed_in("ben").unwrap(), push::person().as_deref()), (None, Some("ben")), "once is enough");
        }
    }
    assert_eq!(std::fs::read_to_string(&saved).unwrap(), "Ben's", "{case}: what he saved is his");
    assert!(!push::is_misdirected("{\"scion_for\":\"ben\"}"), "and his pushes come");
    std::fs::remove_dir_all(folder).unwrap();
}

/// A push has signed Mia out, and the note says that her screens are still to be cleared. Each case is a start of the app after it.
#[test]
fn what_is_owed_is_not_cleared_for_somebody_who_is_signed_in_and_a_name_of_the_builder_is_not_one() {
    let Ok(case) = std::env::var("WHOSE_SESSION") else {
        for case in ["a task signed ben in", "the builder finds her session"] {
            let folder = std::env::temp_dir().join(format!("scion-whose-session-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(folder.join("push")).unwrap();
            for (file, text) in [("push/who", ""), ("scion-sign-out-owed", "told of the rest"), ("session", "a session")] {
                std::fs::write(folder.join(file), text).unwrap();
            }
            let out = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "what_is_owed_is_not_cleared_for_somebody_who_is_signed_in_and_a_name_of_the_builder_is_not_one", "--nocapture"])
                .env("WHOSE_SESSION", case)
                .env("SCION_APP_DATA_DIR", &folder)
                .output()
                .unwrap();
            let log = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "{case}: {}{log}", String::from_utf8_lossy(&out.stdout));
            assert!(!log.contains("ben") && !log.contains("mia"), "no name in the log: {log}");
            std::fs::remove_dir_all(folder).unwrap();
        }
        return;
    };
    let session = scion_platform::storage::app_data_path("session");
    push::keep_in(scion_platform::storage::app_data_path("push"));
    push::install(Phone);
    let is_bens = case == "a task signed ben in";
    if is_bens {
        push::signed_in("ben").unwrap();
    }
    scion_platform::storage::owed::app_is_about_to_be_built();
    let mut app = scion_core::Runtime::new();
    let file = session.clone();
    app.build(move |cx| {
        if !is_bens && file.exists() {
            push::signed_in("mia").unwrap();
        }
        let file = file.clone();
        cx.forgets("the session", move || Ok(std::fs::remove_file(&file)?));
    });
    scion_platform::storage::owed::finish();
    let now = (session.exists(), push::person(), scion_platform::may_hold_former_data(), scion_core::take_rebuild_request());
    let want = if is_bens { (true, Some("ben".to_owned()), true, false) } else { (false, Some(String::new()), false, true) };
    assert_eq!(now, want, "{case}");
}
