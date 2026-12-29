//! Reads the JSON of the native half into the types the generated clients promise.

use serde_json::Value;

use crate::{NativeFailure, Outcome, base64};

/// A type a catalog signature can name.
pub trait Wire: Sized {
    /// The value, or `None` when it is something else.
    fn read(value: &Value) -> Option<Self>;
}

impl Wire for String {
    fn read(value: &Value) -> Option<Self> {
        value.as_str().map(str::to_owned)
    }
}

impl Wire for bool {
    fn read(value: &Value) -> Option<Self> {
        value.as_bool()
    }
}

impl Wire for i64 {
    fn read(value: &Value) -> Option<Self> {
        value.as_i64()
    }
}

impl Wire for f64 {
    fn read(value: &Value) -> Option<Self> {
        value.as_f64()
    }
}

impl Wire for Value {
    fn read(value: &Value) -> Option<Self> {
        Some(value.clone())
    }
}

/// Base64 on the wire.
impl Wire for Vec<u8> {
    fn read(value: &Value) -> Option<Self> {
        base64::decode(value.as_str()?)
    }
}

impl<T: Wire> Wire for Option<T> {
    fn read(value: &Value) -> Option<Self> {
        if value.is_null() { Some(None) } else { T::read(value).map(Some) }
    }
}

/// One field of a reply or an event. An absent one reads like `null`, so an optional field can be left out.
///
/// # Errors
/// [`Outcome::Inconclusive`]: the native half did its work, and what it said about it cannot be read.
pub fn field<T: Wire>(reply: &Value, name: &str) -> Result<T, NativeFailure> {
    T::read(&reply[name]).ok_or_else(|| unreadable(reply, name))
}

/// A field that holds a list.
///
/// # Errors
/// As [`field`], also when one item does not fit.
pub fn list<T: Wire>(reply: &Value, name: &str) -> Result<Vec<T>, NativeFailure> {
    let items = reply[name].as_array().ok_or_else(|| unreadable(reply, name))?;
    items.iter().map(|item| T::read(item).ok_or_else(|| unreadable(reply, name))).collect()
}

/// The reply of a method that returns nothing.
///
/// # Errors
/// Never. It has the shape of the other readers.
pub fn nothing(_: Value) -> Result<(), NativeFailure> {
    Ok(())
}

/// Names the field and its type, and not its value: a reply can hold a token.
fn unreadable(reply: &Value, name: &str) -> NativeFailure {
    let found = match &reply[name] {
        Value::Null => "nothing",
        Value::Bool(_) => "a bool",
        Value::Number(_) => "a number",
        Value::String(_) => "a text",
        Value::Array(_) => "a list",
        Value::Object(_) => "an object",
    };
    NativeFailure::new(Outcome::Inconclusive, "unreadable_reply", format!("`{name}` holds {found}, which is not what the contract says"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn fields_have_their_types_and_optional_ones_may_be_absent() {
        let reply = json!({ "text": "t", "int": 7, "float": 0.5, "whole": 1, "yes": true, "bytes": "AQI=", "none": null, "texts": ["a", "b"] });
        assert_eq!(field::<String>(&reply, "text").unwrap(), "t");
        assert_eq!(field::<i64>(&reply, "int").unwrap(), 7);
        assert_eq!(field::<f64>(&reply, "float").unwrap(), 0.5);
        assert_eq!(field::<f64>(&reply, "whole").unwrap(), 1.0, "JSON has one kind of number");
        assert!(field::<bool>(&reply, "yes").unwrap());
        assert_eq!(field::<Vec<u8>>(&reply, "bytes").unwrap(), [1, 2]);
        assert_eq!(field::<Option<String>>(&reply, "none").unwrap(), None);
        assert_eq!(field::<Option<String>>(&reply, "absent").unwrap(), None);
        assert_eq!(field::<Option<String>>(&reply, "text").unwrap().as_deref(), Some("t"));
        assert_eq!(list::<String>(&reply, "texts").unwrap(), ["a", "b"]);
    }

    #[test]
    fn what_does_not_fit_is_inconclusive_and_its_value_is_not_repeated() {
        let reply = json!({ "token": "s3cret", "mixed": [1, "s3cret"] });
        for failure in [
            field::<i64>(&reply, "token").unwrap_err(),
            field::<Option<bool>>(&reply, "token").unwrap_err(),
            field::<String>(&reply, "absent").unwrap_err(),
            list::<i64>(&reply, "mixed").unwrap_err(),
            list::<i64>(&reply, "token").unwrap_err(),
        ] {
            assert_eq!(failure.outcome, Outcome::Inconclusive);
            assert!(!failure.text().contains("s3cret"), "{}", failure.text());
        }
    }
}
