//! Reading a member an answer may leave out, but never as `null`.
//!
//! serde reads an `Option<T>` as `None` for a missing member and for `null`
//! alike. An answer leaves a member out where the plan does not include it, and
//! never sends one as `null` but for IP Place's point, so `scripts/generate.sh`
//! points every other optional member of the generated models here: a `null` is
//! an answer this client cannot read, a retried `server_error`, rather than a
//! member read as absent.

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
