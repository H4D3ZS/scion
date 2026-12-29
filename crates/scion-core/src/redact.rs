//! [`Redacted<T>`] — a transparent wrapper that masks its inner value in every `Debug`/`Display`
//! rendering (`"[REDACTED]"`) while preserving ordinary access and equality.
//!
//! The `scion mcp` `get_stores` tool and the `#[cfg(debug_assertions)]`
//! [`crate::StoreDebugSnapshot`] format `Store` state with `{:?}`. Wrapping a secret
//! (`Signal`-backed token, password, API key, …) in `Redacted<T>` guarantees it never leaks into
//! those debug surfaces — even in debug builds — because `Debug` is masked at the type level and
//! the derived `Debug` of any enclosing struct delegates to this masked impl. A snapshot also hides what is
//! only named like a secret, but a name can mislead it and this cannot.

use core::cmp::Ordering;
use core::fmt;
use core::hash::{Hash, Hasher};
use core::ops::Deref;

/// Placeholder rendered in place of a redacted value.
pub const REDACTION_PLACEHOLDER: &str = "[REDACTED]";

/// A value whose `Debug` and `Display` representations are masked as `"[REDACTED]"`.
///
/// Equality, ordering, hashing, and `Deref` all operate transparently on the inner `T`, so a
/// `Redacted<T>` behaves like `T` in logic while never printing its contents. Read the real value
/// explicitly via [`Redacted::expose`] or [`Redacted::into_inner`].
///
/// ```
/// use scion_core::Redacted;
/// let token = Redacted::new(String::from("super-secret-token"));
/// assert_eq!(format!("{token:?}"), "[REDACTED]");
/// assert_eq!(format!("{token}"), "[REDACTED]");
/// assert_eq!(token.expose(), "super-secret-token");
/// assert_eq!(token, Redacted::new(String::from("super-secret-token")));
/// ```
#[derive(Clone, Copy, Default)]
pub struct Redacted<T>(T);

impl<T> Redacted<T> {
    /// Wraps `value` so it renders as `"[REDACTED]"` in `Debug`/`Display`.
    #[inline]
    pub const fn new(value: T) -> Self {
        Self(value)
    }

    /// Borrows the real inner value (bypassing masking).
    #[inline]
    pub fn expose(&self) -> &T {
        &self.0
    }

    /// Mutably borrows the real inner value.
    #[inline]
    pub fn expose_mut(&mut self) -> &mut T {
        &mut self.0
    }

    /// Consumes the wrapper and returns the real inner value.
    #[inline]
    pub fn into_inner(self) -> T {
        self.0
    }
}

impl<T> fmt::Debug for Redacted<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(REDACTION_PLACEHOLDER)
    }
}

impl<T> fmt::Display for Redacted<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(REDACTION_PLACEHOLDER)
    }
}

impl<T> From<T> for Redacted<T> {
    #[inline]
    fn from(value: T) -> Self {
        Self(value)
    }
}

impl<T> Deref for Redacted<T> {
    type Target = T;
    #[inline]
    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T: PartialEq> PartialEq for Redacted<T> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl<T: Eq> Eq for Redacted<T> {}

impl<T: PartialOrd> PartialOrd for Redacted<T> {
    #[inline]
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        self.0.partial_cmp(&other.0)
    }
}

impl<T: Ord> Ord for Redacted<T> {
    #[inline]
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.cmp(&other.0)
    }
}

impl<T: Hash> Hash for Redacted<T> {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.hash(state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug)]
    struct Session {
        user: String,
        api_key: Redacted<String>,
    }

    #[test]
    fn masks_debug_and_display() {
        let r = Redacted::new(String::from("hunter2"));
        assert_eq!(format!("{r:?}"), "[REDACTED]");
        assert_eq!(format!("{r}"), "[REDACTED]");
    }

    #[test]
    fn derived_debug_of_enclosing_struct_masks_only_the_secret() {
        let s = Session {
            user: "ada".to_string(),
            api_key: Redacted::new("sk-live-abcdef".to_string()),
        };
        // Explicit reads keep both fields "used" (derived Debug alone does not satisfy dead-code).
        assert_eq!(s.user, "ada");
        assert_eq!(s.api_key.expose(), "sk-live-abcdef");
        let dbg = format!("{s:?}");
        assert!(dbg.contains("ada"), "non-secret field should still show: {dbg}");
        assert!(dbg.contains("[REDACTED]"), "secret must be masked: {dbg}");
        assert!(!dbg.contains("sk-live-abcdef"), "secret leaked: {dbg}");
    }

    #[test]
    fn preserves_access_and_equality() {
        let r = Redacted::new(42i32);
        assert_eq!(*r.expose(), 42);
        assert_eq!(*r, 42); // via Deref
        assert_eq!(r, Redacted::new(42));
        assert_ne!(r, Redacted::new(7));
        assert_eq!(r.into_inner(), 42);
    }
}
