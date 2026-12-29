//! What a picker's answer means. Nothing chosen and nothing left of what was chosen are two answers.

use scion_android::picks::{Picked, read};

const PHOTO: usize = 3;
const DOCUMENT: usize = 5;

#[test]
fn an_empty_answer_is_a_cancel() {
    assert_eq!(read("", PHOTO), Ok(Picked { items: Vec::new(), lost: Vec::new() }));
}

#[test]
fn records_are_the_items() {
    let picked = read("/c/a.jpg\timage/jpeg\t0\n/c/b.mp4\tvideo/mp4\t1\n", PHOTO).unwrap();
    assert_eq!(picked.items, [["/c/a.jpg", "image/jpeg", "0"], ["/c/b.mp4", "video/mp4", "1"]]);
    assert!(picked.lost.is_empty());
    // A document without a local copy and without a type has empty fields, and is a document.
    let picked = read("a.pdf\tcontent://x\t\t\t0\n", DOCUMENT).unwrap();
    assert_eq!(picked.items, [["a.pdf", "content://x", "", "", "0"]]);
}

#[test]
fn an_item_that_could_not_be_had_is_not_a_cancel() {
    assert_eq!(read("\tjava.io.IOException: no space left\n", PHOTO), Err("java.io.IOException: no space left".to_owned()));
    let both = read("\tno space left\n\tno such file\n", PHOTO).unwrap_err();
    assert!(both.contains("no space left") && both.contains("no such file"), "{both}");
}

#[test]
fn what_is_left_arrives_and_what_is_not_is_named() {
    let picked = read("/c/a.jpg\timage/jpeg\t0\n\tno such file\n", PHOTO).unwrap();
    assert_eq!(picked.items.len(), 1);
    assert_eq!(picked.lost, ["no such file"]);
}

#[test]
fn a_record_that_is_cut_short_is_not_a_cancel() {
    assert!(read("/c/a.jpg\timage/jpeg\n", PHOTO).is_err());
}
