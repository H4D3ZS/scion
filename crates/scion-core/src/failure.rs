//! Why an operation has no result.

use std::fmt::Display;

/// Why an operation has no result. Together with `Ok` these are the six ways one can end, and
/// `Result<T, Failure>` keeps them apart: nothing passes without the value to show for it.
///
/// The one that is easy to get wrong is [`Self::Inconclusive`]. A payment that timed out is not a
/// payment that failed, and an app that offers to send it again may charge twice.
///
/// Anything that can be printed turns into a [`Self::Failed`], so `?` works on ordinary errors. That
/// is wrong for an error that means "no answer": pass it through [`Self::inconclusive`] first. Say
/// which of the others it was where that is known:
///
/// ```
/// use scion_core::Failure;
/// fn dial(has_sim: bool) -> Result<u32, Failure> {
///     if !has_sim {
///         return Err(Failure::Unsupported("This device makes no calls".into()));
///     }
///     let line: u32 = "7".parse::<u32>()?;
///     Ok(line)
/// }
/// assert_eq!(dial(true), Ok(7));
/// assert_eq!(dial(false).unwrap_err().message(), "This device makes no calls");
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// It was tried, and the answer was no.
    Failed(String),
    /// This device, system version or build cannot do it, however often it is asked.
    Unsupported(String),
    /// It was never started.
    NotExecuted(String),
    /// Something has to happen first: a permission, a sign-in, a connection.
    Blocked(String),
    /// It was started and nothing says how it ended. It may have taken effect.
    Inconclusive(String),
}

impl Failure {
    /// [`Self::Inconclusive`] from an error that says no answer came, which `?` alone would call
    /// [`Self::Failed`]: a deadline that passed, a callback that returned without a result.
    ///
    /// ```
    /// use scion_core::Failure;
    /// use std::sync::mpsc::Receiver;
    /// fn receipt(store: &Receiver<Result<String, String>>) -> Result<String, Failure> {
    ///     // The store hung up without a word. The purchase may have gone through.
    ///     let answer = store.try_recv().map_err(Failure::inconclusive)?;
    ///     // It answered, and the answer may be no.
    ///     Ok(answer?)
    /// }
    /// let (answer, store) = std::sync::mpsc::channel();
    /// answer.send(Err("card declined".to_owned())).unwrap();
    /// drop(answer);
    /// assert_eq!(receipt(&store), Err(Failure::Failed("card declined".into())));
    /// assert!(matches!(receipt(&store), Err(Failure::Inconclusive(_))));
    /// ```
    #[must_use]
    pub fn inconclusive(why: impl Display) -> Self {
        Self::Inconclusive(why.to_string())
    }

    /// The text it was made with.
    #[must_use]
    pub fn message(&self) -> &str {
        match self {
            Self::Failed(text)
            | Self::Unsupported(text)
            | Self::NotExecuted(text)
            | Self::Blocked(text)
            | Self::Inconclusive(text) => text,
        }
    }

    /// Whether it may be sent again without asking anyone. Only after a clear no: the same request
    /// after an [`Self::Inconclusive`] one could take effect twice, and the others end the same way.
    #[must_use]
    pub const fn may_retry(&self) -> bool {
        matches!(self, Self::Failed(_))
    }
}

// `Failure` itself is not `Display`, which is what lets this stand next to `impl From<T> for T`.
impl<E: Display> From<E> for Failure {
    fn from(error: E) -> Self {
        Self::Failed(error.to_string())
    }
}
