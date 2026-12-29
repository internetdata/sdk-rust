use std::borrow::Cow;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::sync::Arc;

use crate::bogon::without_zone;

/// Enough of an incoming request for a selector to work with, whatever
/// framework it came from. An adapter supplies one of these per request.
///
/// Both closures are `Send + Sync` because an adapter holds this across the
/// await inside [`Core::evaluate`](crate::middleware::Core::evaluate), and a
/// tower `Service` future has to be `Send`. Without the bound the whole
/// middleware fails to compile at the adapter, which is a confusing place to
/// learn it.
pub struct RequestView<'a> {
    /// A request header by name, case-insensitively; `None` when absent.
    pub header: &'a (dyn Fn(&str) -> Option<String> + Send + Sync),

    /// The framework's own client-address accessor.
    pub framework_ip: &'a (dyn Fn() -> Option<String> + Send + Sync),
}

/// The longest text a port is read off: past a bracketed IPv6 address with its
/// zone and port, and short enough that a visitor's megabytes are never parsed.
const WRITTEN_BYTES: usize = 128;

/// A selector's answer without the port and brackets a proxy wrote around its
/// address, as in `45.83.91.1:51234` and `[2001:4860:4860::8888]:443`. Anything
/// else is as given, a bare IPv6 address included: its last group is no port.
pub(super) fn without_port(written: &str) -> Cow<'_, str> {
    let bare = (written.len() <= WRITTEN_BYTES).then(|| bare_address(written)).flatten();
    bare.unwrap_or(Cow::Borrowed(written))
}

fn bare_address(written: &str) -> Option<Cow<'_, str>> {
    let is_port = |port: &str| {
        (1..=5).contains(&port.len()) && port.bytes().all(|byte| byte.is_ascii_digit())
    };
    if let Some(bracketed) = written.strip_prefix('[') {
        let (inner, after) = bracketed.split_once(']')?;
        if !(after.is_empty() || after.strip_prefix(':').is_some_and(is_port)) {
            return None;
        }
        let v6: Ipv6Addr = without_zone(inner).parse().ok()?;
        // An IPv4-mapped one is the IPv4 address it carries, which is what the
        // lookup asks about.
        return Some(match v6.to_ipv4_mapped() {
            Some(v4) => Cow::Owned(v4.to_string()),
            None => Cow::Borrowed(inner),
        });
    }
    let (host, port) = written.split_once(':')?;
    (is_port(port) && host.parse::<Ipv4Addr>().is_ok()).then_some(Cow::Borrowed(host))
}

/// How the client address is decided.
///
/// There is no portable default: a framework's own accessor may return the
/// socket peer, or may already have walked a proxy chain, depending on the
/// framework and on how the application configured it. You know your framework
/// and your edge, so this is yours to choose - and anything of this shape works,
/// so an edge we have never heard of is a closure rather than a feature request.
/// An address written with a port, as some proxies write one, is read without it.
///
/// ```
/// use std::sync::Arc;
/// use internetdata::middleware::IpSelector;
///
/// let mine: IpSelector = Arc::new(|view| (view.header)("x-real-ip"));
/// ```
pub type IpSelector = Arc<dyn Fn(&RequestView<'_>) -> Option<String> + Send + Sync>;

/// The framework's own client-address accessor. The default.
pub fn framework_ip() -> IpSelector {
    Arc::new(|view| (view.framework_ip)())
}

/// An address from `X-Forwarded-For`.
///
/// The LEFT-MOST entry (`depth` 0) is whatever the caller sent, because proxies
/// append to this header, so a visitor who sets it themselves appears first and
/// this returns their forgery. It is only trustworthy when an edge you control
/// overwrites the header. When you know how many proxies sit in front, count
/// from the right: depth 1 is the address your nearest proxy saw.
pub fn xff(depth: usize) -> IpSelector {
    Arc::new(move |view| {
        let raw = (view.header)("x-forwarded-for").unwrap_or_default();
        let chain: Vec<&str> = raw.split(',').map(str::trim).filter(|e| !e.is_empty()).collect();
        if chain.is_empty() {
            return (view.framework_ip)();
        }
        let index = if depth == 0 || depth > chain.len() { 0 } else { chain.len() - depth };
        Some(chain[index].to_owned())
    })
}

/// An address from a single-value header your edge writes -
/// `header("CF-Connecting-IP")` behind Cloudflare. Falls back to the
/// framework's accessor when the header is absent.
pub fn header(name: impl Into<String>) -> IpSelector {
    let name = name.into();
    Arc::new(move |view| {
        match (view.header)(&name).map(|v| v.trim().to_owned()).filter(|v| !v.is_empty()) {
            Some(value) => Some(value),
            None => (view.framework_ip)(),
        }
    })
}
