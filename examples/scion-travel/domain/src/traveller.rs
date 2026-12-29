//! What is known about the traveller: what their badges are for, and which papers need renewing.

/// Something to have earned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Badge {
    /// Been to a few countries.
    Continental,
    /// Saved a few places.
    Collector,
    /// Keeps more than one list.
    Organised,
    /// Has a journey planned.
    Planner,
}

/// What the badges are given for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    /// Countries been to.
    pub visited: usize,
    /// Places saved.
    pub saved: usize,
    /// Lists made.
    pub lists: usize,
    /// Journeys planned.
    pub journeys: usize,
}

impl Badge {
    /// Every badge, in the order they are shown.
    pub const ALL: [Self; 4] = [Self::Continental, Self::Collector, Self::Organised, Self::Planner];

    /// Whether `tally` is enough for it.
    #[must_use]
    pub const fn is_earned(self, tally: Tally) -> bool {
        match self {
            Self::Continental => tally.visited >= 3,
            Self::Collector => tally.saved >= 5,
            Self::Organised => tally.lists >= 2,
            Self::Planner => tally.journeys >= 1,
        }
    }
}

/// How long before a document expires it is worth doing something about, in days.
const RENEW_WITHIN: i32 = 60;

/// Whether a document is any use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Validity {
    /// It has expired.
    Expired,
    /// It is good, and not for long.
    RenewSoon,
    /// It is good.
    Good,
}

impl Validity {
    /// Of a document with this many days left, negative once it has expired. It is good on its last
    /// day.
    #[must_use]
    pub const fn with_days_left(days: i32) -> Self {
        match days {
            ..=-1 => Self::Expired,
            0..RENEW_WITHIN => Self::RenewSoon,
            _ => Self::Good,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_badge_is_given_for_its_own_thing() {
        let earned = |tally: Tally| Badge::ALL.into_iter().filter(|b| b.is_earned(tally)).collect::<Vec<_>>();
        assert!(earned(Tally::default()).is_empty());
        // One short of every badge, and then exactly enough for one at a time.
        let short = Tally { visited: 2, saved: 4, lists: 1, journeys: 0 };
        assert!(earned(short).is_empty());
        assert_eq!(earned(Tally { visited: 3, ..short }), [Badge::Continental]);
        assert_eq!(earned(Tally { saved: 5, ..short }), [Badge::Collector]);
        assert_eq!(earned(Tally { lists: 2, ..short }), [Badge::Organised]);
        assert_eq!(earned(Tally { journeys: 1, ..short }), [Badge::Planner]);
    }

    #[test]
    fn a_document_is_good_until_its_last_day_and_worth_renewing_before_it() {
        assert_eq!(Validity::with_days_left(-1), Validity::Expired);
        assert_eq!(Validity::with_days_left(0), Validity::RenewSoon);
        assert_eq!(Validity::with_days_left(59), Validity::RenewSoon);
        assert_eq!(Validity::with_days_left(60), Validity::Good);
    }
}
