//! Value codecs for hot-reload snapshots.
//!
//! A signal's value is captured as text through a [`HotCodec`] chosen when the signal is created,
//! while its concrete type is still known. Scalars, `String`, and `Option` / `Vec` of them have
//! built-in codecs; any other type is preserved once it has a codec from [`register_codec`] (or,
//! with the `serde` feature, [`register_serde`]). Signals without a codec keep their build-time
//! value across a reload.

use std::any::{Any, TypeId};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

type EncodeFn = Rc<dyn Fn(&dyn Any) -> Option<String>>;
type DecodeFn = Rc<dyn Fn(&str) -> Option<Box<dyn Any>>>;

/// Encodes and decodes one value type for hot-reload snapshots.
#[derive(Clone)]
pub struct HotCodec {
    /// `std::any::type_name` of the value, recorded so a changed type is detected on restore.
    pub type_name: &'static str,
    encode: EncodeFn,
    decode: DecodeFn,
}

impl std::fmt::Debug for HotCodec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HotCodec").field("type_name", &self.type_name).finish()
    }
}

impl HotCodec {
    /// A codec for `T` from typed `encode` / `decode` functions.
    pub fn new<T: 'static>(
        encode: impl Fn(&T) -> String + 'static,
        decode: impl Fn(&str) -> Option<T> + 'static,
    ) -> Self {
        Self {
            type_name: std::any::type_name::<T>(),
            encode: Rc::new(move |any| any.downcast_ref::<T>().map(&encode)),
            decode: Rc::new(move |raw| decode(raw).map(|v| Box::new(v) as Box<dyn Any>)),
        }
    }

    /// Encodes `value`, or `None` when it is not this codec's type.
    #[must_use]
    pub fn encode(&self, value: &dyn Any) -> Option<String> {
        (self.encode)(value)
    }

    /// Decodes a value written by [`Self::encode`], or `None` when it no longer parses (a field
    /// was renamed, a variant removed).
    #[must_use]
    pub fn decode(&self, raw: &str) -> Option<Box<dyn Any>> {
        (self.decode)(raw)
    }
}

thread_local! {
    static CUSTOM: RefCell<HashMap<TypeId, HotCodec>> = RefCell::new(HashMap::new());
}

/// Registers a codec so signals of type `T` survive hot reloads. Call it before the signals are
/// created (at the top of the app builder).
pub fn register_codec<T: 'static>(
    encode: impl Fn(&T) -> String + 'static,
    decode: impl Fn(&str) -> Option<T> + 'static,
) {
    CUSTOM.with(|c| c.borrow_mut().insert(TypeId::of::<T>(), HotCodec::new(encode, decode)));
}

/// Registers a JSON codec for a `serde` type so its signals survive hot reloads. A value that no
/// longer deserializes (a renamed field, for one) falls back to the signal's initial value.
#[cfg(feature = "serde")]
pub fn register_serde<T>()
where
    T: serde::Serialize + serde::de::DeserializeOwned + 'static,
{
    register_codec::<T>(
        |value| serde_json::to_string(value).unwrap_or_default(),
        |raw| serde_json::from_str(raw).ok(),
    );
}

/// The codec for `T`: a registered one first, then the built-in scalar / `String` / `Option` /
/// `Vec` codecs. `None` when `T` has neither.
#[must_use]
pub fn codec_for<T: 'static>() -> Option<HotCodec> {
    let id = TypeId::of::<T>();
    if let Some(codec) = CUSTOM.with(|c| c.borrow().get(&id).cloned()) {
        return Some(codec);
    }
    builtin(id)
}

/// A type that has a text form for built-in codecs.
trait Scalar: Sized + 'static {
    fn put(&self) -> String;
    fn take(raw: &str) -> Option<Self>;
}

macro_rules! scalar {
    ($($t:ty),*) => {$(
        impl Scalar for $t {
            fn put(&self) -> String { self.to_string() }
            fn take(raw: &str) -> Option<Self> { raw.parse().ok() }
        }
    )*};
}
scalar!(bool, char, i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize, f32, f64, String);

impl<T: Scalar> Scalar for Option<T> {
    fn put(&self) -> String {
        self.as_ref().map_or_else(|| "-".to_string(), |v| format!("+{}", v.put()))
    }
    fn take(raw: &str) -> Option<Self> {
        match raw.as_bytes().first() {
            Some(b'-') if raw.len() == 1 => Some(None),
            Some(b'+') => T::take(&raw[1..]).map(Some),
            _ => None,
        }
    }
}

impl<T: Scalar> Scalar for Vec<T> {
    /// Each item as `<byte length>:<text>`, so items may contain any character.
    fn put(&self) -> String {
        self.iter().map(|v| { let s = v.put(); format!("{}:{s}", s.len()) }).collect()
    }
    fn take(mut raw: &str) -> Option<Self> {
        let mut out = Vec::new();
        while !raw.is_empty() {
            let (len, rest) = raw.split_once(':')?;
            let len: usize = len.parse().ok()?;
            let item = rest.get(..len)?;
            out.push(T::take(item)?);
            raw = &rest[len..];
        }
        Some(out)
    }
}

fn scalar_codec<T: Scalar>() -> HotCodec {
    HotCodec::new::<T>(T::put, T::take)
}

macro_rules! builtin_table {
    ($id:ident; $($t:ty),*) => {
        $(
            if $id == TypeId::of::<$t>() { return Some(scalar_codec::<$t>()); }
            if $id == TypeId::of::<Option<$t>>() { return Some(scalar_codec::<Option<$t>>()); }
            if $id == TypeId::of::<Vec<$t>>() { return Some(scalar_codec::<Vec<$t>>()); }
        )*
    };
}

fn builtin(id: TypeId) -> Option<HotCodec> {
    builtin_table!(id; bool, char, i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize, f32, f64, String);
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip<T: 'static + Clone + PartialEq + std::fmt::Debug>(value: T) {
        let codec = codec_for::<T>().expect("codec");
        let raw = codec.encode(&value).expect("encodes");
        let back = codec.decode(&raw).expect("decodes");
        assert_eq!(back.downcast_ref::<T>(), Some(&value), "{raw}");
    }

    #[test]
    fn builtin_types_round_trip() {
        round_trip(42i32);
        round_trip(-7i64);
        round_trip(3usize);
        round_trip(0.1f32);
        round_trip(1.0e-9f64);
        round_trip(true);
        round_trip('λ');
        round_trip(String::from("multi:line\nand 12:colons"));
        round_trip(Some(String::from("x")));
        round_trip(None::<u8>);
        round_trip(vec![String::from("a:b"), String::new(), String::from("ünï")]);
        round_trip(vec![1u64, 2, 3]);
    }

    #[test]
    fn unknown_types_have_no_codec_until_registered() {
        #[derive(Clone, Debug, PartialEq)]
        struct Point(i32, i32);
        assert!(codec_for::<Point>().is_none());
        register_codec::<Point>(|p| format!("{},{}", p.0, p.1), |raw| {
            let (a, b) = raw.split_once(',')?;
            Some(Point(a.parse().ok()?, b.parse().ok()?))
        });
        round_trip(Point(3, -4));
    }

    #[test]
    fn malformed_text_does_not_decode() {
        let codec = codec_for::<i32>().unwrap();
        assert!(codec.decode("twelve").is_none());
        assert!(codec_for::<Vec<String>>().unwrap().decode("9:short").is_none());
    }
}
