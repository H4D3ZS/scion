//! The application's photographs: which one stands for which place, who took it, and how the platform is asked for it.
//!
//! Every picture was taken by somebody who gave it away, or lets it be used where their name is said. [`pictures`] has the
//! table, `assets/CREDITS.md` the same for a reader of the repository, and the application says it on a screen of its own and
//! under every picture of a gallery.
//!
//! On a phone or a Mac a picture is a file of the package that is named by a `file://` URL, because that is the way through
//! the image pipeline: it is decoded off the main thread, in the size it is shown in, and it fades in. Android and the web
//! open an asset by its name.

use scion::prelude::ImageSource;

use crate::data::{Journey, PlaceKind, PlaceRef};

mod pictures;

pub use pictures::PICTURES;

/// One photograph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Picture {
    /// The name of its file, without the ending.
    pub key: &'static str,
    /// What is on it, for somebody who does not see it.
    pub shows: &'static str,
    /// Who took it.
    pub author: &'static str,
    /// The terms it is given under.
    pub licence: &'static str,
    /// Where it came from.
    pub source: &'static str,
    /// A dark tone out of its lower part (`0xRRGGBBFF`). White is legible on it, and a caption on it belongs to the picture.
    pub dark: u32,
}

impl Picture {
    /// The picture as the platform loads it.
    #[must_use]
    pub fn source(&self) -> ImageSource {
        let name = format!("assets/pictures/{}.jpg", self.key);
        match packaged(&name) {
            Some(url) => ImageSource::Url(url),
            None => ImageSource::Asset(name),
        }
    }

    /// The line under it: who took it, and on what terms.
    #[must_use]
    pub fn credit(&self) -> String {
        format!("{}, {}", self.author, self.licence)
    }
}

/// Where the package keeps `name`, as a URL. On an iPhone that is beside the program, and in an app on a Mac one directory
/// further. `None` where assets are not files.
fn packaged(name: &str) -> Option<String> {
    if !cfg!(target_vendor = "apple") {
        return None;
    }
    let program = std::env::current_exe().ok()?;
    let beside = program.parent()?;
    let places = [beside.to_path_buf(), beside.parent()?.join("Resources")];
    let file = places.into_iter().map(|place| place.join(name)).find(|file| file.is_file())?;
    // The only characters of such a path that mean something in a URL.
    let path = file.to_str()?.replace('%', "%25").replace(' ', "%20").replace('#', "%23").replace('?', "%3F");
    Some(format!("file://{path}"))
}

/// The picture called `key`. One that is missing is the first one, and a test says so.
#[must_use]
pub fn picture(key: &str) -> &'static Picture {
    PICTURES.iter().find(|picture| picture.key == key).unwrap_or(&PICTURES[0])
}

/// The picture that stands for each country, in their order: the sight one thinks of.
const COUNTRIES: [&str; 12] = ["a01", "a10", "a19", "a25", "a34", "a39", "a43", "a54", "a57", "a61", "a67", "a70"];

/// The picture of a place.
#[must_use]
pub fn of_place(place: PlaceRef) -> &'static Picture {
    match place.kind {
        PlaceKind::Country => picture(COUNTRIES.get((place.id as usize).wrapping_sub(1)).copied().unwrap_or("c01")),
        PlaceKind::City => picture(&format!("c{:02}", place.id)),
        PlaceKind::Attraction => picture(&format!("a{:02}", place.id)),
    }
}

/// The cover of a journey: a picture of where it leads. The three the application comes with have one chosen for them.
#[must_use]
pub fn of_journey(journey: &Journey) -> &'static Picture {
    match (journey.id, journey.days.first()) {
        (1, _) => picture("a07"),
        (2, _) => picture("c04"),
        (3, _) => picture("c09"),
        (_, Some(day)) => of_place(PlaceRef::new(PlaceKind::City, day.city)),
        (_, None) => picture("c01"),
    }
}

/// The pictures of a city's gallery: the city, and then what there is to see in it.
#[must_use]
pub fn gallery(city: u32) -> Vec<PlaceRef> {
    let sights = (1..=3).map(|n| PlaceRef::new(PlaceKind::Attraction, (city - 1) * 3 + n));
    std::iter::once(PlaceRef::new(PlaceKind::City, city)).chain(sights).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{Day, generate};
    use scion::prelude::{Theme, contrast_ratio};

    fn file(picture: &Picture) -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("assets/pictures/{}.jpg", picture.key))
    }

    #[test]
    fn every_place_has_a_picture_of_its_own() {
        let atlas = generate(Day::new(2026, 12, 12));
        let mut keys = std::collections::HashSet::new();
        for (kind, count) in [(PlaceKind::City, atlas.cities.len()), (PlaceKind::Attraction, atlas.attractions.len())] {
            for id in 1..=count as u32 {
                let picture = of_place(PlaceRef::new(kind, id));
                assert!(picture.key.ends_with(&format!("{id:02}")), "{kind:?} {id} has no picture");
                assert!(keys.insert(picture.key), "{} stands for two places", picture.key);
            }
        }
        for country in &atlas.countries {
            let place = PlaceRef::new(PlaceKind::Country, country.id);
            let sight = of_place(place).key.trim_start_matches('a').parse::<usize>().expect("a sight");
            let city = atlas.attractions[sight - 1].city;
            assert_eq!(atlas.cities[city as usize - 1].country, country.id, "{} has a picture of another country", country.name);
        }
    }

    #[test]
    fn every_picture_says_whose_it_is_and_may_be_used() {
        let credits = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/CREDITS.md")).expect("the credits");
        for picture in PICTURES {
            assert!(file(picture).is_file(), "{} has no file", picture.key);
            assert!(!picture.author.is_empty() && !picture.shows.is_empty(), "{}", picture.key);
            let is_free = ["CC0", "Public domain", "CC BY 2.0", "CC BY 2.5", "CC BY 3.0", "CC BY 4.0"].contains(&picture.licence);
            assert!(is_free, "{}: {}", picture.key, picture.licence);
            assert!(picture.source.starts_with("https://commons.wikimedia.org/"), "{}", picture.source);
            assert!(credits.contains(picture.source), "{} is not in CREDITS.md", picture.key);
        }
        let files = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/pictures")).expect("the pictures");
        assert_eq!(files.count(), PICTURES.len(), "a file that nobody is thanked for");
    }

    #[test]
    fn words_are_legible_on_the_dark_of_every_picture() {
        for picture in PICTURES {
            let ratio = contrast_ratio(0xFFFF_FFFF, picture.dark);
            assert!(ratio >= 7.0, "{}: {ratio:.1}", picture.key);
        }
    }

    /// The veil lets the picture through, and nobody knows what of it lies behind a word: white at the worst. The audit of a screen
    /// does not see the picture, and the harness of these tests lays the veil over the page.
    #[test]
    fn words_are_legible_on_the_veil_of_every_picture_even_where_it_is_white() {
        for picture in PICTURES {
            let veil = crate::ui::veil(picture.dark);
            let ratio = contrast_ratio(crate::ui::ON_MEDIA, Theme::blend_over(veil, 0xFFFF_FFFF));
            assert!(ratio >= 4.5, "{}: {ratio:.2}", picture.key);
            assert!(veil & 0xFF < 0xFF, "{}: nothing of the picture is left behind the words", picture.key);
        }
    }

    #[test]
    fn the_pictures_are_small() {
        let sizes: Vec<u64> = PICTURES.iter().map(|picture| file(picture).metadata().map_or(0, |m| m.len())).collect();
        assert!(sizes.iter().all(|size| *size < 260_000), "one is {} bytes", sizes.iter().max().unwrap_or(&0));
        assert!(sizes.iter().sum::<u64>() < 13_000_000, "together {} bytes", sizes.iter().sum::<u64>());
    }
}
