use std::ops::Deref;

use serde::Deserialize;

use crate::error::{CappedAnswer, Error};
use crate::models::LookupResponse;

/// What a lookup answers.
///
/// An `Option` member is one your plan does not include. It never means "we
/// could not check", so `None` and `Some(false)` are genuinely different answers:
/// `None` is "not in this answer", `Some(false)` is "checked, and no". This is
/// the single most important semantic in the library, and it is why every
/// member an answer can leave out is an `Option`, the paid ones inside a shared
/// object too (`location.city`, `asn.type`).
///
/// That holds for the eight flags `is_bot`, `is_carrier`, `is_satellite`,
/// `is_ssh`, `is_smtp`, `is_web`, `is_dns_resolver` and `is_bittorrent`, for the
/// AS's `type`, and for the address's `company` and `abuse`: each is `None` when
/// the answer leaves it out, which the basics a free key gets do.
/// One that is served is read as served, and one that is `null`, no object or
/// missing its own `name` and `domain` (the company) or `email` (the contact)
/// fails the call.
///
/// A detail object that is present but empty means the flag above it is false.
/// A populated one always carries every one of its keys, empty values included.
///
/// An answer that carries a true `cap_reached` (none does today) is never handed
/// back as a `Lookup`: the call fails with [`Error::Capped`], whose result is
/// the answer.
///
/// The wire answer's fields are reachable straight off a `Lookup` through
/// [`Deref`], so `result.is_tor` and `result.location` read as if they were its
/// own, and [`Lookup::answer`] is the untouched wire object. `result.is_bogon`
/// is true for an answer computed locally, which happens for a bogon and only
/// for a bogon.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(transparent)]
pub struct Lookup {
    /// The answer as it was served, with the wire's own optionality intact.
    pub answer: LookupResponse,
}

impl Lookup {
    /// This answer, or [`Error::Capped`] carrying it when its `cap_reached` is
    /// true.
    pub(crate) fn raised(self) -> Result<Self, Error> {
        if self.answer.cap_reached == Some(true) {
            return Err(Error::capped_answer(CappedAnswer::Lookup(self)));
        }
        Ok(self)
    }

    /// The answer as the wire served it: JSON that leaves out each member the
    /// wire left out, which is what a condition is matched against.
    pub(crate) fn wire(&self) -> serde_json::Value {
        serde_json::to_value(&self.answer).unwrap_or(serde_json::Value::Null)
    }
}

/// `result.is_tor` rather than `result.answer.is_tor`. `Lookup` hides nothing
/// of the served answer, so the deref is a widening rather than the inheritance
/// `Deref` is usually cautioned against.
impl Deref for Lookup {
    type Target = LookupResponse;

    fn deref(&self) -> &LookupResponse {
        &self.answer
    }
}

/// Readers that treat "not in your plan" as false, for callers who only want to
/// know whether an address is flagged. Read the `Option` itself wherever absent
/// and false must be told apart, which is the whole reason they are options.
///
/// `result.is_hosting.unwrap_or(false)` says the same thing and is what the
/// README teaches; these exist so a long match arm does not have to.
impl Lookup {
    pub fn is_vpn_or_false(&self) -> bool {
        self.is_vpn.unwrap_or(false)
    }

    pub fn is_hosting_or_false(&self) -> bool {
        self.is_hosting.unwrap_or(false)
    }

    pub fn is_cdn_or_false(&self) -> bool {
        self.is_cdn.unwrap_or(false)
    }

    pub fn is_resproxy_or_false(&self) -> bool {
        self.is_resproxy.unwrap_or(false)
    }

    pub fn is_dcproxy_or_false(&self) -> bool {
        self.is_dcproxy.unwrap_or(false)
    }

    pub fn is_mobproxy_or_false(&self) -> bool {
        self.is_mobproxy.unwrap_or(false)
    }

    pub fn is_ispproxy_or_false(&self) -> bool {
        self.is_ispproxy.unwrap_or(false)
    }

    pub fn is_pubproxy_or_false(&self) -> bool {
        self.is_pubproxy.unwrap_or(false)
    }
}
