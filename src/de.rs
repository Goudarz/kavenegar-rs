//! Forgiving deserializers for the API's loosely typed fields.
//!
//! Kavenegar is inconsistent about JSON types: the same counter arrives as
//! `120` on one endpoint and `"120"` on another, and optional text fields come
//! back as `null` rather than being left out. Strict serde types would turn
//! each of those into a decode failure that throws away an otherwise good
//! response, so the models route those fields through these helpers.

use std::fmt;

use serde::de::{self, Deserializer, Visitor};

/// Serde also accepts positional arrays for structs. Restrict wire records
/// to named objects, including nested records in a list.
pub(crate) struct Object<T>(pub T);

impl<'de, T: serde::Deserialize<'de>> serde::Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Map<T>(std::marker::PhantomData<T>);

        impl<'de, T: serde::Deserialize<'de>> Visitor<'de> for Map<T> {
            type Value = Object<T>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a response object")
            }

            fn visit_map<A: de::MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                T::deserialize(de::value::MapAccessDeserializer::new(map)).map(Object)
            }
        }

        d.deserialize_map(Map(std::marker::PhantomData))
    }
}

/// A short JSON object can expand into a large model with many empty fields.
/// Limit item counts during decoding, before the Vec can grow without bound.
#[cfg(any(
    feature = "sms",
    feature = "verify",
    feature = "call",
    feature = "customers",
    feature = "line",
    feature = "media"
))]
pub(crate) struct BoundedList<T>(pub Vec<T>);

#[cfg(any(
    feature = "sms",
    feature = "verify",
    feature = "call",
    feature = "customers",
    feature = "line",
    feature = "media"
))]
impl<'de, T: serde::Deserialize<'de>> serde::Deserialize<'de> for BoundedList<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct List<T>(std::marker::PhantomData<T>);

        impl<'de, T: serde::Deserialize<'de>> Visitor<'de> for List<T> {
            type Value = BoundedList<T>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a list of records")
            }

            fn visit_seq<A: de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut records = Vec::new();
                while let Some(record) = seq.next_element::<T>()? {
                    if records.len() == crate::client::MAX_RESPONSE_ITEMS {
                        return Err(de::Error::custom("response record limit exceeded"));
                    }
                    records.push(record);
                }
                Ok(BoundedList(records))
            }
        }

        d.deserialize_seq(List(std::marker::PhantomData))
    }
}

/// Require a real integer (possibly quoted) for balances and identifiers.
/// A missing balance must never be reported as zero.
#[cfg(any(
    feature = "account",
    feature = "customers",
    feature = "verify",
    feature = "utils"
))]
pub(crate) fn required_i64<'de, D: Deserializer<'de>>(d: D) -> Result<i64, D::Error> {
    optional_i64(d)?.ok_or_else(|| de::Error::custom("expected an integer"))
}

/// Accepts an integer sent as a number, a numeric string, or `null`.
///
/// `null` and an empty string read as `0`. Anything else that is not an
/// integer — a fraction, a word — is a decode error rather than a silent `0`.
pub(crate) fn lenient_i64<'de, D: Deserializer<'de>>(d: D) -> Result<i64, D::Error> {
    Ok(optional_i64(d)?.unwrap_or_default())
}

/// Keep absent values distinct from an explicitly supplied zero.
pub(crate) fn optional_i64<'de, D: Deserializer<'de>>(d: D) -> Result<Option<i64>, D::Error> {
    struct V;

    impl Visitor<'_> for V {
        type Value = Option<i64>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("an integer, a numeric string, or null")
        }

        fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
            Ok(Some(v))
        }

        fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
            i64::try_from(v)
                .map(Some)
                .map_err(|_| E::custom("integer does not fit in 64 bits"))
        }

        fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
            let v = v.trim();
            if v.is_empty() {
                return Ok(None);
            }
            v.parse()
                .map(Some)
                .map_err(|_| E::invalid_value(de::Unexpected::Str(v), &self))
        }

        fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
    }

    d.deserialize_any(V)
}

/// Accepts a string, `null` (read as empty), or a bare number or boolean
/// (read as its JSON text).
#[cfg(any(
    feature = "sms",
    feature = "verify",
    feature = "call",
    feature = "account",
    feature = "customers",
    feature = "line",
    feature = "media",
    feature = "utils"
))]
pub(crate) fn lenient_string<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(lenient_opt_string(d)?.unwrap_or_default())
}

/// Like [`lenient_string`], but keeps `null` distinct from an empty string.
#[cfg(any(
    feature = "sms",
    feature = "verify",
    feature = "call",
    feature = "account",
    feature = "customers",
    feature = "line",
    feature = "media",
    feature = "utils"
))]
pub(crate) fn lenient_opt_string<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<String>, D::Error> {
    struct V;

    impl Visitor<'_> for V {
        type Value = Option<String>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a string, a number, a boolean, or null")
        }

        fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
            Ok(Some(v.to_owned()))
        }

        fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
            Ok(Some(v))
        }

        fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
            Ok(Some(v.to_string()))
        }

        fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
            Ok(Some(v.to_string()))
        }

        fn visit_f64<E: de::Error>(self, v: f64) -> Result<Self::Value, E> {
            Ok(Some(v.to_string()))
        }

        fn visit_bool<E: de::Error>(self, v: bool) -> Result<Self::Value, E> {
            Ok(Some(v.to_string()))
        }

        fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
    }

    d.deserialize_any(V)
}

/// Accepts `true`/`false`, `1`/`0`, their string forms, or `null` (false).
#[cfg(feature = "media")]
pub(crate) fn lenient_bool<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    struct V;

    impl Visitor<'_> for V {
        type Value = bool;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a boolean, 0 or 1, their string forms, or null")
        }

        fn visit_bool<E: de::Error>(self, v: bool) -> Result<bool, E> {
            Ok(v)
        }

        fn visit_i64<E: de::Error>(self, v: i64) -> Result<bool, E> {
            match v {
                0 => Ok(false),
                1 => Ok(true),
                _ => Err(E::custom("expected 0 or 1")),
            }
        }

        fn visit_u64<E: de::Error>(self, v: u64) -> Result<bool, E> {
            match v {
                0 => Ok(false),
                1 => Ok(true),
                _ => Err(E::custom("expected 0 or 1")),
            }
        }

        fn visit_str<E: de::Error>(self, v: &str) -> Result<bool, E> {
            let v = v.trim();
            if v.eq_ignore_ascii_case("true") || v == "1" {
                Ok(true)
            } else if v.eq_ignore_ascii_case("false") || v == "0" || v.is_empty() {
                Ok(false)
            } else {
                Err(E::invalid_value(de::Unexpected::Str(v), &self))
            }
        }

        fn visit_unit<E: de::Error>(self) -> Result<bool, E> {
            Ok(false)
        }

        fn visit_none<E: de::Error>(self) -> Result<bool, E> {
            Ok(false)
        }
    }

    d.deserialize_any(V)
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;

    #[derive(Deserialize)]
    struct Int(#[serde(deserialize_with = "lenient_i64")] i64);

    #[test]
    fn integers_arrive_as_numbers_strings_or_null() {
        let read = |json: &str| serde_json::from_str::<Int>(json).map(|v| v.0);
        assert_eq!(read("120").unwrap(), 120);
        assert_eq!(read(r#""120""#).unwrap(), 120);
        assert_eq!(read(r#"" 7 ""#).unwrap(), 7);
        assert_eq!(read("null").unwrap(), 0);
        assert_eq!(read(r#""""#).unwrap(), 0);
        assert!(read(r#""abc""#).is_err());
        assert!(read("1.5").is_err());
    }

    #[cfg(feature = "sms")]
    #[test]
    fn strings_tolerate_null_and_numbers() {
        #[derive(Deserialize)]
        struct S(#[serde(deserialize_with = "lenient_string")] String);
        let read = |json: &str| serde_json::from_str::<S>(json).map(|v| v.0).unwrap();
        assert_eq!(read(r#""x""#), "x");
        assert_eq!(read("null"), "");
        assert_eq!(read("450"), "450");
    }
}
