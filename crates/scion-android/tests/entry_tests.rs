//! What a text field tells Android's keyboard and its autofill services, for every kind of field there is, and that no
//! secret gets past it. Tier: host test. What a keyboard then does is seen on a device.

use std::fs;
use std::path::PathBuf;

use scion_android::entry::FieldEntry;
use scion_android::pack::unpack_entries;
use scion_android::{AndroidFramePacker, EventQueue, PackedBatch, flush_frame_batch};
use scion_core::{Capitals, Keyboard, NodeBuilder, NodeId, ResolvedTextStyle, Runtime, Signal, TextContent, UiContext, native};
use scion_layout::{LayoutEngine, MockTextMeasurer};

// `android.text.InputType`, as `javap -constants` prints it for android-37.0.
const TEXT: i32 = 1;
const NUMBER: i32 = 2;
const PHONE: i32 = 3;
const DECIMAL: i32 = 8192;
const NUMBER_PASSWORD: i32 = 16;
const URI: i32 = 16;
const EMAIL: i32 = 32;
const PASSWORD: i32 = 128;
const VISIBLE_PASSWORD: i32 = 144;
const CAP_ALL: i32 = 4096;
const CAP_WORDS: i32 = 8192;
const CAP_SENTENCES: i32 = 16384;
const AUTO_CORRECT: i32 = 32768;
const MULTI_LINE: i32 = 131_072;
const NO_SUGGESTIONS: i32 = 524_288;

struct App {
    rt: Runtime,
    layout: LayoutEngine,
    packer: AndroidFramePacker,
}

impl App {
    fn new(ui: impl FnOnce(&mut UiContext<'_>)) -> Self {
        let mut rt = Runtime::new();
        rt.build(|cx| {
            cx.screen(ui);
        });
        Self { rt, layout: LayoutEngine::new(), packer: AndroidFramePacker::new() }
    }

    fn flush(&mut self) -> PackedBatch {
        flush_frame_batch(&mut self.rt, &mut self.layout, &mut MockTextMeasurer::new(), &mut EventQueue::new(), &mut self.packer)
    }

    fn entries(&mut self) -> Vec<FieldEntry> {
        unpack_entries(&self.flush()).expect("decodes")
    }
}

/// What Java is told about one field that `ask` has made of a plain one.
fn field(ask: impl FnOnce(NodeBuilder<'_>) -> NodeBuilder<'_>) -> FieldEntry {
    let mut app = App::new(|cx| {
        let text = cx.create_signal(String::new());
        ask(cx.text_input(text));
    });
    let mut entries = app.entries();
    assert_eq!(entries.len(), 1, "{entries:?}");
    entries.remove(0)
}

fn told(entry: &FieldEntry) -> (i32, Option<&str>, bool) {
    (entry.input_type, entry.hint.as_deref(), entry.is_secret)
}

#[test]
fn every_keyboard_opens() {
    for (keyboard, expected) in [
        (Keyboard::Text, TEXT | CAP_SENTENCES | AUTO_CORRECT),
        (Keyboard::Email, TEXT | EMAIL | NO_SUGGESTIONS),
        (Keyboard::Number, NUMBER),
        (Keyboard::Decimal, NUMBER | DECIMAL),
        (Keyboard::Phone, PHONE),
        (Keyboard::Url, TEXT | URI | NO_SUGGESTIONS),
    ] {
        assert_eq!(told(&field(|f| f.keyboard(keyboard))), (expected, None, false), "{keyboard:?}");
    }
    assert_eq!(told(&field(|f| f)), (TEXT | CAP_SENTENCES | AUTO_CORRECT, None, false), "a field that says nothing is prose");
}

#[test]
fn every_content_has_its_hint_and_its_keyboard() {
    let plain = TEXT | NO_SUGGESTIONS;
    let secret = TEXT | VISIBLE_PASSWORD | NO_SUGGESTIONS;
    for (content, expected) in [
        (TextContent::Name, (plain | CAP_WORDS, Some("name"), false)),
        (TextContent::GivenName, (plain | CAP_WORDS, Some("personGivenName"), false)),
        (TextContent::FamilyName, (plain | CAP_WORDS, Some("personFamilyName"), false)),
        (TextContent::Email, (plain | EMAIL, Some("emailAddress"), false)),
        (TextContent::Phone, (PHONE, Some("phone"), false)),
        (TextContent::Url, (plain | URI, None, false)),
        (TextContent::Username, (plain, Some("username"), false)),
        (TextContent::Password, (secret, Some("password"), true)),
        (TextContent::NewPassword, (secret, Some("newPassword"), true)),
        (TextContent::OneTimeCode, (NUMBER, Some("smsOTPCode"), true)),
        (TextContent::StreetAddress, (plain | CAP_WORDS, Some("streetAddress"), false)),
        (TextContent::PostalCode, (plain | CAP_ALL, Some("postalCode"), false)),
        (TextContent::CardNumber, (NUMBER, Some("creditCardNumber"), true)),
        (TextContent::CardSecurityCode, (NUMBER, Some("creditCardSecurityCode"), true)),
    ] {
        assert_eq!(told(&field(|f| f.content_type(content))), expected, "{content:?}");
    }
}

/// A secret by what it takes, by its mask and by the box around it. None is corrected, suggested or learnt, whatever the
/// app asks for.
#[test]
fn no_secret_is_corrected_suggested_or_learnt() {
    let eager = |f: NodeBuilder<'_>, keyboard| f.keyboard(keyboard).capitals(Capitals::Sentences).autocorrect(true).id();
    for keyboard in Keyboard::ALL {
        let mut app = App::new(|cx| {
            let text: Vec<Signal<String>> = (0..8).map(|_| cx.create_signal(String::new())).collect();
            for (at, content) in
                [TextContent::Password, TextContent::NewPassword, TextContent::OneTimeCode, TextContent::CardNumber, TextContent::CardSecurityCode]
                    .into_iter()
                    .enumerate()
            {
                let field = cx.text_input(text[at]).content_type(content);
                eager(field, keyboard);
            }
            eager(cx.text_input(text[5]).font_family("scion:secure"), keyboard);
            cx.vstack(|cx| {
                eager(cx.text_input(text[6]), keyboard);
                eager(cx.rich_text_input(text[7]), keyboard);
            })
            .private();
        });
        let entries = app.entries();
        assert_eq!(entries.len(), 8);
        for entry in entries {
            assert!(entry.is_secret, "{entry:?}");
            assert_eq!(entry.input_type & AUTO_CORRECT, 0, "{keyboard:?}: {entry:?}");
            if entry.input_type & 15 == TEXT {
                assert_ne!(entry.input_type & NO_SUGGESTIONS, 0, "{keyboard:?}: {entry:?}");
                let variation = entry.input_type & 4080;
                assert!([PASSWORD, VISIBLE_PASSWORD].contains(&variation), "{keyboard:?}: {entry:?}");
            }
        }
    }
}

/// The mask is the eye's to take away. What was a password stays one, and a masked field is never told to be a visible one.
#[test]
fn a_password_that_is_shown_is_still_a_secret() {
    let mut app = App::new(|cx| {
        let (text, masked) = (cx.create_signal(String::new()), cx.create_signal(true));
        cx.text_input(text).font_family("scion:secure").reactive(move |patch| {
            let font_family = masked.get().then(|| "scion:secure".to_string());
            patch.set_text_style(ResolvedTextStyle { font_family, ..ResolvedTextStyle::default() });
        });
        cx.button("Show").on_tap(move || masked.update(|on| *on = !*on));
    });
    let masked = app.entries().remove(0);
    assert_eq!(told(&masked), (TEXT | PASSWORD | NO_SUGGESTIONS, Some("password"), true));
    let eye = app.rt.nodes().find(|(_, node)| node.text.as_deref() == Some("Show")).expect("the eye").0;
    assert!(app.rt.tap(eye));
    let shown = app.entries().remove(0);
    assert_eq!(told(&shown), (TEXT | VISIBLE_PASSWORD | NO_SUGGESTIONS, None, true));
    assert!(app.rt.tap(eye));
    assert_eq!(app.entries().remove(0).input_type, masked.input_type);

    assert_eq!(field(|f| f.font_family("scion:secure").keyboard(Keyboard::Number)).input_type, NUMBER | NUMBER_PASSWORD);
}

#[test]
fn lines_are_kept_and_what_is_no_field_says_nothing() {
    let mut app = App::new(|cx| {
        let text = cx.create_signal(String::new());
        cx.rich_text_input(text);
        cx.text("Notes");
        cx.button("Save");
    });
    let entries = app.entries();
    assert_eq!(entries.iter().map(|entry| entry.input_type).collect::<Vec<_>>(), [TEXT | CAP_SENTENCES | AUTO_CORRECT | MULTI_LINE]);
    assert_eq!(app.entries(), [], "a frame that changes no field tells of none");
}

/// The platform's search field has a type of its own. A private one is a secret like any other.
#[test]
fn a_search_field_keeps_its_own_type_unless_it_is_private() {
    let search = |is_private: bool| {
        App::new(|cx| {
            let text = cx.create_signal(String::new());
            let field = cx.text_input(text).tag(native::SEARCH);
            if is_private {
                field.private();
            }
        })
        .entries()
    };
    assert_eq!(search(false), []);
    assert_eq!(told(&search(true)[0]), (TEXT | VISIBLE_PASSWORD | NO_SUGGESTIONS, None, true));
}

fn java(class: &str) -> String {
    let path = format!("../../templates/android-runner/src/dev/scion/runner/{class}.java");
    fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(path)).expect("a runner source")
}

/// The code of a `case` or a method: from `start` to the first `end` behind it.
fn section<'s>(source: &'s str, start: &str, end: &str) -> &'s str {
    let (_, rest) = source.split_once(start).unwrap_or_else(|| panic!("no `{start}`"));
    rest.split_once(end).unwrap_or_else(|| panic!("no end of `{start}`")).0
}

/// Java applies what it is told and decides nothing. This reads the source.
#[test]
fn the_runner_applies_what_it_is_told() {
    let mounter = java("ScionViewMounter");
    let case = section(&mounter, "case OP_ENTRY: {", "break;");
    let order = ["long id = unpackId(", "int inputType = opcodes[oi++]", "boolean secret = opcodes[oi++] != 0", "optString(strings, opcodes[oi++])"];
    assert!(order.iter().map(|part| case.find(part).expect(part)).is_sorted());
    let apply = section(&mounter, "private void setEntry(", "\n    }\n");
    for call in ["field.setRawInputType(inputType)", "field.setAutofillHints(hint)", "options | NO_LEARNING", "field.setImportantForAutofill(View.IMPORTANT_FOR_AUTOFILL_NO)"] {
        assert!(apply.contains(call), "{call}");
    }
    // The return key must not take the flag away again.
    assert!(section(&mounter, "case OP_SET_RETURN_KEY_TYPE: {", "break;").contains("setImeOptions(action | learns)"));
}

/// Android keeps the text of every field that has an id, a password too, where no rule of the core reaches. So each field is
/// made without it. This reads the source: that a saved state holds no password is to be seen on a device.
#[test]
fn android_saves_no_fields_text_by_itself() {
    let (mounter, search, host) = (java("ScionViewMounter"), java("ScionSearch"), java("ScionHost"));
    let create = section(&mounter, "private void createView(", "\n    }\n");
    let made: Vec<&str> = create.split("new EditText(activity);").skip(1).collect();
    assert_eq!(made.len(), 2);
    for rest in made {
        assert!(rest.split("view = edit;").next().unwrap().contains("edit.setSaveEnabled(false);"), "{rest}");
    }
    // Nowhere else is one made.
    for entry in fs::read_dir(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../templates/android-runner/src/dev/scion/runner")).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        let source = java(name.trim_end_matches(".java"));
        let expected = if name == "ScionViewMounter.java" { 2 } else { 0 };
        assert_eq!(source.matches("new EditText(").count(), expected, "{name} makes a text field");
    }
    // The field inside the platform's search view has an id from the start.
    assert!(search.contains("        setSaveEnabled(false);\n        setSaveFromParentEnabled(false);"));
    assert!(search.contains("field.setSaveEnabled(false);"));
    assert!(host.contains("rootView.setSaveFromParentEnabled(false);"));
}

#[test]
fn a_node_that_is_gone_has_no_entry() {
    assert_eq!(FieldEntry::read(&Runtime::new(), NodeId::default()), None);
}
