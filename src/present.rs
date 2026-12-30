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
