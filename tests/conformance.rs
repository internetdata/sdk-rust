// Asserts the shared conformance corpus that every InternetData SDK asserts.
//
// The corpus is generated into testdata/ and is identical across languages, so a
// behavior that drifts here fails here rather than surfacing as two client
// libraries quietly disagreeing about the same address or the same refusal.

mod support;

use std::collections::BTreeSet;
use std::time::Duration;

use internetdata::{
    BatchOptions, Client, Database, DatabaseFormat, Error, IspproxyConfidence, LicenseType,
    LookupResponse, Outcome, ProxyMatch, Standing, is_bogon,
};
use serde_json::{Value, json};
use support::corpus::{self, Corpus, ErrorCase};
use support::{Route, Stub};

const METADATA: &str = "/api/v2/database/metadata";
const LIST: &str = "/api/v2/database/list";
const PROBE: &str = "146.70.116.130";

/// Every refusal the API can give, mapped the same way in every SDK and on every
/// kind of call: a lookup refusal names itself in `error`, a database one in
/// `rc`, and either can reach any call. The two 429s differ ONLY by the
/// presence of `Retry-After`, and every 4xx outside 401, 403 and 429 is a CLIENT
/// error: letting one fall through to the retryable `server_error` default is
/// what three of the four VPNDetection SDKs shipped.
#[tokio::test]
async fn every_refusal_is_classified_the_way_the_corpus_says() {
    let cases = corpus::load().errors;
    assert!(!cases.is_empty(), "the corpus has no error cases, so this test asserts nothing");

    for case in cases {
        for call in CALLS {
            let stub = Stub::start([(call.path().to_owned(), refusal(&case))]).await;
            // No retries, so a retryable failure surfaces rather than looping.
            let client = stub.client().retries(0).build().expect("build");

            let err = call.run(&client).await.expect_err(&case.name);

            let name = format!("{} on {}", case.name, call.name());
            assert_eq!(err.kind().as_str(), case.expect.kind, "{name}: kind");
            assert_eq!(err.retryable(), case.expect.retryable, "{name}: retryable");
            assert_eq!(err.status(), Some(case.status), "{name}: status");
            if let Some(message) = &case.expect.message {
                assert_eq!(&err.message(), message, "{name}: message");
            }
            assert_eq!(
                err.retry_after(),
                case.expect.retry_after_seconds.map(Duration::from_secs),
                "{name}: retry_after"
            );
        }
    }
}

/// A refusal the corpus marks non-retryable must cost exactly one request. The
/// classification test above runs with retries off, so on its own it would pass
/// for a client that retried everything.
#[tokio::test]
async fn a_non_retryable_refusal_is_issued_exactly_once() {
    for case in corpus::load().errors.into_iter().filter(|case| !case.expect.retryable) {
        for call in CALLS {
            let stub = Stub::start([(call.path().to_owned(), refusal(&case))]).await;
            let client = stub.client().no_cache().retries(3).build().expect("build");

            call.run(&client).await.expect_err(&case.name);

            assert_eq!(
                stub.count(),
                1,
                "{} on {}: a non-retryable refusal was retried",
                case.name,
                call.name()
            );
        }
    }
}

/// The kinds of call every refusal runs against: the three lookups and a
/// database call.
#[derive(Clone, Copy)]
enum Call {
    Lookup,
    LookupAsn,
    LookupDomain,
    Metadata,
}

const CALLS: [Call; 4] = [Call::Lookup, Call::LookupAsn, Call::LookupDomain, Call::Metadata];

impl Call {
    fn name(self) -> &'static str {
        match self {
            Self::Lookup => "a lookup",
            Self::LookupAsn => "an AS lookup",
            Self::LookupDomain => "a domain lookup",
            Self::Metadata => "a database call",
        }
    }

    fn path(self) -> &'static str {
        match self {
            Self::Lookup => "/146.70.116.130",
            Self::LookupAsn => "/asn/15169",
            Self::LookupDomain => "/domain/example.com",
            Self::Metadata => METADATA,
        }
    }

    async fn run(self, client: &Client) -> Result<(), Error> {
        match self {
            Self::Lookup => client.lookup(PROBE).await.map(drop),
            Self::LookupAsn => client.lookup_asn(15169).await.map(drop),
            Self::LookupDomain => client.lookup_domain("example.com").await.map(drop),
            Self::Metadata => client.database().metadata("any_database_v1").await.map(drop),
        }
    }
}

fn refusal(case: &ErrorCase) -> Route {
    let mut route = Route::json(case.status, case.body.to_string());
    for (name, value) in &case.headers {
        route = route.header(name, value);
    }
    route
}

#[test]
fn is_bogon_matches_the_canonical_ranges() {
    let cases = corpus::load().is_bogon;
    assert!(!cases.is_empty(), "the corpus has no bogon cases");
    for case in cases {
        assert_eq!(
            is_bogon(&case.ip),
            case.expect,
            "is_bogon({:?}) should be {} ({})",
            case.ip,
            case.expect,
            case.why
        );
    }
}

// A listener on :: sees an IPv4 visitor as ::ffff:a.b.c.d, which read whole is
// inside ::ffff:0:0/96, so an SDK that judged it whole answered every such
// visitor as a bogon with no request made.
#[tokio::test]
async fn an_ipv4_mapped_address_is_the_ipv4_address_it_carries() {
    for case in corpus::load().ipv4_mapped {
        assert_eq!(is_bogon(&case.ip), case.expect, "is_bogon({:?}) ({})", case.ip, case.why);
        let body = support::answer(&case.carries);
        let routes = || [(format!("/{}", case.carries), Route::ok(body.clone()))];
        let want_sent: Vec<String> =
            if case.expect { Vec::new() } else { vec![case.carries.clone()] };

        let stub = Stub::start(routes()).await;
        let client = stub.client().build().expect("build");
        let result = client.lookup(&case.ip).await.unwrap_or_else(|e| panic!("{}: {e}", case.ip));
        assert_eq!(result.is_bogon, case.expect, "{}", case.ip);
        assert_eq!(result.ip, case.carries, "{}", case.ip);
        client.lookup(&case.carries).await.expect("a lookup of the carried address");
        let paths: Vec<String> = stub.requests().into_iter().map(|call| call.path).collect();
        let want_paths: Vec<String> = want_sent.iter().map(|ip| format!("/{ip}")).collect();
        assert_eq!(paths, want_paths, "{}: one request, cached as {}", case.ip, case.carries);

        let batch_stub = Stub::start(routes()).await;
        let uncached = batch_stub.client().no_cache().build().expect("build");
        let mut asked = vec![case.ip.clone()];
        if case.carries != case.ip {
            asked.push(case.carries.clone());
        }
        let got = uncached.lookup_batch(&asked, BatchOptions::new()).await;
        assert_eq!(got.keys().cloned().collect::<Vec<_>>(), asked, "{}", case.ip);
        let answer = got[&case.ip].as_ref().unwrap_or_else(|e| panic!("{}: {e}", case.ip));
        assert_eq!(answer.ip, case.carries, "{}", case.ip);
        let sent: Vec<String> = batch_stub
            .requests()
            .into_iter()
            .filter_map(|call| serde_json::from_str::<Value>(&call.body).ok())
            .flat_map(|body| body["ips"].as_array().cloned().unwrap_or_default())
            .filter_map(|ip| ip.as_str().map(str::to_owned))
            .collect();
        assert_eq!(sent, want_sent, "{}", case.ip);
    }
}

// A link-local peer arrives with its zone, and the API refuses one sent to it.
#[tokio::test]
async fn a_zoned_bogon_is_answered_locally_under_the_text_passed() {
    let zoned = ["fe80::1%eth0", "::1%lo", "fe80::1%12", "::ffff:10.0.0.1%eth0"];
    let stub = Stub::start([]).await;
    let client = stub.client().build().expect("build");

    for ip in zoned {
        let result = client.lookup(ip).await.unwrap_or_else(|e| panic!("{ip}: {e}"));
        assert!(result.is_bogon, "{ip}");
        assert_eq!(result.ip, ip);
    }
    let got = client.lookup_batch(zoned, BatchOptions::new()).await;

    assert_eq!(got.keys().collect::<Vec<_>>(), zoned);
    for (ip, answer) in &got {
        let answer = answer.as_ref().unwrap_or_else(|e| panic!("{ip}: {e}"));
        assert!(answer.is_bogon, "{ip}");
        assert_eq!(&answer.ip, ip);
    }
    assert_eq!(stub.count(), 0, "a bogon is answered with no request");
}

#[tokio::test]
async fn a_zoned_public_address_is_sent_as_passed() {
    const ZONED: &str = "2606:4700:4700::1111%eth0";
    let stub = Stub::start(Stub::ok_routes(&[ZONED])).await;
    let client = stub.client().build().expect("build");

    let result = client.lookup(ZONED).await.unwrap_or_else(|e| panic!("{ZONED}: {e}"));

    assert!(!result.is_bogon);
    assert_eq!(stub.calls(), [format!("/{ZONED}")]);
}

/// The corpus answer with the address filled in, member for member: a flag or a
/// detail object left absent, or a member read as some other value, differs.
#[tokio::test]
async fn a_bogon_is_answered_locally_in_the_widest_shape() {
    let data = corpus::load();
    let stub = Stub::start([]).await;
    let client = stub.client().build().expect("build");

    for ip in ["10.0.0.1", "fe80::1", "::ffff:192.168.1.1"] {
        let result = client.lookup(ip).await.expect("lookup");

        let mut want = data.bogon_response.answer.clone();
        let carried = ip.strip_prefix("::ffff:").unwrap_or(ip);
        want.insert("ip".to_owned(), json!(carried));
        let want: LookupResponse =
            serde_json::from_value(Value::Object(want)).expect("the corpus answer decodes");
        assert_eq!(result.answer, want, "{ip}: {}", data.bogon_response.why);
        assert!(result.is_bogon, "{ip}: is_bogon marks a locally computed answer");
    }
    assert_eq!(stub.count(), 0, "a bogon must not reach the network");
}

/// Absent is "not in this answer" and present-and-false is "checked, and no", for
/// every member, the paid ones inside a shared object and the eight flags,
/// `asn.type`, `company` and `abuse` included, with no exception: each served
/// answer decodes and re-encodes as it was served, so nothing was dropped,
/// defaulted or invented on the way through.
///
/// An answer carrying `cap_reached: true` raises `quota_exceeded` instead, and
/// the same checks run against the answer its error carries: a suite that never
/// read `raises` would pass those cases without reading anything.
#[tokio::test]
async fn a_lookup_preserves_absent_versus_false_across_every_plan_shape() {
    let cases = corpus::load().lookup;
    for call in ["lookup", "lookupAsn", "lookupDomain"] {
        assert!(cases.iter().any(|case| case.call == call), "the corpus has no {call} case");
    }
    let capped = cases.iter().filter(|case| case.expect.raises.is_some()).count();
    assert!(capped >= 5, "the corpus raises on {capped} lookups, want every capped answer");

    for case in cases {
        let target = match &case.target {
            Value::String(target) => target.clone(),
            other => other.to_string(),
        };
        let path = match case.call.as_str() {
            "lookup" => format!("/{target}"),
            "lookupAsn" => format!("/asn/{target}"),
            "lookupDomain" => format!("/domain/{target}"),
            call => panic!("{}: a call this suite does not know: {call}", case.name),
        };
        let name = &case.name;
        let stub = Stub::start([(path, Route::json(case.status, case.body.to_string()))]).await;
        let client = stub.client().build().expect("build");

        let capped = case.body.get("cap_reached") == Some(&json!(true));
        assert_eq!(case.expect.raises.is_some(), capped, "{name}: raises iff cap_reached is true");

        let mut wire = None;
        for call_number in 1..=case.repeat.unwrap_or(1) {
            let outcome = match case.call.as_str() {
                "lookup" => client
                    .lookup(&target)
                    .await
                    .map(|result| {
                        check_through_the_accessors(
                            name,
                            &result,
                            &case.expect.members,
                            &case.body,
                        );
                        to_wire(&result.answer)
                    })
                    .map_err(|e| {
                        (to_wire_opt(e.capped().and_then(|c| c.lookup()).map(|l| &l.answer)), e)
                    }),
                "lookupAsn" => {
                    let asn = case.target.as_u64().and_then(|asn| u32::try_from(asn).ok());
                    let answer = client.lookup_asn(asn.expect("an AS number")).await;
                    answer
                        .map(|a| to_wire(&a))
                        .map_err(|e| (to_wire_opt(e.capped().and_then(|c| c.asn())), e))
                }
                _ => client
                    .lookup_domain(&target)
                    .await
                    .map(|a| to_wire(&a))
                    .map_err(|e| (to_wire_opt(e.capped().and_then(|c| c.domain())), e)),
            };
            match (outcome, &case.expect.raises) {
                (Ok(answer), None) => wire = Some(answer),
                (Ok(_), Some(_)) => panic!("{name}: call {call_number} answered, want a raise"),
                (Err((_, err)), None) => panic!("{name}: {err}"),
                (Err((carried, err)), Some(raises)) => {
                    assert_eq!(err.kind().as_str(), raises.kind, "{name}: the kind");
                    assert_eq!(err.retryable(), raises.retryable, "{name}: retryable");
                    assert_eq!(err.status(), Some(raises.status), "{name}: the status");
                    assert_eq!(err.message(), raises.message, "{name}: the message");
                    wire = Some(carried.unwrap_or_else(|| {
                        panic!("{name}: call {call_number}'s error carries no answer")
                    }));
                }
            }
        }
        let wire = wire.expect("a call");
        if let Some(requests) = case.expect.http_requests {
            assert_eq!(stub.count(), requests, "{name}: requests that reached the stub");
        }

        assert_eq!(wire, case.body, "{name}: the answer does not re-encode as served");
        let members = case.expect.result.as_ref().unwrap_or(&case.expect.members);
        check_members(name, &wire, members);
    }
}

/// What a corpus case asks of an answer's members, read off its wire form.
fn check_members(name: &str, wire: &Value, expect: &corpus::AnswerMembers) {
    for (member, want) in &expect.present {
        let got = wire.get(member);
        assert_eq!(got, Some(want), "{name}: {member} must be present and {want}");
    }
    for member in &expect.objects {
        let got = wire.get(member);
        let container = got.is_some_and(|value| value.is_object() || value.is_array());
        assert!(container, "{name}: {member} must be present, an object or a list");
    }
    for member in &expect.empty {
        let got = wire.get(member);
        let empty = got.is_some_and(|value| *value == json!({}) || *value == json!([]));
        assert!(empty, "{name}: {member} must be present and EMPTY, not {got:?}");
    }
    for member in &expect.absent {
        let got = wire.get(member);
        assert!(got.is_none(), "{name}: {member} must be ABSENT, not {got:?}");
    }
    for (object, members) in &expect.absent_in {
        let held = wire.get(object).unwrap_or_else(|| panic!("{name}: {object} is absent"));
        for member in members {
            let got = held.get(member);
            assert!(got.is_none(), "{name}: {object}.{member} must be ABSENT, not {got:?}");
        }
    }
    for (object, members) in &expect.present_in {
        let held = wire.get(object).unwrap_or_else(|| panic!("{name}: {object} is absent"));
        for (member, want) in members {
            let got = held.get(member);
            assert_eq!(got, Some(want), "{name}: {object}.{member} must be present and {want}");
        }
    }
}

/// Each member read off the field of its own name, which is its wire name but
/// for the two Rust keywords (`r#type`, `r#match`).
macro_rules! field {
    ($object:expr, $member:expr, $($field:ident)+) => {
        match $member {
            $(name if name == stringify!($field).trim_start_matches("r#") => json!($object.$field),)+
            name => panic!("{name} has no typed accessor read here"),
        }
    };
}

/// `presentIn` read off the re-encoded wire passes for two members whose fields
/// are swapped both ways, so every member the case names, and every row of its
/// list, is read again through the typed field it should land in. An object or
/// a member this does not know fails the suite rather than going unread.
#[allow(deprecated)]
fn check_through_the_accessors(
    name: &str,
    result: &internetdata::Lookup,
    expect: &corpus::AnswerMembers,
    body: &Value,
) {
    for (member, want) in &expect.present {
        let got = field!(result, member.as_str(),
            ip is_bogon is_vpn is_tor is_relay is_resproxy is_dcproxy is_mobproxy is_ispproxy
            is_pubproxy is_hosting is_cdn is_bot is_anycast is_carrier is_satellite is_ssh is_smtp
            is_web is_dns_resolver is_bittorrent is_place hostname cap_reached);
        assert_eq!(&got, want, "{name}: {member}, read off the result");
    }
    for (object, members) in &expect.present_in {
        for (member, want) in members {
            let m = member.as_str();
            macro_rules! held {
                ($held:expr, $($field:ident)+) => {{
                    let held = $held.as_deref().unwrap_or_else(|| panic!("{name}: {object} is absent"));
                    field!(held, m, $($field)+)
                }};
            }
            let got = match object.as_str() {
                "location" => field!(result.location, m,
                    continent continent_name country country_name timezone currency_code
                    currency_name currency_symbol flag_emoji flag_unicode region region_code city
                    postal_code latitude longitude accuracy_radius geoname_id dma_code last_changed),
                "asn" => field!(result.asn, m, asn name domain r#type prefix country rpki_status),
                "vpn" => held!(result.vpn, provider provider_name confidence last_seen),
                "tor" => field!(result.tor, m, provider provider_name confidence last_seen),
                "relay" => field!(result.relay, m, provider provider_name confidence last_seen),
                "hosting" => held!(result.hosting, provider provider_name confidence last_seen),
                "cdn" => held!(result.cdn, provider provider_name confidence last_seen),
                "resproxy" => held!(result.resproxy,
                    r#match provider provider_name first_seen last_seen hits hits_days_pct providers_num),
                "dcproxy" => held!(result.dcproxy,
                    r#match provider provider_name first_seen last_seen hits hits_days_pct providers_num),
                "mobproxy" => held!(result.mobproxy,
                    r#match provider provider_name first_seen last_seen hits hits_days_pct providers_num),
                "ispproxy" => held!(result.ispproxy,
                    provider provider_name first_seen last_seen confidence),
                "pubproxy" => held!(result.pubproxy,
                    entry exit protocols num_ports num_proxies last_seen last_usable),
                "bot" => held!(result.bot,
                    provider provider_name agents categories verified identity verified_by
                    confidence first_seen last_seen),
                "carrier" => held!(result.carrier, name mcc mnc country confidence),
                "satellite" => held!(result.satellite,
                    provider provider_name orbit segment country asn confidence),
                "ssh" => held!(result.ssh, port banner host_key_fp session_ok first_seen last_seen),
                "smtp" => held!(result.smtp, port banner session_ok first_seen last_seen),
                "dns_resolver" => held!(result.dns_resolver,
                    port recursion_available rcode answer_correct first_seen last_seen),
                "bittorrent" => held!(result.bittorrent,
                    verified id_matches_ip first_seen last_seen last_reachable days_seen num_ports
                    peak_num_ports indexer clients),
                "place" => held!(result.place,
                    category name brand latitude longitude coord_precision city region country
                    iata confidence),
                "company" => held!(result.company, name domain r#type country),
                "abuse" => held!(result.abuse,
                    email name phone address country network validated unvalidated_since),
                "whois" => held!(result.whois,
                    id name org country status source domain abuse_email asn),
                "rwhois" => held!(result.rwhois, id name country source domain abuse_email),
                "reverse_ip" => held!(result.reverse_ip, total domains),
                "hosted_domains" => held!(result.hosted_domains, total domains),
                other => panic!("{name}: {other} has no typed accessor read here"),
            };
            assert_eq!(&got, want, "{name}: {object}.{member}, read off the typed field");
        }
    }
    let rows = body.get("web").and_then(Value::as_array).into_iter().flatten();
    for (at, row) in rows.enumerate() {
        let held = &result.web.as_deref().unwrap_or_else(|| panic!("{name}: web is absent"))[at];
        for (member, want) in row.as_object().expect("a web row") {
            let got = field!(held, member.as_str(),
                port tls_ok session_ok status_code server location title cert_subject_cn
                cert_subject_o cert_issuer_dn cert_browser_trusted tls_version first_seen last_seen);
            assert_eq!(&got, want, "{name}: web[{at}].{member}, read off the typed field");
        }
    }
}

/// Serializing the wire answer is what pins the names the API actually serves:
/// an absent option is missing from the JSON, a present one is there and false.
fn to_wire<T: serde::Serialize>(answer: &T) -> Value {
    serde_json::to_value(answer).expect("serializing the answer")
}

fn to_wire_opt<T: serde::Serialize>(answer: Option<&T>) -> Option<Value> {
    answer.map(to_wire)
}

#[tokio::test]
async fn a_batch_dedupes_short_circuits_bogons_and_keys_by_address() {
    let data = corpus::load();
    let case = data.batch_case("dedup-bogon-and-order-free-keying");
    let stub = Stub::start(Stub::ok_routes(&["1.1.1.1", "8.8.8.8"])).await;
    let client = stub.client().build().expect("build");

    let got = client.lookup_batch(&case.input, BatchOptions::new()).await;

    // Keyed by address, not positional, and in the order each was first seen.
    assert_eq!(got.keys().cloned().collect::<Vec<_>>(), case.expect.keys);
    assert_eq!(stub.count(), case.expect.http_requests.expect("httpRequests"));
    for ip in &case.expect.bogon_keys {
        let answer = got[ip].as_ref().unwrap_or_else(|e| panic!("{ip}: {e}"));
        assert!(answer.is_bogon, "{ip} should be a local answer");
    }
}

#[tokio::test]
async fn one_bad_address_does_not_lose_the_rest_of_the_batch() {
    let data = corpus::load();
    let case = data.batch_case("partial-failure-does-not-fail-the-batch");
    let stub = Stub::start(Stub::ok_routes(&["1.1.1.1"])).await;
    let client = stub.client().retries(0).build().expect("build");

    let got = client.lookup_batch(&case.input, BatchOptions::new()).await;

    assert_eq!(got.keys().cloned().collect::<Vec<_>>(), case.expect.keys);
    for ip in &case.expect.error_keys {
        let err = got[ip].as_ref().expect_err(&format!("{ip} should carry its own error"));
        assert_eq!(err.kind().as_str(), case.expect.error_kinds[ip], "{ip}");
    }
    let good = got["1.1.1.1"].as_ref().expect("the good address should still have answered");
    assert_eq!(good.ip, "1.1.1.1");
}

#[tokio::test]
async fn a_cache_hit_issues_no_second_request() {
    let data = corpus::load();
    let case = data.batch_case("cache-hit-issues-no-second-request");
    let stub = Stub::start(Stub::ok_routes(&["1.1.1.1"])).await;
    let client = stub.client().build().expect("build");

    for _ in 0..case.repeat.unwrap_or(1) {
        client.lookup_batch(&case.input, BatchOptions::new()).await;
    }
    assert_eq!(stub.count(), case.expect.http_requests.expect("httpRequests"));
}

/// A capped entry is that entry's `quota_exceeded`, carrying the entry's answer
/// as its result, and the batch still returns: every other entry is answered,
/// and a repeat within the minute is served from the cache and raises again.
#[tokio::test]
async fn a_capped_batch_entry_raises_and_the_batch_returns() {
    let data = corpus::load();
    for name in
        ["a-capped-entry-raises-and-the-batch-returns", "a-capped-entry-cache-hit-raises-again"]
    {
        let case = data.batch_case(name);
        assert!(!case.serve.is_empty() && !case.expect.error_raises.is_empty(), "{name}");
        let mut routes = Stub::ok_routes(&["1.1.1.1"]);
        for (ip, body) in &case.serve {
            routes.push((format!("/{ip}"), Route::ok(body.to_string())));
        }
        let stub = Stub::start(routes).await;
        let client = stub.client().build().expect("build");

        for round in 1..=case.repeat.unwrap_or(1) {
            let got = client.lookup_batch(&case.input, BatchOptions::new()).await;

            assert_eq!(got.keys().cloned().collect::<Vec<_>>(), case.expect.keys, "{name}");
            for ip in &case.expect.keys {
                let Some(raises) = case.expect.error_raises.get(ip) else {
                    let answer = got[ip].as_ref().unwrap_or_else(|e| panic!("{name}: {ip}: {e}"));
                    assert_eq!(&answer.ip, ip, "{name}: the rest of the batch is answered");
                    continue;
                };
                let err = got[ip].as_ref().expect_err(&format!("{name}: {ip} must raise"));
                assert_eq!(err.kind().as_str(), raises.kind, "{name}: {ip} round {round}");
                assert_eq!(err.retryable(), raises.retryable, "{name}: {ip}");
                assert_eq!(err.status(), Some(raises.status), "{name}: {ip}");
                assert_eq!(err.message(), raises.message, "{name}: {ip}");
                let result = err.capped().and_then(|capped| capped.lookup());
                let result = result.unwrap_or_else(|| panic!("{name}: {ip}'s error has no result"));
                let wire = to_wire(&result.answer);
                check_members(name, &wire, &case.expect.error_results[ip]);
                assert_eq!(&wire, &case.serve[ip], "{name}: {ip}'s result is the entry served");
            }
        }
        assert_eq!(stub.count(), case.expect.http_requests.expect("httpRequests"), "{name}");
    }
}

/// Both the boundary and the absence of any cap: a batch of any size is chunks
/// of 1000, never a refusal.
#[tokio::test]
async fn a_large_batch_is_sent_in_chunks_of_a_thousand() {
    let data = corpus::load();
    for name in ["chunks-of-one-thousand", "uncapped-input-is-chunked"] {
        let case = data.batch_case(name);
        let addrs: Vec<&str> = case.input.iter().map(String::as_str).collect();
        let stub = Stub::start(Stub::ok_routes(&addrs)).await;
        let client = stub.client().no_cache().build().expect("build");

        let got = client.lookup_batch(&case.input, BatchOptions::new()).await;

        assert_eq!(got.len(), case.expect.key_count.expect("keyCount"), "{name}");
        assert_eq!(stub.count(), case.expect.http_requests.expect("httpRequests"), "{name}");
        for ip in &case.input {
            let answer = got[ip].as_ref().unwrap_or_else(|e| panic!("{name}: {ip}: {e}"));
            assert_eq!(&answer.ip, ip, "{name}: {ip} should be answered for itself");
        }
    }
}

/// A per-entry failure carries no headers, so its 429 can only be a spent
/// allowance, and a 500 is the server's; neither is retried per entry, because
/// retries belong to the call and the call succeeded.
#[tokio::test]
async fn an_entry_error_is_classified_by_its_status() {
    let data = corpus::load();
    let case = data.batch_case("an-entry-error-is-classified-by-its-status");
    let mut routes = Stub::ok_routes(&["1.1.1.1"]);
    routes.push((
        "/8.8.8.8".to_owned(),
        Route::json(429, r#"{"error":"overage cap reached; raise or remove it in Billing"}"#),
    ));
    routes.push(("/9.9.9.9".to_owned(), Route::json(500, r#"{"error":"lookup failed"}"#)));
    let stub = Stub::start(routes).await;
    let client = stub.client().retries(3).build().expect("build");

    let got = client.lookup_batch(&case.input, BatchOptions::new()).await;

    assert_eq!(got.keys().cloned().collect::<Vec<_>>(), case.expect.keys);
    for (ip, kind) in &case.expect.error_kinds {
        let err = got[ip].as_ref().expect_err(&format!("{ip} should carry its error"));
        assert_eq!(err.kind().as_str(), kind, "{ip}");
    }
    assert_eq!(stub.count(), case.expect.http_requests.expect("httpRequests"));
}

#[tokio::test]
async fn two_clients_never_share_a_cached_answer() {
    let stub = Stub::start(Stub::ok_routes(&["1.1.1.1"])).await;
    let a = stub.client().api_key("key-a").build().expect("build");
    let b = stub.client().api_key("key-b").build().expect("build");

    a.lookup("1.1.1.1").await.expect("lookup");
    b.lookup("1.1.1.1").await.expect("lookup");

    // Two keys can be on different plans and so entitled to different fields; a
    // shared cache would serve one of them the other's shape.
    assert_eq!(stub.count(), 2);
}

#[tokio::test]
async fn caching_can_be_turned_off() {
    let stub = Stub::start(Stub::ok_routes(&["1.1.1.1"])).await;
    let client = stub.client().no_cache().build().expect("build");

    client.lookup("1.1.1.1").await.expect("lookup");
    client.lookup("1.1.1.1").await.expect("lookup");

    assert_eq!(stub.count(), 2);
}

/// Every generated range has to be reachable through the predicate, which is the
/// only public surface the table has. The exact table-versus-corpus comparison
/// is a unit test in src/bogon.rs, where the `pub(crate)` table is visible.
#[test]
fn every_generated_range_is_reachable_through_the_predicate() {
    let data: Corpus = corpus::load();
    for cidr in data.bogons.v4.iter().chain(data.bogons.v6.iter()) {
        let host = cidr.split('/').next().expect("a cidr has a network part");
        assert!(is_bogon(host), "{cidr}: the network address should be a bogon");
    }
}

#[test]
fn the_standing_vocabulary_is_exactly_what_the_corpus_declares() {
    let wire = [Standing::Licensed, Standing::Expired, Standing::Unlicensed];
    assert_eq!(spellings(&wire), set(&corpus::load().standings));
    assert_readers_match_the_wire(&wire);
    assert_readers_match_the_wire(&[Standing::Other("suspended".to_owned())]);
}

#[test]
fn the_license_type_vocabulary_is_exactly_what_the_corpus_declares() {
    let wire = [LicenseType::Evaluation, LicenseType::Standard, LicenseType::Redistribute];
    assert_eq!(spellings(&wire), set(&corpus::load().license_type));
    assert_readers_match_the_wire(&wire);
    assert_readers_match_the_wire(&[LicenseType::Other("oem".to_owned())]);
}

/// `Outcome` is not in the corpus - a download history is a per-organization
/// answer rather than a shared fixture - but its readers can drift the same way,
/// so they are held to the same rule.
#[test]
fn the_outcome_readers_agree_with_the_wire() {
    assert_readers_match_the_wire(&[
        Outcome::Ok,
        Outcome::Unauthorized,
        Outcome::Denied,
        Outcome::Expired,
        Outcome::Unknown,
        Outcome::Unavailable,
        Outcome::Other("throttled".to_owned()),
    ]);
}

/// An ISP proxy's `confidence` is not in the corpus's lists, but its readers
/// can drift from the wire the same way.
#[test]
fn the_isp_proxy_confidence_readers_agree_with_the_wire() {
    assert_readers_match_the_wire(&[
        IspproxyConfidence::High,
        IspproxyConfidence::Medium,
        IspproxyConfidence::Low,
        IspproxyConfidence::Other("certain".to_owned()),
    ]);
}

/// A proxy's `match` is not in the corpus's lists either.
#[test]
fn the_proxy_match_readers_agree_with_the_wire() {
    assert_readers_match_the_wire(&[
        ProxyMatch::Address,
        ProxyMatch::Block,
        ProxyMatch::Other("range".to_owned()),
    ]);
}

/// A value the API adds to a closed vocabulary in an answer (a tier, a
/// standing, a license type, a format, an outcome, how a proxy matched) is handed back as served and
/// never fails the call. Each case serves its answer, and each `expect` path is
/// read through the wire names of the typed result, re-encoded.
#[tokio::test]
async fn a_value_the_api_adds_to_a_vocabulary_is_handed_back_as_served() {
    let vocabulary = corpus::load().vocabulary;
    assert!(!vocabulary.cases.is_empty(), "the corpus has no vocabulary cases");
    let paths = |call: &str| match call {
        "myEntitlement" => "/api/v1/entitlement",
        "listDatabases" => LIST,
        "listDownloads" => "/api/v2/database/downloads",
        other => panic!("no call for the corpus's {other:?}"),
    };

    for case in &vocabulary.cases {
        let path = match case.target.as_deref() {
            Some(target) if case.call == "lookup" => format!("/{target}"),
            _ => paths(&case.call).to_owned(),
        };
        let stub = Stub::start([(path, Route::ok(case.answer.to_string()))]).await;
        let client = stub.client().retries(0).build().expect("build");
        let database = client.database();

        let name = &case.name;
        let tree = match case.call.as_str() {
            "lookup" => {
                let target = case.target.as_deref().expect(name);
                json!(client.lookup(target).await.expect(name).answer)
            }
            "myEntitlement" => json!(client.my_entitlement().await.expect(name)),
            "listDatabases" => json!({ "databases": database.list().await.expect(name) }),
            _ => json!({ "downloads": database.downloads(None).await.expect(name) }),
        };
        for (path, want) in &case.expect {
            let mut node = Some(&tree);
            for step in path.split('.') {
                node = match (node, step.parse::<usize>()) {
                    (Some(Value::Array(list)), Ok(index)) => list.get(index),
                    (Some(Value::Object(members)), _) => members.get(step),
                    _ => None,
                };
            }
            assert_eq!(node, Some(want), "{name}: {path}\n{}", vocabulary.why);
        }
    }
}

/// A version's built formats and a checksum's both `$ref` one named schema, so
/// there is a single enum here and no cross-conversion left to pin.
#[test]
fn the_format_vocabulary_is_exactly_what_the_corpus_declares() {
    let expected = set(&corpus::load().formats);
    assert_eq!(spellings(&[DatabaseFormat::Csvgz, DatabaseFormat::Mmdb]), expected);
    assert_readers_match_the_wire(&[
        DatabaseFormat::Csvgz,
        DatabaseFormat::Mmdb,
        DatabaseFormat::Other("parquet".to_owned()),
    ]);
}

/// Every visibility rule the corpus names has a test here, and a rule it grows
/// later fails this until one is written. The rules are what is pinned rather
/// than the private IDs they protect: this corpus is committed into public
/// repositories, so naming those would publish the customer relationship the
/// contract exists to keep private.
#[test]
fn every_visibility_rule_the_corpus_names_is_asserted_here() {
    let asserted = set(&[
        "listing-is-returned-as-served",
        "no-catalog-is-compiled-into-the-client",
        "a-listing-is-never-reused-across-clients",
    ]);
    let declared = set(&corpus::load().visibility.client_rules);
    assert!(!declared.is_empty(), "the corpus declares no visibility rules");
    assert_eq!(
        declared, asserted,
        "a visibility rule is declared with no test, or tested with no declaration"
    );
}

/// `listing-is-returned-as-served`. A private family is ABSENT from a listing
/// for an organization that does not license it, rather than present with an
/// `unlicensed` standing, so the client must hand back exactly what the server
/// sent: neither dropping an entry nor inventing one, and in the server's order.
#[tokio::test]
async fn a_listing_is_returned_as_served() {
    let served = ["bogon_asn", "bogon_ip", "cdn_ip"];
    let stub = Stub::start([(LIST.to_owned(), Route::ok(listing(&served)))]).await;
    let client = stub.client().build().expect("build");

    let databases = client.database().list().await.expect("list");

    let got: Vec<&str> = databases.iter().map(|database| database.base.as_str()).collect();
    assert_eq!(got, served, "{}", corpus::load().visibility.why);
}

/// `no-catalog-is-compiled-into-the-client`. The client holds no idea of what is
/// published, so a family it has never heard of survives the decode and an empty
/// listing stays empty: a compiled-in catalog would show through in one of the
/// two.
#[tokio::test]
async fn no_catalog_is_compiled_into_the_client() {
    let unheard_of = ["a_database_this_crate_has_never_heard_of"];
    let stub = Stub::start([(LIST.to_owned(), Route::ok(listing(&unheard_of)))]).await;
    let client = stub.client().build().expect("build");

    let databases = client.database().list().await.expect("list");
    assert_eq!(bases(&databases), set(&unheard_of), "an unknown family did not survive the decode");

    let empty = Stub::start([(LIST.to_owned(), Route::ok(r#"{"databases":[]}"#))]).await;
    let client = empty.client().build().expect("build");

    assert!(
        client.database().list().await.expect("list").is_empty(),
        "an organization that licenses nothing was shown a catalog from somewhere else"
    );
}

/// `a-listing-is-never-reused-across-clients`. Two keys belong to two
/// organizations and see two different catalogs, so a listing must never be
/// cached anywhere a second client could read it. Nothing static, nothing
/// process-wide.
#[tokio::test]
async fn a_listing_is_never_reused_across_clients() {
    let stub = Stub::start([(LIST.to_owned(), Route::ok(listing(&["bogon_asn"])))]).await;
    let first = stub.client().api_key("key-of-one-org").build().expect("build");
    first.database().list().await.expect("list");

    // The same endpoint now answers what the OTHER organization may see. A
    // client that reused the first answer would report the first org's catalog.
    stub.route(LIST, Route::ok(listing(&["cdn_ip", "hosting_ip"])));
    let second = stub.client().api_key("key-of-another-org").build().expect("build");

    let databases = second.database().list().await.expect("list");

    assert_eq!(bases(&databases), set(&["cdn_ip", "hosting_ip"]));
    assert_eq!(stub.count(), 2, "the second client did not ask for its own listing");
}

/// One family, shaped exactly as the API serves it: a license held against the
/// FAMILY, and the IDs a download takes one level down in `versions`.
fn listing(bases: &[&str]) -> String {
    let databases: Vec<Value> = bases
        .iter()
        .map(|base| {
            json!({
                "base": base,
                "name": base,
                "summary": "one line",
                "standing": "licensed",
                "open": false,
                "license_type": "standard",
                "starts": "2026-01-01T00:00:00.000Z",
                "expires": null, "renews_at": null, "notice_due_at": null,
                "versions": [{
                    "id": format!("{base}_v1"),
                    "version": 1,
                    "summary": "one line",
                    "formats": ["csvgz"],
                }],
            })
        })
        .collect();
    json!({ "databases": databases }).to_string()
}

fn bases(databases: &[Database]) -> BTreeSet<String> {
    databases.iter().map(|database| database.base.clone()).collect()
}

/// The wire spellings of an enum's variants, read through serde rather than
/// from a hand-written table, so the corpus is compared against what the crate
/// would actually send and decode.
fn spellings<T: serde::Serialize>(variants: &[T]) -> BTreeSet<String> {
    variants
        .iter()
        .map(|variant| {
            serde_json::to_value(variant)
                .expect("serializing a variant")
                .as_str()
                .expect("an enum variant serializes to a string")
                .to_owned()
        })
        .collect()
}

/// `as_str` and `Display` are hand-written per variant, so they can drift from
/// the value serde actually sends. Printing a standing the API does not use is
/// the kind of wrong nothing else here would catch.
fn assert_readers_match_the_wire<T>(variants: &[T])
where
    T: serde::Serialize + std::fmt::Display,
{
    for variant in variants {
        let sent = serde_json::to_value(variant)
            .expect("serializing a variant")
            .as_str()
            .expect("an enum variant serializes to a string")
            .to_owned();
        assert_eq!(variant.to_string(), sent, "Display disagrees with the wire spelling");
    }
}

fn set(values: &[impl AsRef<str>]) -> BTreeSet<String> {
    values.iter().map(|value| value.as_ref().to_owned()).collect()
}

/// One message for every text, so it holds none of what was passed: a visitor
/// may have written it.
#[tokio::test]
async fn text_that_is_no_address_is_refused_with_nothing_sent() {
    let section = corpus::load().not_addresses;
    assert!(!section.texts.is_empty(), "{}", section.why);
    let stub = Stub::start([]).await;
    let client = stub.client().retries(2).build().expect("build");
    let fixed = client.lookup("myip").await.expect_err("myip").message();
    assert!(fixed.starts_with(&section.expect.message_starts), "{fixed}");
    assert!(fixed.contains("lookup_asn") && fixed.contains("lookup_domain"), "{fixed}");

    for text in &section.texts {
        let err = client.lookup(text).await.expect_err(text);
        assert_eq!(err.kind().as_str(), section.expect.kind, "{text:?}");
        assert_eq!(err.retryable(), section.expect.retryable, "{text:?}");
        assert_eq!(err.message(), fixed, "{text:?}");
    }
    assert_eq!(stub.count(), section.expect.requests);
}

#[tokio::test]
async fn a_200_that_is_not_the_answer_is_a_retried_server_error() {
    let section = corpus::load().unreadable;
    assert!(!section.cases.is_empty() && !section.controls.is_empty(), "{}", section.why);
    let served = |text: &str| Route::json(section.status, text);

    for control in &section.controls {
        let stub = Stub::start([(format!("/{PROBE}"), served(&control.text))]).await;
        let client = stub.client().retries(0).build().expect("build");
        client.lookup(PROBE).await.unwrap_or_else(|e| panic!("{}: {e}", control.name));
    }
    let mut answered = Vec::new();
    for case in &section.cases {
        let stub = Stub::start([(format!("/{PROBE}"), served(&case.text))]).await;
        let client = stub.client().retries(0).build().expect("build");
        match client.lookup(PROBE).await {
            Ok(_) => answered.push(case.name.clone()),
            Err(err) => {
                assert_eq!(err.kind().as_str(), section.expect.kind, "{}: {err}", case.name);
                assert_eq!(err.retryable(), section.expect.retryable, "{}: {err}", case.name);
                assert_eq!(err.status(), Some(section.status), "{}", case.name);
            }
        }
    }
    assert!(answered.is_empty(), "read as answers: {answered:?}");
}

/// Every member of every served answer, at any depth, nulled one at a time.
/// Only IP Place's point may be `null`.
#[tokio::test]
async fn a_null_is_refused_in_every_member_at_every_depth() {
    const NULLABLE: [&str; 2] = ["/place/latitude", "/place/longitude"];
    let cases = corpus::load().lookup;
    let mut answered = Vec::new();
    let mut nulled = 0;
    for case in cases.iter().filter(|c| c.status == 200 && c.expect.raises.is_none()) {
        for pointer in pointers(&case.body) {
            let mut body = case.body.clone();
            *body.pointer_mut(&pointer).expect("its own pointer") = Value::Null;
            let path = match case.call.as_str() {
                "lookup" => format!("/{}", case.target.as_str().expect("an address")),
                "lookupAsn" => format!("/asn/{}", case.target),
                "lookupDomain" => format!("/domain/{}", case.target.as_str().expect("a domain")),
                other => panic!("the corpus calls {other}"),
            };
            let stub = Stub::start([(path, Route::ok(body.to_string()))]).await;
            let client = stub.client().retries(0).build().expect("build");
            let outcome = match case.call.as_str() {
                "lookup" => client.lookup(case.target.as_str().unwrap()).await.map(drop),
                "lookupAsn" => {
                    let asn = u32::try_from(case.target.as_u64().expect("an AS")).unwrap();
                    client.lookup_asn(asn).await.map(drop)
                }
                _ => client.lookup_domain(case.target.as_str().unwrap()).await.map(drop),
            };
            nulled += 1;
            match outcome {
                Ok(()) if NULLABLE.contains(&pointer.as_str()) => {}
                Ok(()) => answered.push(format!("{} {pointer}", case.name)),
                Err(err) => {
                    assert!(!NULLABLE.contains(&pointer.as_str()), "{pointer}: {err}");
                    assert_eq!(err.kind().as_str(), "server_error", "{pointer}: {err}");
                }
            }
        }
    }
    assert!(nulled > 100, "nulled only {nulled} members");
    assert!(answered.is_empty(), "a null read as an answer: {answered:?}");
}

/// The JSON pointer of every value below the top one.
fn pointers(value: &Value) -> Vec<String> {
    let children: Vec<(String, &Value)> = match value {
        Value::Object(members) => members
            .iter()
            .map(|(name, child)| (name.replace('~', "~0").replace('/', "~1"), child))
            .collect(),
        Value::Array(items) => {
            items.iter().enumerate().map(|(i, child)| (i.to_string(), child)).collect()
        }
        _ => Vec::new(),
    };
    let mut out = Vec::new();
    for (name, child) in children {
        out.push(format!("/{name}"));
        out.extend(pointers(child).into_iter().map(|below| format!("/{name}{below}")));
    }
    out
}

#[tokio::test]
async fn retry_after_is_read_as_the_corpus_says() {
    let section = corpus::load().retry_after;
    assert!(!section.cases.is_empty(), "{}", section.why);
    for case in &section.cases {
        let route = Route::json(section.status, section.body.to_string())
            .header("Retry-After", &case.value);
        let stub = Stub::start([(format!("/{PROBE}"), route)]).await;
        let client = stub.client().retries(1).build().expect("build");

        let started = std::time::Instant::now();
        let outcome = tokio::time::timeout(Duration::from_secs(10), client.lookup(PROBE)).await;
        let err = outcome.expect("slept as given").expect_err(&case.value);
        let waited = started.elapsed();

        let (kind, requests) = match case.expect.as_str() {
            "wait" | "backoff" => ("rate_limited", 2),
            "quota" => ("quota_exceeded", 1),
            other => panic!("the corpus expects {other}"),
        };
        assert_eq!(err.kind().as_str(), kind, "{:?}", case.value);
        assert_eq!(stub.count(), requests, "{:?}", case.value);
        if case.expect == "backoff" {
            // The first backoff is 250 ms.
            assert!(waited >= Duration::from_millis(250), "{:?}: {waited:?}", case.value);
        }
    }
}
