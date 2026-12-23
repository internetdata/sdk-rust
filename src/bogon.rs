use std::borrow::Cow;
use std::net::IpAddr;
use std::str::FromStr;
use std::sync::LazyLock;

use ipnet::IpNet;

use crate::bogons::{BOGON_V4, BOGON_V6};
use crate::lookup::Lookup;
use crate::models::{
    AbuseContact, Asn, Company, HostedDomains, Location, LookupResponse, ReverseIp,
};

/// Whether an address is private, loopback, link-local, documentation,
/// multicast or otherwise not routable on the public internet, including the
/// IPv6 equivalents and the 6to4 and Teredo ranges that wrap them.
///
/// None of them is reachable on the public internet, so there is nothing to look
/// up: the client answers them itself and they never cost a request. An IPv6
/// zone (`fe80::1%eth0`) is left out of the judgment. [`Client::is_bogon`] is the
/// same check, for code that already holds a client.
///
/// [`Client::is_bogon`]: crate::Client::is_bogon
pub fn is_bogon(ip: &str) -> bool {
    let Ok(addr) = IpAddr::from_str(without_zone(ip)) else {
        return false;
    };
    // An IPv4-mapped address is judged as the IPv4 address it carries: read
    // whole it is inside ::ffff:0:0/96, and a listener on :: sees every IPv4
    // visitor that way.
    let addr = addr.to_canonical();
    let table: &[IpNet] = if addr.is_ipv4() { &PREFIXES_V4 } else { &PREFIXES_V6 };
    table.iter().any(|net| net.contains(&addr))
}

/// An address without its zone, which names an interface of the host that wrote
/// it and is no part of the address. Only IPv6 has one (RFC 4007), so any other
/// text is left whole.
pub(crate) fn without_zone(ip: &str) -> &str {
    match ip.split_once('%') {
        Some((address, zone)) if address.contains(':') && !zone.is_empty() => address,
        _ => ip,
    }
}

/// What a lookup judges, sends and caches an address as, so that every spelling
/// of one address is one cache entry and one request: the IPv4 address an
/// IPv4-mapped IPv6 address carries, dotted; any other IPv6 address in RFC 5952
/// text (lowercase, no leading zeros, the first longest run of zero groups as
/// `::`); and any other string as given, a zoned one included. A bogon keeps the
/// text it is answered with.
pub(crate) fn canonical(ip: &str) -> Cow<'_, str> {
    match IpAddr::from_str(ip) {
        Ok(IpAddr::V6(v6)) => match v6.to_ipv4_mapped() {
            Some(v4) => Cow::Owned(v4.to_string()),
            None if is_bogon(ip) => Cow::Borrowed(ip),
            None => Cow::Owned(v6.to_string()),
        },
        _ => Cow::Borrowed(ip),
    }
}

/// The answer a bogon gets: the full shape the API answers one on a paid plan,
/// every flag present and false, every detail object present and empty (Web
/// IP's list empty), every key of the location, AS, company, abuse, whois and
/// rwhois objects empty and every number 0, reverse IP domains (and the
/// deprecated hosted domains) 0 with an empty list, and `is_bogon` true.
///
/// Deliberately the WIDEST shape whatever plan you are on, so a caller must not
/// infer which fields their plan includes from a bogon answer.
#[allow(deprecated)]
pub(crate) fn bogon_lookup(ip: &str) -> Lookup {
    let empty = || Some(String::new());
    Lookup {
        answer: LookupResponse {
            ip: ip.to_owned(),
            is_bogon: true,
            is_vpn: Some(false),
            is_tor: false,
            is_relay: false,
            is_resproxy: Some(false),
            is_dcproxy: Some(false),
            is_mobproxy: Some(false),
            is_ispproxy: Some(false),
            is_pubproxy: Some(false),
            is_hosting: Some(false),
            is_cdn: Some(false),
            is_bot: Some(false),
            is_anycast: false,
            is_carrier: Some(false),
            is_satellite: Some(false),
            is_ssh: Some(false),
            is_smtp: Some(false),
            is_web: Some(false),
            is_dns_resolver: Some(false),
            is_bittorrent: Some(false),
            is_place: Some(false),
            vpn: Some(Box::default()),
            tor: Box::default(),
            relay: Box::default(),
            resproxy: Some(Box::default()),
            dcproxy: Some(Box::default()),
            mobproxy: Some(Box::default()),
            ispproxy: Some(Box::default()),
            pubproxy: Some(Box::default()),
            hosting: Some(Box::default()),
            cdn: Some(Box::default()),
            bot: Some(Box::default()),
            carrier: Some(Box::default()),
            satellite: Some(Box::default()),
            ssh: Some(Box::default()),
            smtp: Some(Box::default()),
            web: Some(Vec::new()),
            dns_resolver: Some(Box::default()),
            bittorrent: Some(Box::default()),
            place: Some(Box::default()),
            location: Box::new(Location {
                region: empty(),
                region_code: empty(),
                city: empty(),
                postal_code: empty(),
                latitude: Some(0.0),
                longitude: Some(0.0),
                accuracy_radius: Some(0),
                geoname_id: empty(),
                dma_code: empty(),
                last_changed: empty(),
                ..Location::default()
            }),
            asn: Box::new(Asn { r#type: empty(), ..Asn::default() }),
            company: Some(Box::new(Company {
                r#type: empty(),
                country: empty(),
                ..Company::default()
            })),
            hostname: String::new(),
            abuse: Some(Box::new(AbuseContact {
                name: empty(),
                phone: empty(),
                address: empty(),
                country: empty(),
                network: empty(),
                validated: Some(false),
                unvalidated_since: empty(),
                ..AbuseContact::default()
            })),
            whois: Some(Box::default()),
            rwhois: Some(Box::default()),
            reverse_ip: Some(Box::new(ReverseIp { total: 0, domains: Some(Vec::new()) })),
            hosted_domains: Some(Box::new(HostedDomains { total: 0, domains: Some(Vec::new()) })),
            // Only an answer to a lookup that sent a user agent carries it.
            user_agent: None,
            // Only an answer to a key carries it, and a bogon is answered here.
            cap_reached: None,
        },
    }
}

// Parsed on first use rather than at load, so a consumer that never looks an
// address up pays nothing. The table is generated and checked upstream and the
// suite parses every entry, so an unparseable one is a broken build rather than
// something a caller can hit.
static PREFIXES_V4: LazyLock<Vec<IpNet>> = LazyLock::new(|| parse_prefixes(BOGON_V4));
static PREFIXES_V6: LazyLock<Vec<IpNet>> = LazyLock::new(|| parse_prefixes(BOGON_V6));

fn parse_prefixes(cidrs: &[&str]) -> Vec<IpNet> {
    cidrs
        .iter()
        .map(|cidr| {
            IpNet::from_str(cidr)
                .unwrap_or_else(|e| panic!("internetdata: unparseable bogon range {cidr:?}: {e}"))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The compiled-in table and the shared corpus are emitted by the same
    /// generator run, so a mismatch means one was regenerated without the other.
    /// This has to live inside the crate: the table is `pub(crate)`, and an
    /// integration test can only reach it through the predicate.
    #[test]
    fn the_table_matches_the_corpus() {
        #[derive(serde::Deserialize)]
        struct Tables {
            v4: Vec<String>,
            v6: Vec<String>,
        }
        let corpus: Tables =
            serde_json::from_str(include_str!("../testdata/bogons.json")).expect("bogons.json");
        assert_eq!(BOGON_V4, corpus.v4);
        assert_eq!(BOGON_V6, corpus.v6);
    }

    /// Guards the panic in parse_prefixes: it can only ever fire on a broken
    /// build, and this is what proves that.
    #[test]
    fn every_generated_range_parses() {
        assert_eq!(PREFIXES_V4.len(), BOGON_V4.len());
        assert_eq!(PREFIXES_V6.len(), BOGON_V6.len());
    }
}
