use scion::prelude::*;
use scion::sdk::SdkError;
use scion::sdk::photos::{self, MediaFilter, PhotoPickerOptions, PickedMedia};

/// What came of the picker.
#[derive(Clone, Debug, PartialEq)]
pub enum Picked {
    /// Nothing was picked yet, or the user changed their mind.
    Nothing,
    /// The bytes of the picture.
    Photo(Vec<u8>),
    /// The user does not allow it.
    Denied,
    /// It did not work.
    Failed(String),
}

/// What the picker answered, as something to show.
#[must_use]
pub fn picked(answer: Result<Vec<PickedMedia>, SdkError>) -> Picked {
    match answer {
        Ok(media) => match media.first() {
            None => Picked::Nothing,
            Some(first) => std::fs::read(&first.path).map_or_else(|why| Picked::Failed(why.to_string()), Picked::Photo),
        },
        Err(SdkError::Denied(_)) => Picked::Denied,
        Err(SdkError::Cancelled) => Picked::Nothing,
        Err(why) => Picked::Failed(why.to_string()),
    }
}

/// The profile picture and a button that changes it.
pub fn photo_screen<'a>(cx: &'a mut UiContext<'_>, theme: Theme) -> NodeBuilder<'a> {
    let photo = cx.use_state(Picked::Nothing);
    // The picker answers on another thread: `post` brings the answer to the UI thread.
    let post = cx.ui_poster();
    cx.vstack(move |cx| {
        app_bar(cx, "Profile picture", theme);
        avatar(cx, "S", 120.0, theme).reactive(move |patch| patch.set_hidden(matches!(photo.get(), Picked::Photo(_))));
        cx.image(ImageSource::Bytes(Vec::new()))
            .a11y_label("Profile picture")
            .width(120.0)
            .height(120.0)
            .corner_radius(60.0)
            .reactive(move |patch| {
                let picked = photo.get();
                patch.set_hidden(!matches!(picked, Picked::Photo(_)));
                if let Picked::Photo(bytes) = picked {
                    patch.set_image(ImageSource::Bytes(bytes), ContentMode::Cover);
                }
            });
        cx.reactive_text(move || match photo.get() {
            Picked::Denied => "Photos are not allowed. You can change that in Settings.".to_string(),
            Picked::Failed(why) => format!("The photo could not be used: {why}"),
            _ => String::new(),
        })
        .test_id("note")
        .text_style(TextStyle::caption(theme));
        button(cx, "Choose a photo", ButtonVariant::Primary, theme).test_id("choose").on_tap(move || {
            let post = post.clone();
            photos::pick(
                PhotoPickerOptions { filter: MediaFilter::Images, ..PhotoPickerOptions::default() },
                Box::new(move |answer| {
                    let answer = picked(answer);
                    post(Box::new(move || photo.set(answer)));
                }),
            );
        });
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}
