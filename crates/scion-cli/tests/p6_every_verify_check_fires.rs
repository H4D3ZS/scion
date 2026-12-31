//! Every defect `scion verify` can report has a scene that makes it report it.
//!
//! `scion verify` is what an agent trusts instead of a device, and a `passed: true` report is the
//! whole of its evidence. A detector whose test nothing ever wrote is indistinguishable from one
//! whose predicate is wrong: both report nothing, forever, and the audit passes. At `c65eaee` five of
//! the eleven kinds were in that state — `sibling_overlap`, `interactive_overlap`, `zero_area`,
//! `placeholder_copy` and `release_links_interpreter` were named by no test in the workspace.
//!
//! Each scene below is paired with a near miss, so the test says the detector looks at the right
//! thing and not merely that it fires on something. [`every_kind_has_a_test`] goes through
//! [`ViolationKind::ALL`], so a new detector fails this file until a scene is written for it. The kinds that
//! are about a route are planted in `verify_every_screen.rs`.

use std::fs;
use std::path::PathBuf;

use scion_cli::verify::{ViolationKind, run_verify_with_builder};
use scion_core::{Align, Runtime, ScrollAxis};

/// The tags `kind` was reported against, over the whole device matrix.
fn flagged(kind: &str, builder: impl Fn(&mut Runtime)) -> Vec<String> {
    let report = run_verify_with_builder("p6", builder);
    let mut tags: Vec<String> = report
        .violations
        .iter()
        .filter(|violation| violation.kind == kind)
        .filter_map(|violation| violation.tag.clone())
        .collect();
    tags.sort();
    tags.dedup();
    tags
}

#[test]
fn a_leaf_with_no_area_is_reported_and_one_with_area_is_not() {
    let scene = |width: f32| {
        move |rt: &mut Runtime| {
            rt.build(|cx| {
                cx.screen(|cx| {
                    cx.text("Balance").width(width).height(20.0).tag("amount");
                });
            });
        }
    };
    assert_eq!(flagged("zero_area", scene(0.0)), ["amount"]);
    assert_eq!(flagged("zero_area", scene(80.0)), [] as [&str; 0]);
}

/// 902 of the 1,751 findings on the two labs were blank passcode slots and days outside the month. Letting
/// every empty text pass would have hidden a name that did not arrive along with them, so a blank has to say
/// that it is one, and is reported as that.
#[test]
fn an_empty_text_is_a_defect_until_it_says_it_is_a_blank() {
    let scene = |rt: &mut Runtime| {
        rt.build(|cx| {
            cx.screen(|cx| {
                cx.hstack(|cx| {
                    cx.text("").tag("a name that did not arrive");
                    cx.text("").tag("justify:the first week starts on a Tuesday");
                });
                cx.hstack(|cx| {
                    cx.text("").tag("a passcode slot");
                })
                .a11y_hidden(true);
                // Hidden from a reader or not, a text with words in it is not a blank.
                cx.text("Housing").width(0.0).height(20.0).a11y_hidden(true).tag("words");
                cx.text("Balance").tag("amount");
            });
        });
    };
    assert_eq!(flagged("zero_area", scene), ["a name that did not arrive", "words"]);
    assert_eq!(
        flagged("empty_by_design", scene),
        ["a passcode slot", "justify:the first week starts on a Tuesday"]
    );
    let blanks = |rt: &mut Runtime| {
        rt.build(|cx| {
            cx.screen(|cx| {
                cx.hstack(|cx| {
                    cx.text("").a11y_hidden(true);
                });
                cx.text("Balance");
            });
        });
    };
    let report = run_verify_with_builder("p6", blanks);
    assert!(report.total_violations == 0 && report.tiers.finish > 0, "reported, and not blocking: {:?}", report.tiers);

    // As wide as its column, an empty text can be a line that waits for an error to show. Nobody is told that it
    // is a fault, and nobody is told that it is not.
    let waiting = |rt: &mut Runtime| {
        rt.build(|cx| {
            cx.screen(|cx| {
                cx.text("Password");
                cx.text("");
            });
        });
    };
    let report = run_verify_with_builder("p6", waiting);
    assert!(report.violations.is_empty(), "{:?}", report.violations);
    assert!(report.not_judged.iter().any(|line| line.contains("24 empty texts")), "{:?}", report.not_judged);
}

/// The two components the false positives came from, as an app uses them.
#[test]
fn the_blanks_of_the_components_say_that_they_are_blanks() {
    use scion_ui::prelude::*;
    let report = run_verify_with_builder("p6", |rt| {
        rt.build(|cx| {
            let theme = Preset::Shadcn.resolve(cx);
            let code = cx.use_state(String::new());
            let day = cx.use_state(CalendarDate::new(2026, 12, 12));
            PageScaffold::new(theme).mount(cx, move |cx| {
                otp_pin_input(cx, code, 4, theme);
                calendar_picker(cx, day, CalendarDate::new(2026, 12, 12), theme);
            });
        });
    });
    let zero: Vec<_> = report.violations.iter().filter(|v| v.kind == ViolationKind::ZeroArea).collect();
    assert!(zero.is_empty(), "{zero:?}");
    let blanks = report.violations.iter().filter(|v| v.kind == ViolationKind::EmptyByDesign).count();
    // Four slots, and the eleven days of December 2026's six weeks that are in another month.
    assert_eq!(blanks, (4 + 11) * report.total_scenarios);
}

/// Both phones take touches around a switch, which is lower than a finger, but only inside the container it is
/// in. So the switch is held to the room it has, and not to its own height or to nothing.
#[test]
fn a_switch_without_room_for_a_finger_is_reported_and_one_with_room_is_not() {
    let scene = |row: f32, align: Align| {
        move |rt: &mut Runtime| {
            rt.build(|cx| {
                cx.screen(|cx| {
                    cx.vstack(|cx| {
                        let on = cx.create_signal(true);
                        cx.hstack(|cx| {
                            cx.switch(on).a11y_label("Price alerts").tag("alerts");
                        })
                        .align_items(align)
                        .height(row);
                    })
                    .height(200.0);
                });
            });
        }
    };
    let kind = "touch_target_too_small";
    assert_eq!(flagged(kind, scene(32.0, Align::Center)), ["alerts"]);
    assert_eq!(flagged(kind, scene(44.0, Align::Center)), [] as [&str; 0]);
    // The row is high enough, and the switch lies against its edge, where a touch above it is not taken.
    assert_eq!(flagged(kind, scene(44.0, Align::Start)), ["alerts"]);

    // What is below the fold is scrolled to before it is touched, so the edge of the scroller takes no room.
    let below = |rt: &mut Runtime| {
        rt.build(|cx| {
            cx.screen(|cx| {
                cx.scroll_view(ScrollAxis::Vertical, |cx| {
                    let on = cx.create_signal(true);
                    cx.view(|_| {}).height(3000.0);
                    cx.hstack(|cx| {
                        cx.switch(on).a11y_label("Price alerts").tag("alerts");
                    })
                    .align_items(Align::Center)
                    .height(48.0);
                });
            });
        });
    };
    assert_eq!(flagged(kind, below), [] as [&str; 0]);
}

#[test]
fn copy_an_agent_left_behind_is_reported_and_real_copy_is_not() {
    let scene = |text: &'static str| {
        move |rt: &mut Runtime| {
            rt.build(|cx| {
                cx.screen(|cx| {
                    cx.text(text).tag("headline");
                });
            });
        }
    };
    assert_eq!(flagged("placeholder_copy", scene("Lorem ipsum dolor sit amet")), ["headline"]);
    assert_eq!(flagged("placeholder_copy", scene("TODO")), ["headline"]);
    // `todo` counts only as the whole text: a sentence about a to-do list is copy.
    assert_eq!(flagged("placeholder_copy", scene("Three things to do today")), [] as [&str; 0]);
}

#[test]
fn siblings_that_sit_on_each_other_are_reported_and_ones_in_a_row_are_not() {
    let scene = |pull: f32| {
        move |rt: &mut Runtime| {
            rt.build(|cx| {
                cx.screen(|cx| {
                    cx.hstack(|cx| {
                        cx.view(|_| {}).width(100.0).height(40.0).tag("left");
                        cx.view(|_| {}).width(100.0).height(40.0).margin_start(pull).tag("right");
                    })
                    .width(300.0)
                    .height(60.0);
                });
            });
        }
    };
    assert_eq!(flagged("sibling_overlap", scene(-60.0)), ["left"]);
    assert_eq!(flagged("sibling_overlap", scene(8.0)), [] as [&str; 0]);
}

#[test]
fn controls_that_cover_each_other_are_reported_and_stacked_plain_views_are_not() {
    // A `ZStack` is left out of the sibling check on purpose: things are meant to lie over each other
    // in one. Two controls in it still cannot both be tapped, which is what this detector is for.
    let scene = |control: bool| {
        move |rt: &mut Runtime| {
            rt.build(|cx| {
                cx.screen(|cx| {
                    cx.zstack(|cx| {
                        if control {
                            cx.button("Save").width(120.0).height(44.0).a11y_label("Save").tag("save");
                            cx.button("Cancel").width(120.0).height(44.0).a11y_label("Cancel").tag("cancel");
                        } else {
                            cx.view(|_| {}).width(120.0).height(44.0).tag("save");
                            cx.view(|_| {}).width(120.0).height(44.0).tag("cancel");
                        }
                    })
                    .width(300.0)
                    .height(200.0);
                });
            });
        }
    };
    assert_eq!(flagged("interactive_overlap", scene(true)), ["save"]);
    assert_eq!(flagged("interactive_overlap", scene(false)), [] as [&str; 0]);
}

/// Kinds that no scene can reach, with what does reach them. One here is still covered; it is just
/// not covered from a built tree.
const NOT_FROM_A_SCENE: &[(ViolationKind, &str)] = &[
    (
        ViolationKind::ReleaseLinksInterpreter,
        "reads the symbols of a built binary, not a tree: `ship_tests.rs` and `hot_release_audit.rs`",
    ),
    (ViolationKind::NativeFrameDiffers, "read from UIKit's views, not from an arena: `native_verify.rs`"),
    (ViolationKind::OffScreen, "the same: `native_verify.rs`"),
    (ViolationKind::ControlCovered, "the same: `native_verify.rs`"),
    (ViolationKind::IconOnLabel, "the same: `native_verify.rs`"),
    (ViolationKind::PictureChanged, "compares pictures: the tests in `verify/native/baseline.rs`"),
];

/// "$2.\u{2026}" stood on the first screen of a reference app at large type, and the audit passed: the text was inside its frame.
#[test]
fn an_amount_may_not_be_cut_and_a_name_may() {
    let scene = |text: &'static str, width: f32| {
        move |rt: &mut Runtime| {
            rt.build(|cx| {
                cx.screen(|cx| {
                    cx.text(text).max_lines(1).width(width).tag("text");
                });
            });
        }
    };
    for value in ["$12,650.00", "-$1,234.5k", "$710 of $740", "98.6%", "12:45:30"] {
        assert_eq!(flagged("value_cut", scene(value, 40.0)), ["text"], "{value}");
    }
    assert_eq!(flagged("value_cut", scene("$12", 300.0)), [] as [&str; 0]);
    for name in ["Harbour Insurance", "Entertainment \u{b7} 28 Dec", "Odeon 7"] {
        assert_eq!(flagged("value_cut", scene(name, 40.0)), [] as [&str; 0], "{name} is itself with an ellipsis, too");
    }
}

/// "Entertai", and "nment" below it.
#[test]
fn a_word_is_broken_where_the_screen_had_room_for_it() {
    let scene = |rt: &mut Runtime| {
        rt.build(|cx| {
            cx.screen(|cx| {
                cx.text("Entertainment").font_size(14.0).width(60.0).tag("a narrow column");
                cx.text("Entertainment").font_size(14.0).width(60.0).max_lines(1).tag("one line, with an ellipsis");
                cx.text("In two or three lines").font_size(14.0).width(280.0).tag("between words");
                cx.text("Donaudampfschifffahrtselektrizitaetenhauptbetriebswerk").tag("no screen has room");
                cx.text("ada.lovelace@example.com").font_size(14.0).width(60.0).tag("an address");
                cx.text("\u{4ea4}\u{6613}\u{8bb0}\u{5f55}\u{4ea4}\u{6613}\u{8bb0}\u{5f55}").font_size(14.0).width(60.0).tag("a script without spaces");
            });
        });
    };
    assert_eq!(flagged("word_broken", scene), ["a narrow column"]);

    let passes = |tag: &'static str| {
        run_verify_with_builder("p6", move |rt: &mut Runtime| {
            rt.build(|cx| {
                cx.screen(|cx| {
                    cx.text("Entertainment").font_size(14.0).width(60.0).tag(tag);
                });
            });
        })
        .passed
    };
    assert!(!passes("a narrow column"), "it blocks");
    assert!(passes("justify:a column of a printed form"), "unless the text says why it may");
}

#[test]
fn every_kind_has_a_test() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    let mut tests = String::new();
    for entry in fs::read_dir(root.join("crates/scion-cli/tests")).expect("the test directory") {
        let path = entry.expect("a directory entry").path();
        if path.extension().is_some_and(|e| e == "rs") {
            let text = fs::read_to_string(&path).expect("a test file");
            // One that verifies nothing can name a kind and never see it reported.
            if text.contains("run_verify") {
                tests.push_str(&text);
            }
        }
    }

    let mut untested = Vec::new();
    for kind in ViolationKind::ALL {
        if let Some((_, where_instead)) = NOT_FROM_A_SCENE.iter().find(|(named, _)| named == kind) {
            assert!(!where_instead.is_empty(), "{kind} needs what covers it instead");
        } else if ![format!("\"{kind}\""), format!("ViolationKind::{kind:?}")].iter().any(|name| tests.contains(name)) {
            untested.push(kind.as_str());
        }
    }
    assert!(
        untested.is_empty(),
        "`scion verify` can report these and no test makes it: {untested:?}. Write a scene that \
         trips each one and a near miss that does not, or say in NOT_FROM_A_SCENE what covers it."
    );
}
