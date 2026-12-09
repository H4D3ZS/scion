//! `NodePatch::set_image`: recycled cells swap image sources reactively.

use scion_core::*;

#[test]
fn reactive_image_source_emits_set_image_only_on_change() {
    let mut rt = Runtime::new();
    let photo = rt.create_signal(0usize);
    let id = rt.build(|cx| {
        cx.image(ImageSource::Url("https://cdn.example/0.jpg".into()))
            .reactive(move |patch| {
                patch.set_image(ImageSource::Url(format!("https://cdn.example/{}.jpg", photo.get())), ContentMode::Cover);
            })
            .id()
    });
    let _ = rt.flush_mutations();
    photo.set(7);
    let ops = rt.flush_mutations();
    assert!(ops.iter().any(|op| matches!(op,
        MutationOp::SetImage { id: i, source: ImageSource::Url(u), .. } if *i == id && u.ends_with("/7.jpg"))));
    photo.set(7);
    let ops = rt.flush_mutations();
    assert!(!ops.iter().any(|op| matches!(op, MutationOp::SetImage { .. })), "unchanged source re-emits nothing");
}
