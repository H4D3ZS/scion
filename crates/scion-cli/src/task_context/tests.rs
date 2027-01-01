//! Every answer must be true (each name exists, each recipe is compiled), fit its budget, and
//! cover what the task needs.

use super::*;

const SIGNUP: &str = "Build a signup form with email and password. Show an error under a field that is \
                      not valid, keep the fields above the keyboard, and test it.";

/// Requests that together reach every kind of answer.
const TASKS: &[&str] = &[
    SIGNUP,
    "A list of 5000 contacts with a search field",
    "Fetch orders from a JSON server and show loading, an error and a retry button",
    "Cards that fade in and can be swiped away",
    "Take a photo and save it to the gallery",
    "Protect the notes with Face ID and keep the token in the keychain",
    "Two panes side by side on a tablet, one on a phone",
    "Dark theme switch that is still there on the next launch",
    "Read the heart rate from a Bluetooth strap",
    "Sell a subscription with in-app purchases",
    "A chat over a websocket",
    "Confirm before deleting, with undo",
];

fn pack(task: &str, budget: usize) -> Pack {
    build(&Request { task: task.into(), budget, ..Request::default() }, None).unwrap()
}

fn failure(error: &str) -> Pack {
    build(&Request { error: Some(error.into()), ..Request::default() }, None).unwrap()
}

fn has(pack: &Pack, name: &str) -> bool {
    pack.names.iter().any(|n| n == name)
}

/// The lines under one heading.
fn part<'a>(pack: &'a Pack, heading: &str) -> Vec<&'a str> {
    let lines = pack.context.lines().skip_while(|l| !l.starts_with(heading)).skip(1);
    lines.take_while(|l| !l.starts_with("## ")).filter(|l| !l.is_empty()).collect()
}

#[test]
fn every_name_exists_and_every_answer_fits_and_repeats() {
    for task in TASKS {
        for budget in [MIN_BUDGET, 1500, 3000, 6000] {
            let first = pack(task, budget);
            assert!(first.tokens() <= budget, "{task}: {} tokens of {budget}", first.tokens());
            assert_eq!(first.context, pack(task, budget).context, "{task}");
            for name in &first.names {
                let real = api::index().items.iter().any(|i| i.path == *name || i.path.ends_with(&format!("::{name}")));
                assert!(real, "{task}: `{name}` is not in the API index");
            }
        }
    }
}

/// Doctests compile every `rust` block of the guide except `rust,ignore`, so any recipe shown must
/// be a block of the guide, and every ignored block one that a test of its own compiles.
#[test]
fn every_recipe_shown_is_compiled() {
    let guide = skills::full_guide();
    let compiled = [
        include_str!("../../../scion/tests/sdk_recipe.rs"),
        include_str!("../../../scion/tests/notification_recipe.rs"),
        include_str!("../../../scion/tests/sign_in_recipe.rs"),
        include_str!("../../../scion/tests/widget_recipe.rs"),
        include_str!("../../../../examples/store-paywall/tests/guide.rs"),
    ];
    let ignored: Vec<&str> = guide.split("```rust,ignore\n").skip(1).filter_map(|b| b.split("```").next()).collect();
    assert!(ignored.len() >= 4, "{}", ignored.len());
    for recipe in ignored {
        assert!(compiled.iter().any(|file| file.contains(recipe)), "no file compiles this block:\n{recipe}");
    }
    let mut shown = 0;
    for task in TASKS {
        let context = pack(task, 6000).context;
        for block in context.split("```rust").skip(1) {
            let (_, code) = block.split_once('\n').unwrap();
            let code = code.split("```").next().unwrap().trim_end();
            let half = [true, false].iter().filter_map(|b| capability_recipe(*b)).any(|half| half.contains(code));
            assert!(half || guide.contains(code), "{task}: not a block of the guide:\n{code}");
            shown += 1;
        }
    }
    assert!(shown > TASKS.len(), "only {shown} blocks");
}

/// Recipe 17 is shown in halves; each has to stand alone, as the whole is what gets compiled.
#[test]
fn neither_half_of_the_device_recipe_uses_the_other() {
    let halves = [true, false].map(|calls_back| capability_recipe(calls_back).unwrap());
    for (half, other) in [(&halves[0], &halves[1]), (&halves[1], &halves[0])] {
        let mut words = other.split(|c: char| !c.is_alphanumeric() && c != '_');
        while let Some(word) = words.next() {
            if matches!(word, "fn" | "struct" | "enum") {
                let name = words.next().unwrap();
                assert!(!contains_word(half, name) || half.contains(&format!("{word} {name}")), "{name}");
            }
        }
    }
}

#[test]
fn a_signup_form_gets_inputs_state_validation_keyboard_and_tests_and_nothing_else() {
    let pack = pack(SIGNUP, DEFAULT_BUDGET);
    for name in [
        "UiContext::text_input", "UiContext::use_state", "UiContext::use_derived", "form_field", "password_field",
        "NodeBuilder::avoid_keyboard", "KeyboardBehavior", "NodeBuilder::test_id", "NodeBuilder::a11y_label",
    ] {
        assert!(has(&pack, name), "{name} is missing");
    }
    assert_eq!(pack.sections, ["form"]);
    // The plan pointer names the example of the same shape, not the counter.
    assert!(pack.context.contains("scion compose --example validated_form"), "{}", pack.context);
    // The test helpers are the same 900 bytes in every pack: at the default budget they are named
    // in "Left out" with the command that prints them, and come with a larger budget.
    assert!(pack.context.contains("how to test a screen") && !pack.context.contains("fn tap(rt: &mut Runtime"), "{}", pack.context);
    assert!(build(&Request { task: SIGNUP.into(), budget: 4000, ..Request::default() }, None).unwrap().context.contains("fn tap(rt: &mut Runtime"), "a larger budget brings the helpers");
    assert!(pack.modules.is_empty() && pack.unsupported.is_empty());
    for other in ["entering", "exiting", "spring", "camera", "websocket"] {
        assert!(!pack.context.to_lowercase().contains(other), "{other} has nothing to do with a form");
    }
}

#[test]
fn what_scion_lacks_comes_first_with_an_alternative_that_exists() {
    let pack = pack("Read the heart rate from a Bluetooth strap", DEFAULT_BUDGET);
    assert_eq!(pack.unsupported, ["Bluetooth", "Health data"]);
    let first = pack.context.lines().find(|l| l.starts_with("## ")).unwrap();
    assert_eq!(first, "## Not in Scion");
    assert!(pack.context.contains("scion plugin info ble"));
    // The same words, ruled out, are not a request.
    assert!(choose("A form, without Bluetooth").missing.is_empty());
}

/// A payment plugin without the rule for it invites a rejection by the store.
#[test]
fn a_payment_plugin_comes_with_the_store_rule_for_it() {
    for (task, plugin, rules) in [
        ("Sell a subscription with in-app purchases", "scion plugin add store`", ["3.1.1", "inside the app"]),
        ("Take card payments with Stripe for a pizza", "scion plugin add stripe", ["3.1.3(e)", "outside the app"]),
    ] {
        let context = pack(task, DEFAULT_BUDGET).context;
        assert!(context.contains(plugin), "{task}: {context}");
        for rule in rules {
            assert!(context.contains(rule), "{task}: {context}");
        }
    }
    // The request that names both gets both rules, and with them the answer.
    let both = pack("Sell a premium subscription with Stripe", DEFAULT_BUDGET).context;
    assert!(both.contains("3.1.1") && both.contains("3.1.3(e)"), "{both}");
    // Selling inside the app is not something Scion lacks.
    assert_eq!(pack("Sell a premium subscription with Stripe", DEFAULT_BUDGET).unsupported, ["Card payments"]);
    for (words, plugins) in MISSING.iter().filter(|m| m.what.contains("urchases") || m.what.contains("ayments")).map(|m| (m.note, m.plugins)) {
        assert!(words.contains("Store rule"), "{plugins:?}");
    }
}

/// Three answers said that Scion had none of these, a week after it did.
#[test]
fn what_an_app_adds_or_a_command_makes_is_not_called_missing() {
    for (task, sections, says) in [
        ("Add a paywall with a monthly and a yearly subscription", ["purchases"], "scion plugin add store"),
        ("A home screen widget that shows the next delivery", ["widgets"], "--kind widget"),
        ("Remind the user of a delivery with a local notification", ["notifications"], "scion add notifications"),
        ("Sign in with an email and a password, and keep the token", ["signing-in"], "router.gate(signed_in"),
        ("Open a product from shop://product/42", ["navigation"], "fn parse_deep_link("),
    ] {
        let pack = pack(task, DEFAULT_BUDGET);
        assert_eq!(pack.sections, sections, "{task}");
        assert!(pack.unsupported.is_empty() && !pack.context.contains("Not in Scion"), "{task}: {}", pack.context);
        assert!(pack.context.contains(says) && pack.context.contains("```rust"), "{task}: {}", pack.context);
    }
    for made in MADE {
        assert!(section(made.section).is_some(), "{}", made.section);
        for word in made.words {
            assert!(!MISSING.iter().any(|m| m.words.contains(word)), "`{word}` is there and missing");
            assert!(made_with(word).is_some_and(|text| text.contains(made.section)), "{word}");
        }
    }
    assert_eq!(made_with("a list of orders"), None);
}

/// How the answer of a photo picker reaches the screen was cut from the answer about the photo picker, because the
/// permission beside it answers at once.
#[test]
fn a_module_that_answers_later_brings_the_way_to_the_screen() {
    let context = pack("Pick a photo from the photo library, and handle a refused permission", DEFAULT_BUDGET).context;
    assert!(context.contains("cx.ui_poster()") && context.contains("SdkError::Denied"), "{context}");
}

/// Of 250 names in the answers to twenty tasks, 23 were used: "add" brought `add_months`, "order" the order of the focus.
#[test]
fn a_name_that_only_shares_a_word_is_not_listed() {
    for (task, gone) in [
        ("Add a wishlist tab with its own screen", "CalendarDate::add_months"),
        ("Remind the user with a local notification an hour before", "LocaleStore::set_locale"),
        ("Show the list of my orders", "FocusManager::order"),
    ] {
        assert!(!pack(task, DEFAULT_BUDGET).context.contains(gone), "{task}: {gone}");
    }
    // Tasks that the rule was not made with (`benchmarks/context/heldout.json`): these still have the name they need. One of the twelve lost
    // its name by the rule, and four never had it.
    for (task, wanted) in [
        ("Pull down to load the newest messages.", "pull_to_refresh"),
        ("Enter the six digit code from the text message.", "otp_pin_input"),
        ("Draw the temperature of the week as a line.", "line_chart"),
        ("Show the reviews of a product: the average and the stars.", "review_summary"),
    ] {
        assert!(has(&pack(task, DEFAULT_BUDGET), wanted), "{task}: {wanted}");
    }
}

/// The file that is read before the first task, and the answers to all of them.
#[test]
fn what_the_apps_agents_file_says_is_not_said_again() {
    let app = std::env::temp_dir().join(format!("scion-told-{}", std::process::id()));
    std::fs::create_dir_all(app.join("crates/home")).unwrap();
    let request = Request { task: SIGNUP.into(), ..Request::default() };
    let before = build(&request, Some(&app)).unwrap().context;
    std::fs::write(app.join("AGENTS.md"), "# Ours\nNothing about Scion.\n").unwrap();
    assert_eq!(build(&request, Some(&app)).unwrap().context, before, "a file of the team's own changes nothing");
    std::fs::write(app.join("AGENTS.md"), skills::generate_agents_md()).unwrap();
    let after = build(&request, Some(&app.join("crates/home"))).unwrap().context;
    std::fs::remove_dir_all(&app).unwrap();
    let agents = skills::generate_agents_md();
    for block in [SHAPE, "## Nearly always needed", "Signal::get_untracked() -> T"] {
        assert!(before.contains(block) && !after.contains(block) && agents.contains(block), "{block}");
    }
    assert!(after.contains("--example validated_form") && after.contains("## Recipe: form"), "{after}");
}

/// If one of these ever appears in the API, its row must go.
#[test]
fn nothing_called_missing_is_in_the_api() {
    for missing in MISSING {
        for word in missing.words {
            let name = word.replace([' ', '-', '\''], "_");
            let found = api::index().items.iter().find(|i| i.name().to_lowercase() == name && i.kind != "field");
            // `scion::sdk::location::Subscription` is a stream of positions.
            let found = found.filter(|i| i.path != "scion::sdk::location::Subscription");
            assert!(found.is_none(), "{}: {:?} exists", missing.what, found.map(|i| &i.path));
            assert!(!sdk_modules::WAVE1_MODULES.iter().any(|m| m.name.replace('-', "_") == name), "{word}");
        }
        for slug in missing.plugins {
            assert!(missing_text(missing).contains(&format!("scion plugin info {slug}`")), "no plugin `{slug}`");
        }
    }
}

#[test]
fn every_table_points_at_something_real() {
    for name in BASICS {
        assert!(names().by_short.contains_key(name), "{name}");
    }
    for (name, _) in CORE_PARTS.iter().map(|(n, h)| (*n, *h)).chain(GATED.iter().map(|(n, _)| (*n, ""))) {
        assert!(section(name).is_some_and(|s| s.text.lines().count() > 3), "no section `{name}`");
    }
    for (module, _) in CAPABILITY_WORDS {
        assert!(sdk_modules::WAVE1_MODULES.iter().any(|m| m.name == *module), "no module `{module}`");
    }
    for module in sdk_modules::WAVE1_MODULES {
        assert!(CAPABILITY_WORDS.iter().any(|(name, _)| *name == module.name), "no words for `{}`", module.name);
    }
    for (word, meanings) in SYNONYMS.iter().chain(PHRASES) {
        for meaning in terms(meanings) {
            let known = names().ranker.known(&meaning) || section_ranker().known(&meaning);
            assert!(known, "`{word}` leads to `{meaning}`, which nothing mentions");
        }
    }
}

/// Support is read from the capability registry, so it cannot drift from the parity tables.
#[test]
fn a_device_capability_brings_its_registry_facts() {
    let pack = pack("Take a photo", 6000);
    assert_eq!(pack.modules, ["camera"]);
    let module = sdk_modules::WAVE1_MODULES.iter().find(|m| m.name == "camera").unwrap();
    assert!(pack.context.contains(&module_facts(module)));
    assert!(pack.context.contains("scion add camera") && pack.context.contains("NSCameraUsageDescription"));
    assert!(has(&pack, "camera::capture_photo"));
}

#[test]
fn a_signature_brings_its_types_once() {
    for task in TASKS {
        let pack = pack(task, 6000);
        let mut listed: Vec<&str> = part(&pack, "## Nearly always");
        listed.extend(part(&pack, "## API"));
        listed.extend(part(&pack, "## Types"));
        let names: Vec<&str> = listed.iter().map(|l| l.split(" // ").next().unwrap_or(l).trim()).collect();
        for (i, name) in names.iter().enumerate() {
            assert!(!names[..i].contains(name), "{task}: `{name}` twice");
        }
    }
    let form = pack(SIGNUP, DEFAULT_BUDGET);
    assert!(form.context.contains("enum KeyboardBehavior { None, PadBottom }"), "{}", form.context);
}

/// `scion::motion::Preset` and the theme `Preset` share a name.
#[test]
fn a_type_is_the_one_its_function_means() {
    let entering = names().by_short["MotionModifiers::entering"];
    let types = types_in(entering);
    let preset = types.iter().find(|t| t.name() == "Preset").unwrap();
    assert!(preset.path.contains("motion"), "{}", preset.path);
    assert!(type_line(preset).unwrap().contains(&preset.path), "a name outside the prelude shows its path");
}

#[test]
fn what_the_caller_has_is_not_repeated() {
    let full = pack(SIGNUP, DEFAULT_BUDGET);
    let have = ["basics", "form", "test", "FormField::hint"].map(String::from).to_vec();
    let rest = build(&Request { task: SIGNUP.into(), have, ..Request::default() }, None).unwrap();
    // Two thirds, not a half: when `Field`, `Rule` and `Form` landed, the signup pack gained a
    // dozen items that answer this exact task, so the share a caller can already have shrank. What
    // the bound still catches is a pack that drops nothing at all.
    assert!(rest.tokens() * 3 < full.tokens() * 2, "{} of {}", rest.tokens(), full.tokens());
    for gone in ["## Recipe", "## Nearly always", "## Test it", "FormField::hint("] {
        assert!(!rest.context.contains(gone), "{gone}");
    }
    let unknown = build(&Request { task: SIGNUP.into(), have: vec!["fromm".into()], ..Request::default() }, None);
    assert!(unknown.is_ok(), "a name it does not know changes nothing");
}

#[test]
fn what_is_left_out_can_be_fetched() {
    let small = pack(SIGNUP, 700);
    assert!(!small.omitted.is_empty());
    for omitted in &small.omitted {
        assert!(small.context.contains(&omitted.get), "{}", omitted.what);
        if let Some((_, names)) = omitted.get.split_once("--section ") {
            section_text(names.trim_matches('`')).unwrap();
        }
    }
    assert!(small.context.contains("scion docs --guide"));
}

#[test]
fn a_failure_brings_its_verified_entry() {
    let log = "error[E0499]: cannot borrow `*cx` as mutable more than once at a time\n --> src/lib.rs:10:5\n";
    for (error, wanted) in [
        (log, "`app.cx-borrowed-twice` (verified)"),
        ("E0499", "End the chain with `;`"),
        ("SCION017", "unwrap"),
        ("build.cargo-race", "scion knowledge show 0003-"),
        ("nothing we know", "`unknown`"),
        ("E9999", "is not a code"),
    ] {
        let pack = failure(error);
        assert!(pack.context.contains(wanted), "{error}: {}", pack.context);
        assert!(pack.tokens() < 600, "{error}: {} tokens", pack.tokens());
    }
    assert!(!failure("E0499").context.contains("no recognisable error"));
}

#[test]
fn nonsense_and_bad_arguments_are_errors() {
    let error = build(&Request { task: "asdfgh qwerty".into(), ..Request::default() }, None).unwrap_err();
    assert!(error.contains("asdfgh"), "{error}");
    let run = |args: &[&str]| super::run(&args.iter().map(ToString::to_string).collect::<Vec<_>>()).unwrap_err();
    assert!(run(&["--task", "form", "--budget", "10"]).contains("500"));
    assert!(run(&["--task", "./missing.md"]).contains("no such file"));
    assert!(run(&["--task", "form", "--bogus"]).contains("--bogus"));
    assert!(section_text("nope").unwrap_err().contains("responsive"));
}

/// The MCP tool is the same function, and its schema lists the arguments it reads.
#[test]
fn the_mcp_tool_gives_the_same_answer() {
    let mut server = crate::mcp::McpServer::new_hello_lippie();
    let mut ask = |method: &str, params: Value| {
        server.handle_request(&json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params })).unwrap()["result"].take()
    };
    let answer = ask("tools/call", json!({ "name": TOOL, "arguments": { "task": SIGNUP, "budget": 2000, "have": ["test"] } }));
    let request = Request { task: SIGNUP.into(), budget: 2000, have: vec!["test".into()], error: None };
    assert_eq!(answer["structuredContent"], build(&request, None).unwrap().to_json(false));
    let wrong = ask("tools/call", json!({ "name": TOOL, "arguments": {} }));
    assert_eq!(wrong["isError"], true);
    let section = ask("tools/call", json!({ "name": TOOL, "arguments": { "section": "form" } }));
    assert!(section["structuredContent"]["context"].as_str().unwrap().contains("Form with validation"));

    let tools = ask("tools/list", json!({}));
    let named = tools["tools"].as_array().unwrap().iter().filter(|t| t["name"] == TOOL).count();
    assert_eq!(named, 1);
    // The list is in every request an agent makes. The budget rises only for a tool or an example
    // worth its bytes there; `validated_form` cost 18 of them.
    let bytes = tools.to_string().len();
    assert!(bytes < 12_400, "tools/list grew to {bytes} bytes");
    assert!(bytes > 12_000, "tools/list shrank to {bytes} bytes: the budget can come down with it");
}

/// Every plan the pointer can name is a plan `scion compose --example` has.
#[test]
fn the_plan_pointer_names_a_plan_that_exists() {
    let nearest = |task: &str| super::nearest_example(task);
    for (task, want) in [
        ("A sign-up screen with a password", "validated_form"),
        ("A list of contacts with a search field", "search_filter"),
        ("Plan cards, one column on a phone and three on a tablet", "responsive_cards"),
        ("Keep the best score", "score"),
        ("Two panes side by side", "counter"),
    ] {
        assert_eq!(nearest(task), want, "{task}");
    }
    for task in ["form", "search", "grid", "score", "nothing like any of them"] {
        assert!(crate::compose::EXAMPLES.contains(&nearest(task)), "{task}");
    }
}

/// The tasks the ranking was tuned on; a change that loses names fails here.
#[test]
fn recall_does_not_drop() {
    let wanted: &[(&str, &[&str])] = &[
        ("A list of 5000 contacts with a search field", &["VirtualList::builder", "UiContext::text_input", "UiContext::use_derived"]),
        ("Fetch orders from a JSON server and show loading, an error and a retry button", &["UiContext::use_query"]),
        ("Dark theme switch that is still there on the next launch", &["KvStore::set", "Theme::preset"]),
        ("Two panes side by side on a tablet, one on a phone", &["MasterDetail::new"]),
        ("Confirm before deleting", &["alert_dialog"]),
    ];
    for (task, names) in wanted {
        let pack = pack(task, DEFAULT_BUDGET);
        for name in *names {
            assert!(has(&pack, name), "{task}: `{name}` is missing from {:?}", pack.names);
        }
    }
}

/// `on_launch` and `LaunchReason` once took the place of the storage calls in a task about "the next
/// launch". A phrase stands for its meaning; the same word outside it still counts.
#[test]
fn a_phrase_is_searched_by_its_meaning_and_not_by_its_words() {
    let searched = |task: &str| {
        let query = query(task);
        ["storage", "launch"].map(|word| query.contains_key(&stem(word)))
    };
    assert_eq!(searched("Keep the total for the next launch"), [true, false]);
    assert_eq!(searched("Show what the launch was for"), [false, true]);
    assert_eq!(searched("Show what this launch was for, and keep it for the next launch"), [true, true]);
}
