//! Where a line may end. One rule, for the layout, for whoever reckons with the width of a word before there is a
//! layout, and for the audits that look for a broken one.

/// Whether a line may end at `c`. Not at a space that was written to keep two parts together, as in "1h 30m".
#[must_use]
pub fn ends_a_line(c: char) -> bool {
    c.is_whitespace() && !matches!(c, '\u{A0}' | '\u{202F}' | '\u{2007}')
}

/// Whether `c` is of a script that is written without spaces, so that a line may end beside it: Thai, Lao, Burmese,
/// Khmer, Chinese, Japanese, and Korean, whose syllables may be parted too.
#[must_use]
pub fn needs_no_space(c: char) -> bool {
    matches!(c,
        '\u{0E00}'..='\u{0EFF}'
        | '\u{1000}'..='\u{109F}'
        | '\u{1100}'..='\u{11FF}'
        | '\u{1780}'..='\u{17FF}'
        | '\u{2E80}'..='\u{A4CF}'
        | '\u{AC00}'..='\u{D7FF}'
        | '\u{F900}'..='\u{FAFF}'
        | '\u{FF00}'..='\u{FFEF}'
        | '\u{20000}'..='\u{3FFFF}')
}

/// Whether a line can only break around `word`. Not so for an address, a compound, and the scripts that are written without
/// spaces.
#[must_use]
pub fn breaks_nowhere(word: &str) -> bool {
    word.chars().nth(1).is_some() && word.chars().all(|c| !needs_no_space(c) && !matches!(c, '-' | '/' | '@' | '_' | '\u{AD}'))
}

/// Whether `text` is an amount, a count or a time, and not a sentence with a number in it.
#[must_use]
pub fn is_value(text: &str) -> bool {
    let digits = text.chars().filter(char::is_ascii_digit).count();
    digits > 0 && digits >= text.chars().filter(|c| c.is_alphabetic()).count()
}

/// As many letters of such a script stay together. One would be enough for a line, and a text would stand in a column.
const TOGETHER: usize = 4;

/// The pieces of `text` that no line may end in: its words, and of a script without spaces a few letters at a time.
/// The widest of them is the least width the text can be given.
pub fn unbroken(text: &str) -> impl Iterator<Item = &str> {
    text.split(ends_a_line).flat_map(|word| {
        let mut rest = word;
        std::iter::from_fn(move || {
            let parts = needs_no_space(rest.chars().next()?);
            let end = rest.char_indices().find(|(_, c)| needs_no_space(*c) != parts).map_or(rest.len(), |(at, _)| at);
            let (piece, after) = rest.split_at(end);
            rest = after;
            let kept = if parts { piece.char_indices().nth(TOGETHER).map_or(piece.len(), |(at, _)| at) } else { piece.len() };
            Some(&piece[..kept])
        })
    })
}

/// Whether `text` can stand on more than one line at all.
#[must_use]
pub fn can_wrap(text: &str) -> bool {
    let text = text.trim();
    let mut letters = text.chars();
    text.contains(ends_a_line)
        || letters.next().is_some_and(|first| letters.any(needs_no_space) || (text.chars().count() > 1 && needs_no_space(first)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pieces(text: &str) -> Vec<&str> {
        unbroken(text).collect()
    }

    #[test]
    fn a_word_stays_whole_and_a_script_without_spaces_does_not() {
        assert_eq!(pieces("Six subscriptions, 1h\u{A0}30m"), ["Six", "subscriptions,", "1h\u{A0}30m"]);
        assert_eq!(pieces("通知とプライバシーの設定"), ["通知とプ"]);
        assert_eq!(pieces("การแจ้งเตือนและความเป็นส่วนตัว").len(), 1);
        assert_eq!(pieces("Face IDとパスコード"), ["Face", "ID", "とパスコ"]);
        // A long word of ours between two of theirs is as wide as it is.
        assert_eq!(pieces("新しいInternationalizationの設定"), ["新しい", "Internationalization", "の設定"]);
        assert!(pieces("  ").is_empty());
    }

    /// The rule was "from Thai on", and that has the euro and three dots in it.
    #[test]
    fn a_sign_is_not_a_letter_of_such_a_script() {
        assert!(!"€…–•→✓".chars().any(needs_no_space));
        assert_eq!(pieces("€1,234,567…"), ["€1,234,567…"]);
    }

    #[test]
    fn what_can_wrap() {
        for (text, wraps) in [("Notifications", false), ("Add to calendar", true), (" Save ", false), ("設定", true), ("設", false), ("ตั้งค่า", true), ("1h\u{A0}30m", false)] {
            assert_eq!(can_wrap(text), wraps, "{text}");
        }
    }
}
