/// A question with three options.
pub struct Question {
    /// What is asked.
    pub text: &'static str,
    /// The options in the order they are shown.
    pub options: [&'static str; 3],
    /// Place of the right option, from 0.
    pub right: usize,
}

/// The questions in order.
pub const QUESTIONS: [Question; 3] = [
    Question { text: "Which planet is closest to the sun?", options: ["Venus", "Mercury", "Mars"], right: 1 },
    Question { text: "How many strings does a violin have?", options: ["Four", "Five", "Six"], right: 0 },
    Question { text: "Which sea has no coast?", options: ["Black Sea", "Coral Sea", "Sargasso Sea"], right: 2 },
];

/// One round of the quiz and the best result so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Quiz {
    current: usize,
    right: usize,
    best: usize,
}

impl Quiz {
    /// The question to answer now, or `None` after the last one.
    pub fn question(&self) -> Option<&'static Question> {
        QUESTIONS.get(self.current)
    }

    /// Answers the current question and moves on.
    pub fn answer(&mut self, option: usize) {
        let Some(question) = self.question() else { return };
        if question.right == option {
            self.right += 1;
        }
        self.current += 1;
        if self.current == QUESTIONS.len() {
            self.best = self.best.max(self.percent());
        }
    }

    /// Share of right answers.
    pub fn percent(&self) -> usize {
        self.right / QUESTIONS.len() * 100
    }

    /// Whether all questions are answered.
    pub fn finished(&self) -> bool {
        self.question().is_none()
    }

    /// Which question it is.
    pub fn progress(&self) -> String {
        format!("Question {} of {}", self.current + 1, QUESTIONS.len())
    }

    /// The result of this round.
    pub fn result(&self) -> String {
        format!("You got {} of {} right ({}%)", self.right, QUESTIONS.len(), self.percent())
    }

    /// Starts a new round. The best result stays.
    pub fn restart(&mut self) {
        *self = Self { best: self.best, ..Self::default() };
    }

    /// The best result so far, in percent.
    pub fn best(&self) -> usize {
        self.best
    }
}
