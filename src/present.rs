//! Reading a member an answer may leave out, but never as `null`.
//!
//! serde reads an `Option<T>` as `None` for a missing member and for `null`
//! alike. The members read here (the eight flags, the AS's `type`, the
//! address's `company` and `abuse`) are the API's to leave out, and no wire
//! answer has them `null`: one that does is an answer this client cannot read,
//! as it was while the spec required them, so the call fails as a retried
//! `server_error` rather than reading the member as absent.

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
