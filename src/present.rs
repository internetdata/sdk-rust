//! Reading a member an answer may leave out, but never as `null`, and a member
//! that is an object, never as an array.
//!
//! serde reads an `Option<T>` as `None` for a missing member and for `null`
//! alike. An answer leaves a member out where the plan does not include it, and
//! never sends one as `null` but for IP Place's point, so `scripts/generate.sh`
//! points every other optional member of the generated models here: a `null` is
//! an answer this client cannot read, a retried `server_error`, rather than a
//! member read as absent.
//!
//! serde's derive also reads a struct from an array, field by field, so a detail
//! object served as `[]` came back with nothing in it, which is what a false
//! flag serves. The script points every member that is a model object here too.

use std::fmt;
use std::marker::PhantomData;

use serde::de::value::MapAccessDeserializer;
use serde::de::{MapAccess, Visitor};
use serde::{Deserialize, Deserializer};

/// A member that is there, read as a `T`; with `#[serde(default)]`, a missing
/// one is `None`.
pub(crate) fn not_null<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

/// A member that is a JSON object, read as a `T`.
pub(crate) fn object<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    // A compact format, rmp-serde's say, writes a struct as a list, so a model
    // a caller stored in one still reads back.
    if !deserializer.is_human_readable() {
        return T::deserialize(deserializer);
    }
    deserializer.deserialize_map(Object(PhantomData))
}

/// [`object`] for a member read as [`not_null`] reads one.
pub(crate) fn optional_object<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    object(deserializer).map(Some)
}

struct Object<T>(PhantomData<T>);

impl<'de, T: Deserialize<'de>> Visitor<'de> for Object<T> {
    type Value = T;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("an object")
    }

    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<T, A::Error> {
        T::deserialize(MapAccessDeserializer::new(map))
    }
}

#[cfg(test)]
mod tests {
    use serde::de::value::{Error, SeqDeserializer};
    use serde::de::{Deserializer, Visitor};

    use crate::models::Checksums;

    /// A format that writes a struct as the list of its values.
    struct Packed;

    impl<'de> Deserializer<'de> for Packed {
        type Error = Error;

        fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
            visitor.visit_seq(SeqDeserializer::new(["a", "b", "c", "d"].into_iter()))
        }

        fn is_human_readable(&self) -> bool {
            false
        }

        serde::forward_to_deserialize_any! {
            bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf
            option unit unit_struct newtype_struct seq tuple tuple_struct map struct enum
            identifier ignored_any
        }
    }

    #[test]
    fn a_member_stored_in_a_packed_format_reads_back() {
        let held: Checksums = super::object(Packed).expect("a struct written as a list");
        assert_eq!(held.sha512, "d");
    }
}
