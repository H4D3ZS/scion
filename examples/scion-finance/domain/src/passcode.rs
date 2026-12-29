//! Who may open the app, and who may change what opens it.
//!
//! The decisions are here and nothing else is: the app fetches the passcode and writes
//! what was decided. The rule that was once missing is the first line of [`decide`]: whatever is being
//! asked for, a lock that is on is answered first.

/// How many digits a passcode has.
pub const DIGITS: usize = 4;

/// A complete passcode. It does not print itself.
#[derive(Clone, PartialEq, Eq)]
pub struct Passcode(String);

impl Passcode {
    /// The passcode in what was typed, or `None` until it is complete. Only what the entry boxes show
    /// is read, which is the first [`DIGITS`] digits.
    #[must_use]
    pub fn typed(text: &str) -> Option<Self> {
        let digits: String = text.chars().filter(char::is_ascii_digit).take(DIGITS).collect();
        (digits.len() == DIGITS).then_some(Self(digits))
    }

    /// The digits, for the store that keeps them.
    #[must_use]
    pub fn digits(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Passcode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Passcode(****)")
    }
}

/// What stands between a person and the ledger.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lock {
    /// Nothing.
    Off,
    /// This passcode.
    On(Passcode),
    /// A passcode that cannot be read. It is as shut as any other lock: not being able to check an
    /// answer is not a reason to accept one.
    Unreadable,
}

/// Why it was not done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The passcode given is not the one in force.
    Wrong,
    /// A new passcode has too few digits.
    TooShort,
    /// The passcode in force could not be read, so nothing can be proved.
    Unreadable,
    /// The new passcode could not be kept.
    NotKept,
}

impl Refusal {
    /// What to say about it.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::Wrong => "That is not your current passcode",
            Self::TooShort => "A passcode needs four digits",
            Self::Unreadable => "This phone could not read your passcode",
            Self::NotKept => "This phone could not keep the passcode",
        }
    }
}

/// What someone on a passcode screen is asking for.
#[derive(Clone, Debug)]
pub struct Request {
    /// What they gave as the passcode in force.
    pub current: String,
    /// Whether the app should ask for one from now on.
    pub lock: bool,
    /// The passcode it should ask for.
    pub fresh: String,
}

/// What is to be done about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// Stop asking.
    TurnOff,
    /// Ask for this one.
    Set(Passcode),
}

/// Whether `entered` opens `lock`.
///
/// # Errors
///
/// [`Refusal::Wrong`] or [`Refusal::Unreadable`].
pub fn check(lock: &Lock, entered: &str) -> Result<(), Refusal> {
    match lock {
        Lock::Off => Ok(()),
        Lock::On(held) if Passcode::typed(entered).as_ref() == Some(held) => Ok(()),
        Lock::On(_) => Err(Refusal::Wrong),
        Lock::Unreadable => Err(Refusal::Unreadable),
    }
}

/// What `request` comes to when `lock` is in force.
///
/// # Errors
///
/// What [`check`] says, for turning the lock off as much as for changing it, and
/// [`Refusal::TooShort`].
pub fn decide(lock: &Lock, request: &Request) -> Result<Change, Refusal> {
    check(lock, &request.current)?;
    if !request.lock {
        return Ok(Change::TurnOff);
    }
    Passcode::typed(&request.fresh).map(Change::Set).ok_or(Refusal::TooShort)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(digits: &str) -> Lock {
        Lock::On(Passcode::typed(digits).expect("four digits"))
    }

    fn ask(current: &str, lock: bool, fresh: &str) -> Request {
        Request { current: current.into(), lock, fresh: fresh.into() }
    }

    #[test]
    fn a_lock_opens_to_its_own_passcode_and_to_nothing_else() {
        assert_eq!(check(&on("1234"), "1234"), Ok(()));
        for wrong in ["", "123", "4321", "0000", "abcd"] {
            assert_eq!(check(&on("1234"), wrong), Err(Refusal::Wrong), "`{wrong}` opened it");
        }
        assert_eq!(check(&Lock::Off, ""), Ok(()));
    }

    #[test]
    fn turning_it_off_and_changing_it_both_need_the_passcode_in_force() {
        for request in [ask("", false, ""), ask("9999", false, ""), ask("", true, "5678"), ask("9999", true, "5678")] {
            assert_eq!(decide(&on("1234"), &request), Err(Refusal::Wrong), "{request:?}");
        }
        assert_eq!(decide(&on("1234"), &ask("1234", false, "")), Ok(Change::TurnOff));
        let fresh = Passcode::typed("5678").unwrap();
        assert_eq!(decide(&on("1234"), &ask("1234", true, "5678")), Ok(Change::Set(fresh.clone())));
        assert_eq!(decide(&Lock::Off, &ask("", true, "5678")), Ok(Change::Set(fresh)), "nothing to prove yet");
    }

    #[test]
    fn a_passcode_that_cannot_be_read_is_not_an_open_door() {
        for entered in ["", "1234"] {
            assert_eq!(check(&Lock::Unreadable, entered), Err(Refusal::Unreadable));
            assert_eq!(decide(&Lock::Unreadable, &ask(entered, false, "")), Err(Refusal::Unreadable));
        }
    }

    #[test]
    fn a_new_passcode_is_four_digits() {
        for short in ["", "123", "12a", "abcd"] {
            assert_eq!(decide(&Lock::Off, &ask("", true, short)), Err(Refusal::TooShort), "`{short}`");
        }
        assert_eq!(Passcode::typed("12345"), Passcode::typed("1234"), "the boxes show four");
    }

    #[test]
    fn a_passcode_does_not_print_itself() {
        assert!(!format!("{:?}", on("1234")).contains("1234"));
    }
}
