use scion::prelude::Signal;
use std::cmp::Reverse;

/// The teams by name.
pub const TEAMS: [&str; 3] = ["Harbour", "Mill", "Quarry"];

/// Home and away team of each match.
pub const MATCHES: [(usize, usize); 3] = [(0, 1), (1, 2), (2, 0)];

/// The text of the two inputs of each match.
pub type Scores = [[Signal<String>; 2]; 3];

/// A score as typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Goals {
    /// Nothing typed yet.
    Missing,
    /// Not a whole number.
    Wrong,
    /// A number of goals.
    Is(i64),
}

/// Reads one input.
pub fn goals(text: &str) -> Goals {
    match text.trim() {
        "" => Goals::Missing,
        text => text.parse::<u32>().map_or(Goals::Wrong, |n| Goals::Is(n.into())),
    }
}

#[derive(Clone, Copy, Default)]
struct Standing {
    points: i64,
    scored: i64,
    against: i64,
}

impl Standing {
    fn play(&mut self, scored: i64, against: i64) {
        self.scored += scored;
        self.against += against;
        self.points += match scored.cmp(&against) {
            std::cmp::Ordering::Greater => 3,
            std::cmp::Ordering::Equal => 1,
            std::cmp::Ordering::Less => 0,
        };
    }

    const fn difference(self) -> i64 {
        self.scored - self.against
    }
}

/// The lines of the table, best team first.
pub fn table(scores: [[Goals; 2]; 3]) -> Vec<String> {
    let mut standings = [Standing::default(); 3];
    for ((home, away), score) in MATCHES.into_iter().zip(scores) {
        let score = score.map(|g| if g == Goals::Missing { Goals::Is(0) } else { g });
        if let [Goals::Is(h), Goals::Is(a)] = score {
            standings[home].play(h, a);
            standings[away].play(a, h);
        }
    }
    let mut teams: Vec<_> = TEAMS.into_iter().zip(standings).collect();
    teams.sort_by_key(|(name, s)| (Reverse((s.points, s.difference(), s.scored)), *name));
    let line = |(i, (name, s)): (usize, (&str, Standing))| {
        let difference = if s.difference() == 0 { "0".to_string() } else { format!("{:+}", s.difference()) };
        format!("{}. {name}, {} pts, {difference}", i + 1, s.points)
    };
    teams.into_iter().enumerate().map(line).collect()
}
