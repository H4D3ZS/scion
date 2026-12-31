//! What the traveller keeps: places, and the lists they put them in.

use crate::data::{PlaceKind, PlaceRef, TravelList};

/// How long a list's name may be, in characters.
pub const LONGEST_LIST_NAME: usize = 40;

/// The kinds of place, in the order the Saved screen groups them.
pub const GROUPS: [PlaceKind; 3] = [PlaceKind::Country, PlaceKind::City, PlaceKind::Attraction];

/// What is saved, grouped by kind in the order of [`GROUPS`], each in the order it was saved. A kind
/// with nothing in it is left out.
#[must_use]
pub fn grouped(saved: &[PlaceRef]) -> Vec<(PlaceKind, Vec<PlaceRef>)> {
    GROUPS
        .into_iter()
        .map(|kind| (kind, saved.iter().filter(|p| p.kind == kind).copied().collect::<Vec<_>>()))
        .filter(|(_, places)| !places.is_empty())
        .collect()
}

/// Saves `place`, or unsaves it if it was saved. Returns whether it is saved afterwards.
pub fn toggle(saved: &mut Vec<PlaceRef>, place: PlaceRef) -> bool {
    let kept = saved.contains(&place);
    if kept {
        saved.retain(|p| *p != place);
    } else {
        saved.push(place);
    }
    !kept
}

/// Puts `place` at the end of `list`, unless it is in it. Returns whether it went in.
pub fn file(list: &mut TravelList, place: PlaceRef) -> bool {
    let fresh = !list.places.contains(&place);
    if fresh {
        list.places.push(place);
    }
    fresh
}

/// Puts `place` back at `at`, where it was taken from by mistake.
pub fn put_back(list: &mut TravelList, place: PlaceRef, at: usize) {
    if !list.places.contains(&place) {
        list.places.insert(at.min(list.places.len()), place);
    }
}

/// Moves the place at `from` by one, up for a negative `delta` and down for a positive one. A move
/// off either end does nothing.
pub fn shift(list: &mut TravelList, from: usize, delta: i32) {
    let to = from.checked_add_signed(delta.signum() as isize);
    if let Some(to) = to.filter(|to| from.max(*to) < list.places.len()) {
        list.places.swap(from, to);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAGOS: PlaceRef = PlaceRef::new(PlaceKind::City, 3);
    const CUSCO: PlaceRef = PlaceRef::new(PlaceKind::City, 9);
    const JAPAN: PlaceRef = PlaceRef::new(PlaceKind::Country, 2);
    /// The same number as Lagos, and another kind of place.
    const TOWER: PlaceRef = PlaceRef::new(PlaceKind::Attraction, 3);

    fn list(places: &[PlaceRef]) -> TravelList {
        TravelList { id: 1, name: "Winter".into(), places: places.to_vec() }
    }

    #[test]
    fn saving_is_a_toggle_and_a_place_is_its_kind_as_well_as_its_number() {
        let mut saved = vec![LAGOS];
        assert!(toggle(&mut saved, TOWER));
        assert_eq!(saved, [LAGOS, TOWER]);
        assert!(!toggle(&mut saved, LAGOS));
        assert_eq!(saved, [TOWER], "it took the wrong one");
        assert!(toggle(&mut saved, LAGOS));
        assert_eq!(saved, [TOWER, LAGOS], "saved again goes to the end");
    }

    #[test]
    fn what_is_put_back_is_where_it_was() {
        let whole = list(&[LAGOS, CUSCO, JAPAN]);
        for at in 0..3 {
            let mut now = whole.clone();
            let gone = now.places.remove(at);
            put_back(&mut now, gone, at);
            put_back(&mut now, gone, 0);
            assert_eq!(now, whole);
        }
        let mut empty = list(&[]);
        put_back(&mut empty, JAPAN, 2);
        assert_eq!(empty.places, [JAPAN], "the others have gone since");
    }

    #[test]
    fn what_is_saved_is_grouped_in_a_fixed_order() {
        assert_eq!(
            grouped(&[CUSCO, TOWER, LAGOS, JAPAN]),
            [
                (PlaceKind::Country, vec![JAPAN]),
                (PlaceKind::City, vec![CUSCO, LAGOS]),
                (PlaceKind::Attraction, vec![TOWER]),
            ]
        );
        assert_eq!(grouped(&[TOWER]).len(), 1, "an empty group has no heading");
        assert!(grouped(&[]).is_empty());
    }

    #[test]
    fn a_place_goes_into_a_list_once() {
        let mut winter = list(&[LAGOS]);
        assert!(file(&mut winter, CUSCO));
        assert!(!file(&mut winter, LAGOS), "it was already in it");
        assert_eq!(winter.places, [LAGOS, CUSCO]);
    }

    #[test]
    fn a_place_moves_by_one_and_not_off_the_end() {
        let mut winter = list(&[LAGOS, CUSCO, JAPAN]);
        shift(&mut winter, 0, 1);
        assert_eq!(winter.places, [CUSCO, LAGOS, JAPAN]);
        shift(&mut winter, 2, -1);
        assert_eq!(winter.places, [CUSCO, JAPAN, LAGOS]);
        for (from, delta) in [(0, -1), (2, 1), (9, -1), (9, 1), (1, 0)] {
            shift(&mut winter, from, delta);
            assert_eq!(winter.places, [CUSCO, JAPAN, LAGOS], "moving {from} by {delta}");
        }
    }
}
