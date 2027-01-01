// The middleware half of the shared conformance corpus, which every framework
// middleware in every language asserts, plus the Rust-specific parts of it.
//
// The framework-shaped half - extractors, a tower Layer - is asserted in the
// adapter crate against a real server. What is here is everything a framework
// cannot change.

mod support;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use internetdata::ErrorKind;
use internetdata::middleware::{
    Bound, Condition, ConditionError, Core, IpSelector, OnMissingField, Options, RequestView,
    Value, from_json, header, xff,
};
use serde_json::json;
use support::{Route, Stub, answer_value, corpus};

const PUBLIC_IP: &str = "45.83.91.1";

/// The least a framework can offer, so the core is exercised without one.
struct Req {
    ip: Option<String>,
    headers: Vec<(String, String)>,
}

impl Req {
    fn from(ip: &str) -> Self {
        Self { ip: Some(ip.to_owned()), headers: Vec::new() }
    }

    fn nowhere() -> Self {
        Self { ip: None, headers: Vec::new() }
    }

    fn with(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_ascii_lowercase(), value.to_owned()));
        self
    }

    fn view<T>(&self, body: impl FnOnce(&RequestView<'_>) -> T) -> T {
        let header = |name: &str| {
            let wanted = name.to_ascii_lowercase();
            self.headers.iter().find(|(k, _)| *k == wanted).map(|(_, v)| v.clone())
        };
        let framework_ip = || self.ip.clone();
        body(&RequestView { header: &header, framework_ip: &framework_ip })
    }

    // A view borrows this request, so the future has to be awaited while the
    // view is still alive - which a closure returning one cannot express.
    async fn evaluate(
        &self,
        core: &Core,
    ) -> Result<internetdata::middleware::Lookup, ConditionError> {
        let header = |name: &str| {
            let wanted = name.to_ascii_lowercase();
            self.headers.iter().find(|(k, _)| *k == wanted).map(|(_, v)| v.clone())
        };
        let framework_ip = || self.ip.clone();
        core.evaluate(&RequestView { header: &header, framework_ip: &framework_ip }).await
    }
}

fn warnings() -> (Arc<Mutex<Vec<String>>>, internetdata::middleware::Warn) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    (seen, Arc::new(move |m: &str| sink.lock().unwrap().push(m.to_owned())))
}

async fn serving(stub: &Stub, options: Options) -> Core {
    Core::new(options.client(stub.client().no_cache().retries(0).build().expect("build")))
        .expect("core")
}

// A served answer carries every member the spec requires, so a test's own members
// go over the basics' answer rather than standing alone.
fn answer(ip: &str, body: serde_json::Value) -> (String, Route) {
    let mut merged = answer_value(ip);
    for (k, v) in body.as_object().expect("an object") {
        merged[k] = v.clone();
    }
    (format!("/{ip}"), Route::ok(merged.to_string()))
}

#[tokio::test]
async fn corpus_conditions() {
    for case in corpus::load().middleware.conditions {
        let ip = case.bogon.clone().unwrap_or_else(|| {
            case.body.as_ref().expect("a body")["ip"].as_str().expect("an ip").to_owned()
        });
        let routes = match (&case.bogon, &case.body) {
            // Answered locally, so this needs no route and pins the synthesized
            // shape rather than a fixture's idea of it.
            (Some(_), _) => vec![],
            (None, body) => {
                let mut served = body.clone().expect("a body");
                served.as_object_mut().expect("an object").remove("ip");
                vec![answer(&ip, served)]
            }
        };
        let stub = Stub::start(routes).await;
        let (seen, warn) = warnings();
        let core = serving(
            &stub,
            Options::new()
                .block_condition(from_json(&case.condition).expect("a readable condition"))
                .ip_selector({
                    let ip = ip.clone();
                    Arc::new(move |_: &RequestView<'_>| Some(ip.clone())) as IpSelector
                })
                .on_warn(warn),
        )
        .await;

        let found = Req::nowhere().evaluate(&core).await.expect("evaluate");

        assert_eq!(found.blocked, case.expect.blocked, "{}: {}", case.name, case.why);
        let reported: Vec<String> = seen
            .lock()
            .unwrap()
            .iter()
            .filter(|w| w.contains("does not include"))
            .cloned()
            .collect();
        assert_eq!(
            reported.len(),
            usize::from(!case.expect.missing.is_empty()),
            "{}: {}",
            case.name,
            case.why
        );
        // The members the warning names are exactly the expected ones: a path
        // that merely contains one of them (`company.type` for `company`) is
        // another member reported.
        if let Some(warning) = reported.first() {
            let listed = warning
                .split("block_condition names ")
                .nth(1)
                .and_then(|rest| rest.split(", which your plan").next())
                .unwrap_or_else(|| panic!("{}: no listing in {warning}", case.name));
            let mut named: Vec<&str> = listed.split(", ").collect();
            let mut expected: Vec<&str> = case.expect.missing.iter().map(String::as_str).collect();
            named.sort_unstable();
            expected.sort_unstable();
            assert_eq!(named, expected, "{}: {}", case.name, case.why);
        }
    }
}

#[test]
fn an_empty_block_condition_list_is_refused_but_omitting_it_is_valid() {
    let options = || Options::new().api_key("key");
    Core::new(options()).expect("no condition means enrichment only");
    let Err(error) = Core::new(options().block_condition(Vec::<Condition>::new())) else {
        panic!("an empty block condition list would let every request through");
    };
    assert!(matches!(error, internetdata::Error::Config(_)));
    assert!(error.to_string().contains("empty"), "{error}");
}

#[test]
fn corpus_refuses_a_condition_that_constrains_nothing() {
    for case in corpus::load().middleware.invalid_conditions {
        let condition = from_json(&case.condition).expect("a readable condition");
        let Err(error) = Core::new(Options::new().block_condition(condition)) else {
            panic!("{}: accepted a condition that constrains nothing ({})", case.name, case.why);
        };
        assert!(error.to_string().contains("constrains nothing"), "{}", case.why);
    }
}

/// A bound or a number that is NaN equals nothing, so a block condition holding one never
/// fires: it is refused when the middleware is built, wherever the term sits.
#[test]
fn a_block_condition_holding_a_nan_is_refused_when_it_is_built() {
    let hits = |bound: Bound| Condition::from([("resproxy", Condition::from([("hits", bound)]))]);
    let number = |bound: Bound| Condition::from([("asn", Condition::from([("asn", bound)]))]);
    let refused = [
        ("a NaN gte", hits(Bound::gte(f64::NAN))),
        ("a NaN lt", hits(Bound::lt(f64::NAN))),
        ("a NaN gt on an AS number", number(Bound::gt(f64::NAN))),
        ("a NaN lte on an AS number", number(Bound::lte(f64::NAN))),
        ("a NaN beside a number", hits(Bound::gte(5.0).and_lte(f64::NAN))),
        ("a NaN number term", Condition::from([("country", f64::NAN)])),
        ("an infinite number term", Condition::from([("country", f64::INFINITY)])),
        ("a NaN inside an any-of", Condition::from([("country", vec![1.0, f64::NAN])])),
        (
            "a NaN bound inside an any-of",
            Condition::from([("resproxy", vec![Bound::gte(1.0), Bound::gt(f64::NAN)])]),
        ),
    ];
    for (what, condition) in refused {
        let Err(error) = Core::new(Options::new().block_condition(vec![condition])) else {
            panic!("{what}: built");
        };
        assert!(error.to_string().contains("NaN"), "{what}: {error}");
    }
    // One in a list of conditions refuses the list.
    let listed = vec![Condition::from([("is_vpn", true)]), hits(Bound::gte(f64::NAN))];
    assert!(Core::new(Options::new().block_condition(listed)).is_err());

    // An infinite bound compares, and a finite policy builds.
    let built = Core::new(Options::new().block_condition(vec![
        hits(Bound::gt(f64::NEG_INFINITY).and_lt(f64::INFINITY)),
        number(Bound::gte(64512.0)),
        Condition::from([("country", vec!["US", "CA"])]),
        Condition::from([("is_vpn", true)]),
    ]));
    assert!(built.is_ok(), "{:?}", built.err());
}

#[tokio::test]
async fn enriches_without_blocking_when_no_condition_is_configured() {
    let stub = Stub::start([answer(PUBLIC_IP, json!({ "is_vpn": true }))]).await;
    let core = serving(&stub, Options::new()).await;

    let found = Req::from(PUBLIC_IP).evaluate(&core).await.expect("evaluate");

    assert!(!found.blocked);
    let result = found.result.expect("a result");
    assert_eq!(result.is_vpn, Some(true));
    assert_eq!(result.location.country, "AT");
    assert_eq!(found.ip.as_deref(), Some(PUBLIC_IP));
}

/// An upper bound is met by a zero, so only it tells an absent member from its
/// zero value: the basics' answer carries no latitude and no resproxy.
#[tokio::test]
async fn an_upper_bound_on_a_member_the_answer_does_not_carry_never_matches() {
    let stub = Stub::start([answer(PUBLIC_IP, json!({}))]).await;
    for condition in [
        Condition::from([("location", Condition::from([("latitude", Bound::lt(90.0))]))]),
        Condition::from([("resproxy", Condition::from([("hits", Bound::lte(7.0))]))]),
        Condition::from([("is_hosting", vec![true, false])]),
    ] {
        let core = serving(&stub, Options::new().block_condition(vec![condition.clone()])).await;
        let found = Req::from(PUBLIC_IP).evaluate(&core).await.expect("evaluate");
        assert!(!found.blocked, "{condition:?} matched a member the answer does not carry");
    }
}

#[tokio::test]
async fn a_condition_reaches_the_evidence_fields() {
    let stub = Stub::start([answer(
        PUBLIC_IP,
        json!({ "is_vpn": true, "vpn": { "provider": "MULLVAD" } }),
    )])
    .await;
    let other = serving(
        &stub,
        Options::new().block_condition(vec![Condition::from([(
            "vpn",
            Condition::from([("provider", "nordvpn")]),
        )])]),
    )
    .await;
    assert!(
        !Req::from(PUBLIC_IP).evaluate(&other).await.expect("evaluate").blocked,
        "a different provider must not match"
    );

    let cased = serving(
        &stub,
        Options::new().block_condition(vec![Condition::from([(
            "vpn",
            Condition::from([("provider", "mullvad")]),
        )])]),
    )
    .await;
    assert!(
        Req::from(PUBLIC_IP).evaluate(&cased).await.expect("evaluate").blocked,
        "a provider must compare without case"
    );
}

/// A paid answer serves `is_bot`, so a condition on it blocks a bot's address
/// and lets any other through.
#[tokio::test]
async fn a_condition_on_is_bot_blocks_a_bots_address() {
    const BOT_IP: &str = "66.249.66.1";
    let stub = Stub::start([
        answer(BOT_IP, json!({ "is_bot": true })),
        answer(PUBLIC_IP, json!({ "is_bot": false })),
    ])
    .await;
    let core =
        serving(&stub, Options::new().block_condition(vec![Condition::from([("is_bot", true)])]))
            .await;
    assert!(
        Req::from(BOT_IP).evaluate(&core).await.expect("evaluate").blocked,
        "a bot's address must be blocked"
    );
    assert!(
        !Req::from(PUBLIC_IP).evaluate(&core).await.expect("evaluate").blocked,
        "an address no bot uses must pass"
    );
}

/// A paid answer serves `is_ispproxy`, so a condition on it blocks an ISP
/// proxy's address and lets a served false through, and on a free key's answer,
/// which lacks it, is a plan gap rather than a false: it never matches, fails
/// under `Fail`, and warns once under `Warn`.
#[tokio::test]
async fn a_condition_on_is_ispproxy_blocks_an_isp_proxy_and_reports_the_plan_gap_on_the_basics() {
    const ISP_IP: &str = "45.83.91.7";
    let stub = Stub::start([
        answer(ISP_IP, json!({ "is_ispproxy": true, "ispproxy": { "confidence": "medium" } })),
        answer(PUBLIC_IP, json!({ "is_ispproxy": false, "ispproxy": {} })),
        answer("45.83.91.8", json!({})),
    ])
    .await;
    let (seen, warn) = warnings();
    let core = |on: OnMissingField| {
        let client = stub.client().retries(0).build().expect("build");
        Core::new(
            Options::new()
                .client(client)
                .block_condition(vec![Condition::from([("is_ispproxy", true)])])
                .on_missing_field(on)
                .on_warn(warn.clone()),
        )
        .expect("core")
    };

    let strict = core(OnMissingField::Fail);
    assert!(
        Req::from(ISP_IP).evaluate(&strict).await.expect("evaluate").blocked,
        "an ISP proxy's address must be blocked"
    );
    assert!(
        !Req::from(PUBLIC_IP).evaluate(&strict).await.expect("evaluate").blocked,
        "a served false must pass"
    );
    let err = Req::from("45.83.91.8").evaluate(&strict).await.expect_err("a plan gap");
    assert!(err.to_string().contains("is_ispproxy"), "{err}");

    let lenient = core(OnMissingField::Warn);
    let found = Req::from("45.83.91.8").evaluate(&lenient).await.expect("evaluate");
    assert!(!found.blocked, "a flag the plan lacks never matches");
    assert_eq!(seen.lock().unwrap().len(), 1, "warned once");
}

/// A paid answer serves `is_place` and `place`, so a condition on the flag or on
/// the place's category blocks an address in that place from a public peer and
/// lets a served false through, and on a free key's answer, which lacks both, is
/// a plan gap rather than a false.
#[tokio::test]
async fn a_condition_on_is_place_or_the_places_category_blocks_that_place() {
    const AIRPORT_IP: &str = "45.83.91.7";
    const HOTEL_IP: &str = "45.83.91.9";
    let stub = Stub::start([
        answer(AIRPORT_IP, json!({ "is_place": true, "place": { "category": "airport" } })),
        answer(HOTEL_IP, json!({ "is_place": true, "place": { "category": "hotel" } })),
        answer(PUBLIC_IP, json!({ "is_place": false, "place": {} })),
        answer("45.83.91.8", json!({})),
    ])
    .await;
    let (seen, warn) = warnings();
    let core = |condition: Condition, on: OnMissingField| {
        let client = stub.client().retries(0).build().expect("build");
        Core::new(
            Options::new()
                .client(client)
                .block_condition(vec![condition])
                .on_missing_field(on)
                .on_warn(warn.clone()),
        )
        .expect("core")
    };

    let by_flag = core(Condition::from([("is_place", true)]), OnMissingField::Fail);
    for ip in [AIRPORT_IP, HOTEL_IP] {
        assert!(
            Req::from(ip).evaluate(&by_flag).await.expect("evaluate").blocked,
            "{ip} is in a place"
        );
    }
    assert!(
        !Req::from(PUBLIC_IP).evaluate(&by_flag).await.expect("evaluate").blocked,
        "a served false must pass"
    );
    let err = Req::from("45.83.91.8").evaluate(&by_flag).await.expect_err("a plan gap");
    assert!(err.to_string().contains("is_place"), "{err}");

    let place =
        |category: &str| Condition::from([("place", Condition::from([("category", category)]))]);
    let by_category = core(place("airport"), OnMissingField::Fail);
    assert!(
        Req::from(AIRPORT_IP).evaluate(&by_category).await.expect("evaluate").blocked,
        "an airport's address must be blocked"
    );
    assert!(
        !Req::from(HOTEL_IP).evaluate(&by_category).await.expect("evaluate").blocked,
        "a hotel's address is no airport"
    );
    assert!(
        !Req::from(PUBLIC_IP).evaluate(&by_category).await.expect("evaluate").blocked,
        "no place matches no category"
    );

    let lenient = core(Condition::from([("is_place", true)]), OnMissingField::Warn);
    let found = Req::from("45.83.91.8").evaluate(&lenient).await.expect("evaluate");
    assert!(!found.blocked, "a flag the plan lacks never matches");
    assert_eq!(seen.lock().unwrap().len(), 1, "warned once");
}

// The eight flags a paid plan or a free key's full answers serve and the basics
// do not: held at their public `bool` until the next major, which reads an
// absent one false.
const PAID_FLAGS: [&str; 8] = [
    "is_bot",
    "is_carrier",
    "is_satellite",
    "is_ssh",
    "is_smtp",
    "is_web",
    "is_dns_resolver",
    "is_bittorrent",
];

/// The core reads the wire, never the held false: on a basics answer a
/// condition on one of the eight is a plan gap, on the first request and from the
/// cache, and a flag the answer serves is judged as served, false included.
#[tokio::test]
async fn a_condition_on_a_paid_flag_reports_the_plan_gap_on_the_basics() {
    for flag in PAID_FLAGS {
        let stub = Stub::start([
            answer(PUBLIC_IP, json!({})),
            answer("66.249.66.1", json!({ flag: true })),
            answer("66.249.66.2", json!({ flag: false })),
        ])
        .await;
        let (seen, warn) = warnings();
        let core = |on: OnMissingField| {
            let client = stub.client().retries(0).build().expect("build");
            Core::new(
                Options::new()
                    .client(client)
                    .block_condition(vec![Condition::from([(flag, true)])])
                    .on_missing_field(on)
                    .on_warn(warn.clone()),
            )
            .expect("core")
        };

        let strict = core(OnMissingField::Fail);
        for round in ["first", "cached"] {
            let err = Req::from(PUBLIC_IP).evaluate(&strict).await.expect_err(round);
            assert!(err.to_string().contains(flag), "{flag}, {round}: {err}");
        }
        assert_eq!(stub.count(), 1, "{flag}: the second request was not a cache hit");

        let lenient = core(OnMissingField::Warn);
        for _ in 0..2 {
            let found = Req::from(PUBLIC_IP).evaluate(&lenient).await.expect("evaluate");
            assert!(!found.blocked, "{flag}: a flag the plan lacks never matches");
        }
        assert_eq!(seen.lock().unwrap().len(), 1, "{flag}: warned once");

        assert!(Req::from("66.249.66.1").evaluate(&strict).await.expect("evaluate").blocked);
        let unflagged = Req::from("66.249.66.2").evaluate(&strict).await.expect("a served false");
        assert!(!unflagged.blocked, "{flag}: a served false is judged as served");
    }
}

/// The network's type is a paid plan's, held `String` and read empty when it is
/// absent: the core reads the wire, so on a basics answer a condition on it
/// is a plan gap named by its path, on the first request and from the cache, and
/// a type the answer serves is judged as served.
#[tokio::test]
async fn a_condition_on_the_networks_type_reports_the_plan_gap_on_the_basics() {
    let stub = Stub::start([
        answer(PUBLIC_IP, json!({})),
        answer(
            "66.249.66.1",
            json!({ "asn": { "asn": 9009, "name": "M247 Europe SRL",
            "domain": "m247global.com", "type": "hosting", "prefix": "146.70.116.0/24",
            "country": "RO", "rpki_status": "valid" } }),
        ),
        answer(
            "66.249.66.2",
            json!({ "asn": { "asn": 9009, "name": "M247 Europe SRL",
            "domain": "m247global.com", "type": "isp", "prefix": "146.70.116.0/24",
            "country": "RO", "rpki_status": "valid" } }),
        ),
    ])
    .await;
    let (seen, warn) = warnings();
    let core = |on: OnMissingField| {
        let client = stub.client().retries(0).build().expect("build");
        Core::new(
            Options::new()
                .client(client)
                .block_condition(vec![Condition::from([(
                    "asn",
                    Condition::from([("type", "hosting")]),
                )])])
                .on_missing_field(on)
                .on_warn(warn.clone()),
        )
        .expect("core")
    };

    let strict = core(OnMissingField::Fail);
    for round in ["first", "cached"] {
        let err = Req::from(PUBLIC_IP).evaluate(&strict).await.expect_err(round);
        assert!(err.to_string().contains("asn.type"), "{round}: {err}");
    }
    assert_eq!(stub.count(), 1, "the second request was not a cache hit");

    let lenient = core(OnMissingField::Warn);
    for _ in 0..2 {
        let found = Req::from(PUBLIC_IP).evaluate(&lenient).await.expect("evaluate");
        assert!(!found.blocked, "a type the plan lacks never matches");
    }
    assert_eq!(seen.lock().unwrap().len(), 1, "warned once");

    assert!(Req::from("66.249.66.1").evaluate(&strict).await.expect("evaluate").blocked);
    let other = Req::from("66.249.66.2").evaluate(&strict).await.expect("a served type");
    assert!(!other.blocked, "another served type is judged as served");
}

/// The company and the abuse contact are a paid plan's and a free key's full
/// answers', held as empty objects and read from the wire: on a basics answer a
/// condition on a term inside one reports the OBJECT's name, never the term's
/// path, on the first request and from the cache, and never matches; an answer
/// that serves the object is judged as served.
#[tokio::test]
async fn a_condition_inside_company_or_abuse_reports_the_object_on_the_basics() {
    let served = [
        (
            "company",
            "type",
            "hosting",
            json!({ "name": "M247", "domain": "m247.ro", "type": "hosting" }),
            json!({ "name": "Acme", "domain": "acme.example", "type": "business" }),
        ),
        (
            "abuse",
            "name",
            "Abuse Desk",
            json!({ "email": "abuse@m247.ro", "name": "Abuse Desk" }),
            json!({ "email": "abuse@acme.example", "name": "Someone Else" }),
        ),
    ];
    for (object, term, want, matching, other) in served {
        let stub = Stub::start([
            answer(PUBLIC_IP, json!({})),
            answer("66.249.66.1", json!({ object: matching })),
            answer("66.249.66.2", json!({ object: other })),
        ])
        .await;
        let (seen, warn) = warnings();
        let core = |on: OnMissingField| {
            let client = stub.client().retries(0).build().expect("build");
            Core::new(
                Options::new()
                    .client(client)
                    .block_condition(vec![Condition::from([(
                        object,
                        Condition::from([(term, want)]),
                    )])])
                    .on_missing_field(on)
                    .on_warn(warn.clone()),
            )
            .expect("core")
        };

        let strict = core(OnMissingField::Fail);
        for round in ["first", "cached"] {
            let err = Req::from(PUBLIC_IP).evaluate(&strict).await.expect_err(round);
            let message = err.to_string();
            assert!(message.contains(&format!("names {object},")), "{object}, {round}: {message}");
            assert!(!message.contains(&format!("{object}.{term}")), "{object}, {round}: {message}");
        }
        assert_eq!(stub.count(), 1, "{object}: the second request was not a cache hit");

        let lenient = core(OnMissingField::Warn);
        for _ in 0..2 {
            let found = Req::from(PUBLIC_IP).evaluate(&lenient).await.expect("evaluate");
            assert!(!found.blocked, "{object}: an object the answer lacks never matches");
        }
        assert_eq!(seen.lock().unwrap().len(), 1, "{object}: warned once");

        assert!(Req::from("66.249.66.1").evaluate(&strict).await.expect("evaluate").blocked);
        let unmatched = Req::from("66.249.66.2").evaluate(&strict).await.expect("a served object");
        assert!(!unmatched.blocked, "{object}: another served object is judged as served");
    }
}

#[tokio::test]
async fn a_bound_reaches_the_numeric_evidence() {
    let stub =
        Stub::start([answer(PUBLIC_IP, json!({ "is_vpn": false, "resproxy": { "hits": 7 } }))])
            .await;
    for (bound, want) in [(Bound::gte(5.0), true), (Bound::gte(5.0).and_lt(7.0), false)] {
        let core = serving(
            &stub,
            Options::new().block_condition(vec![Condition::from([(
                "resproxy",
                Condition::from([("hits", bound)]),
            )])]),
        )
        .await;
        assert_eq!(
            Req::from(PUBLIC_IP).evaluate(&core).await.expect("evaluate").blocked,
            want,
            "every bound given must hold"
        );
    }
}

#[tokio::test]
async fn fails_open_on_a_lookup_error_and_closed_only_when_asked() {
    let stub =
        Stub::start([(format!("/{PUBLIC_IP}"), Route::json(500, r#"{"error":"boom"}"#))]).await;

    let opened =
        serving(&stub, Options::new().block_condition(vec![Condition::from([("is_vpn", true)])]))
            .await;
    let found = Req::from(PUBLIC_IP).evaluate(&opened).await.expect("evaluate");
    assert!(!found.blocked);
    assert!(found.error.is_some());
    assert!(found.result.is_none());

    let closed = serving(
        &stub,
        Options::new().block_condition(vec![Condition::from([("is_vpn", true)])]).fail_closed(true),
    )
    .await;
    assert!(Req::from(PUBLIC_IP).evaluate(&closed).await.expect("evaluate").blocked);
}

/// A capped answer is a failed lookup to a middleware: nothing is attached, the
/// request goes on (or is refused under `fail_closed`), and the error is logged
/// at error level naming `quota_exceeded`, once however many requests fail open.
#[tokio::test]
async fn a_capped_lookup_fails_open_with_nothing_attached_and_logs_once() {
    let case = corpus::load().middleware.capped;
    assert_eq!(case.expect.log.level, "error");
    assert_eq!(case.expect.log.at_most_per_seconds, 60);
    assert!(!case.expect.attached, "{}", case.why);
    assert_eq!(
        (case.expect.fail_open.as_str(), case.expect.fail_closed.as_str()),
        ("next", "refuse")
    );
    let ip = case.body["ip"].as_str().expect("an ip").to_owned();
    let stub = Stub::start([(format!("/{ip}"), Route::ok(case.body.to_string()))]).await;

    for fail_closed in [false, true] {
        let (warned, warn) = warnings();
        let (errors, log) = warnings();
        let core = serving(
            &stub,
            Options::new()
                .block_condition(vec![Condition::from([("is_vpn", true)])])
                .fail_closed(fail_closed)
                .on_warn(warn)
                .on_error(log),
        )
        .await;

        for request in 0..5 {
            let found = Req::from(&ip).evaluate(&core).await.expect("evaluate");

            assert!(found.result.is_none(), "request {request}: a capped answer was attached");
            assert_eq!(found.blocked, fail_closed, "request {request}: fail_closed {fail_closed}");
            let error = found.error.expect("the lookup failed");
            assert_eq!(error.kind(), ErrorKind::QuotaExceeded);
            assert!(error.capped().is_some(), "the error carries the answer");
        }

        let errors = errors.lock().unwrap();
        assert_eq!(errors.len(), 1, "one log however many requests failed: {errors:?}");
        assert!(errors[0].contains(&case.expect.log.names), "{}", errors[0]);
        assert!(warned.lock().unwrap().is_empty(), "the log is no warning: {warned:?}");
    }
}

/// A spent quota is a `429` with no `Retry-After` and no answer: the same failed
/// lookup as a capped one, so it fails open and `fail_closed` refuses it, and it
/// is logged as an error naming `quota_exceeded` once however many requests it
/// refuses, on the one limit a capped answer shares. A failure that is not a
/// spent quota writes no such line.
#[tokio::test]
async fn a_spent_quota_is_a_failed_lookup_logged_once_a_minute() {
    let case = corpus::load().middleware.quota_spent;
    assert_eq!(case.status, 429, "{}", case.why);
    assert!(case.headers.is_empty(), "a spent quota carries no Retry-After");
    assert_eq!(case.expect.log.level, "error");
    assert_eq!(case.expect.log.at_most_per_seconds, 60);
    let condition = || from_json(&case.condition).expect("a readable condition");
    let spent = || {
        let mut route = Route::json(case.status, case.body.to_string());
        for (name, value) in &case.headers {
            route = route.header(name, value);
        }
        route
    };

    for (fail_closed, outcome) in
        [(false, &case.expect.fail_open), (true, &case.expect.fail_closed)]
    {
        let stub = Stub::start([(format!("/{PUBLIC_IP}"), spent())]).await;
        let (errors, on_error) = warnings();
        let (warned, on_warn) = warnings();
        let core = serving(
            &stub,
            Options::new()
                .block_condition(condition())
                .fail_closed(fail_closed)
                .on_error(on_error)
                .on_warn(on_warn),
        )
        .await;

        for request in 0..3 {
            let found = Req::from(PUBLIC_IP).evaluate(&core).await.expect("evaluate");

            assert_eq!(!found.blocked, outcome.passes, "fail_closed {fail_closed}, {request}");
            assert!(found.result.is_none(), "nothing is attached to a spent quota");
            if let Some(attached) = outcome.attached {
                assert_eq!(attached, found.result.is_some(), "attached, as the corpus says");
            }
            let error = found.error.expect("a spent quota is a failed lookup");
            assert_eq!(error.kind(), ErrorKind::QuotaExceeded);
            assert_eq!(error.status(), Some(429));
            assert!(error.capped().is_none(), "a spent quota has no answer to carry");
            assert!(error.retry_after().is_none());
        }
        assert_eq!(stub.count(), 3, "a spent quota is never retried");
        let errors = errors.lock().unwrap();
        assert_eq!(errors.len(), 1, "once a minute, not once a request: {errors:?}");
        assert!(errors[0].contains(&case.expect.log.names), "naming quota_exceeded: {}", errors[0]);
        assert!(
            errors[0].contains(case.body["error"].as_str().expect("the API's message")),
            "saying what the API said: {}",
            errors[0]
        );
        assert!(warned.lock().unwrap().is_empty(), "no condition was evaluated: {warned:?}");
    }

    // A capped answer and a spent quota are one limit: one line a minute between them.
    let capped = json!({ "is_vpn": true, "cap_reached": true });
    let stub =
        Stub::start([answer("45.83.91.2", capped), (format!("/{PUBLIC_IP}"), spent())]).await;
    let (errors, on_error) = warnings();
    let core = serving(&stub, Options::new().block_condition(condition()).on_error(on_error)).await;
    for ip in ["45.83.91.2", PUBLIC_IP, "45.83.91.2", PUBLIC_IP] {
        Req::from(ip).evaluate(&core).await.expect("evaluate");
    }
    assert_eq!(errors.lock().unwrap().len(), 1, "the capped and the spent share a minute");

    // Not a spent quota: a rate limit (a 429 with Retry-After), an outage and an
    // unreadable answer each fail the lookup open, and none writes the line.
    for (what, route) in [
        ("a rate limit", Route::json(429, case.body.to_string()).header("Retry-After", "1")),
        ("a server error", Route::json(500, r#"{"error":"down"}"#)),
        ("an unavailable API", Route::json(503, r#"{"error":"down"}"#)),
        ("an unreadable answer", Route::ok("not json")),
    ] {
        let stub = Stub::start([(format!("/{PUBLIC_IP}"), route)]).await;
        let (errors, on_error) = warnings();
        let core =
            serving(&stub, Options::new().block_condition(condition()).on_error(on_error)).await;
        let found = Req::from(PUBLIC_IP).evaluate(&core).await.expect("evaluate");
        let error = found.error.unwrap_or_else(|| panic!("{what} failed the lookup"));
        assert_ne!(error.kind(), ErrorKind::QuotaExceeded, "{what}: {error}");
        assert!(!found.blocked, "{what} fails open");
        assert!(errors.lock().unwrap().is_empty(), "{what} writes no quota line");
    }
}

/// A request path cannot wait out a stalled lookup. The client the core builds
/// has to carry the middleware's timeout, not the SDK's 30 second default.
#[tokio::test]
async fn a_stalled_lookup_is_cut_off_at_the_middleware_timeout() {
    let stub = Stub::start_with_delay(
        [answer(PUBLIC_IP, json!({"is_vpn": false}))],
        Duration::from_secs(60),
    )
    .await;
    let core =
        Core::new(Options::new().base_url(&stub.base_url).timeout(Duration::from_millis(150)))
            .expect("core");

    let start = Instant::now();
    let found = Req::from(PUBLIC_IP).evaluate(&core).await.expect("evaluate");

    assert!(start.elapsed() < Duration::from_secs(5), "waited {:?}", start.elapsed());
    assert!(found.error.is_some(), "a lookup that timed out must say so");
    assert!(!found.blocked, "a timed out lookup fails open");
}

/// The line each kind of failed lookup writes, and where: `error` through
/// `on_error`, `warn` through `on_warn`.
fn failed_line(level: &str, kind: &str, fail_closed: bool) -> String {
    let outcome = if fail_closed { "refused" } else { "let through" };
    if kind == "bad_request" {
        format!(
            "a lookup raised {kind} (HTTP 404): the base URL names no lookup API, so requests \
             are not being checked. This one was {outcome}, with nothing attached. Check the \
             base URL (logged at most once a minute)."
        )
    } else if level == "error" {
        format!(
            "a lookup raised {kind}: the API refused this API key, so requests are not being \
             checked. This one was {outcome}, with nothing attached. Set a key that works \
             (logged at most once a minute)."
        )
    } else {
        format!(
            "a lookup raised {kind}, so this request was {outcome} without being checked \
             (logged at most once a minute)."
        )
    }
}

fn refusing(status: u16, headers: &[(&str, &str)], body: &serde_json::Value) -> Route {
    let route = Route::json(status, body.to_string());
    headers.iter().fold(route, |route, (name, value)| route.header(name, value))
}

#[test]
fn a_refused_condition_names_the_crate_once() {
    let options = Options::new().api_key("key").block_condition(vec![Condition::new()]);
    let Err(err) = Core::new(options) else { panic!("an empty condition was built") };
    let message = err.to_string();
    assert_eq!(message.matches("internetdata:").count(), 1, "{message}");
    assert!(message.starts_with("internetdata: block condition"), "{message}");
}

#[tokio::test]
async fn corpus_a_failed_lookup_is_said_once_a_minute() {
    let failed = corpus::load().middleware.failed_lookups;
    assert!(!failed.cases.is_empty(), "{}", failed.why);
    let condition = || from_json(&failed.condition).expect("a readable condition");

    for case in &failed.cases {
        for (fail_closed, outcome) in
            [(false, &failed.expect.fail_open), (true, &failed.expect.fail_closed)]
        {
            let headers: Vec<(&str, &str)> =
                case.headers.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
            let route = refusing(case.status, &headers, &case.body);
            let stub = Stub::start([(format!("/{PUBLIC_IP}"), route)]).await;
            let (errors, on_error) = warnings();
            let (warned, on_warn) = warnings();
            let core = serving(
                &stub,
                Options::new()
                    .block_condition(condition())
                    .fail_closed(fail_closed)
                    .on_error(on_error)
                    .on_warn(on_warn),
            )
            .await;

            for _ in 0..3 {
                let found = Req::from(PUBLIC_IP).evaluate(&core).await.expect("evaluate");
                assert_eq!(found.blocked, !outcome.passes, "{}", case.name);
                assert!(found.result.is_none(), "{}: nothing is attached", case.name);
            }

            let (errors, warned) = (errors.lock().unwrap().clone(), warned.lock().unwrap().clone());
            match &case.log {
                None => {
                    assert_eq!((errors.len(), warned.len()), (0, 0), "{}", case.name);
                }
                Some(log) => {
                    assert_eq!(log.at_most_per_seconds, 60, "{}", case.name);
                    let line = failed_line(&log.level, &log.names, fail_closed);
                    let (said, silent) =
                        if log.level == "error" { (errors, warned) } else { (warned, errors) };
                    assert_eq!(said, [line], "{}", case.name);
                    assert!(silent.is_empty(), "{}: {silent:?}", case.name);
                }
            }
        }
    }
}

#[tokio::test]
async fn a_lookup_that_reaches_nothing_is_warned_of() {
    let client = internetdata::Client::builder()
        .api_key("key")
        .base_url("http://127.0.0.1:9")
        .retries(0)
        .build()
        .expect("build");
    let (warned, on_warn) = warnings();
    let core = Core::new(Options::new().client(client).on_warn(on_warn)).expect("core");

    for _ in 0..3 {
        let found = Req::from(PUBLIC_IP).evaluate(&core).await.expect("evaluate");
        assert_eq!(found.error.expect("failed").kind(), ErrorKind::Network);
    }

    assert_eq!(*warned.lock().unwrap(), [failed_line("warn", "network", false)]);
}

/// A refused key, a passing failure and a spent quota each keep a minute of
/// their own, so one said does not silence the next. A base URL answering 404 is
/// said on the refused key's.
#[tokio::test]
async fn each_kind_of_failure_line_has_a_clock_of_its_own() {
    let spent = corpus::load().middleware.quota_spent;
    let stub = Stub::start([]).await;
    stub.sequence(
        format!("/{PUBLIC_IP}"),
        [
            Route::json(401, r#"{"error":"unknown API key"}"#),
            Route::json(404, r#"{"error":"not found"}"#),
            Route::json(503, r#"{"rc":"UNAVAILABLE"}"#),
            Route::json(spent.status, spent.body.to_string()),
        ],
    );
    let (errors, on_error) = warnings();
    let (warned, on_warn) = warnings();
    let core = serving(&stub, Options::new().on_error(on_error).on_warn(on_warn)).await;

    for _ in 0..4 {
        Req::from(PUBLIC_IP).evaluate(&core).await.expect("evaluate");
    }

    let errors = errors.lock().unwrap();
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert_eq!(errors[0], failed_line("error", "unauthorized", false));
    assert!(errors[1].contains("quota_exceeded"), "{}", errors[1]);
    assert_eq!(*warned.lock().unwrap(), [failed_line("warn", "server_error", false)]);
}

#[tokio::test]
async fn corpus_a_middleware_without_a_key_says_so_when_it_is_built() {
    let no_key = corpus::load().middleware.no_key;
    let built = |options: Options| {
        let (seen, on_warn) = warnings();
        Core::new(options.on_warn(on_warn)).expect("core");
        seen.lock().unwrap().clone()
    };

    for key in &no_key.keys {
        let options = key.iter().fold(Options::new(), |options, key| options.api_key(key));
        let said = built(options);
        assert_eq!(said.len(), no_key.warnings, "{key:?}: {}", no_key.why);
        assert_eq!(
            said[0],
            "no API key is set, so addresses are looked up on the small quota this server's \
             own address has, with the basic fields alone. Pass api_key, or a client of your \
             own: https://app.internetdata.io"
        );
        assert!(said[0].contains(&no_key.names), "{}", said[0]);
    }

    assert!(built(Options::new().api_key("key")).is_empty());
    let client = internetdata::Client::new().expect("a client of the caller's");
    assert!(built(Options::new().client(client)).is_empty(), "the caller's own to judge");
}

#[tokio::test]
async fn a_private_client_address_warns_once_and_never_reaches_the_network() {
    let stub = Stub::start([]).await;
    let (seen, warn) = warnings();
    let core = serving(
        &stub,
        Options::new().block_condition(vec![Condition::from([("is_vpn", true)])]).on_warn(warn),
    )
    .await;

    for _ in 0..2 {
        let found = Req::from("10.0.0.7").evaluate(&core).await.expect("evaluate");
        assert!(!found.blocked, "local development must not lock you out of your own app");
        assert!(found.result.expect("a result").is_bogon);
    }

    assert_eq!(stub.count(), 0, "a bogon is answered locally");
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1, "a misconfiguration is the same on every request");
    assert!(seen[0].contains("not a public address"));
    assert!(seen[0].contains("pass an ip_selector"), "{}", seen[0]);
    assert!(!seen[0].contains("trusted-proxy"), "a setting a framework may not have: {}", seen[0]);
}

#[tokio::test]
async fn corpus_non_public_client_addresses_warn_once_however_many() {
    let case = corpus::load().middleware.bogon_warning;
    let stub = Stub::start([answer(PUBLIC_IP, json!({ "is_vpn": false }))]).await;
    let (seen, warn) = warnings();
    let core = serving(
        &stub,
        Options::new()
            .block_condition(vec![Condition::from([("is_hosting", true)])])
            .ip_selector(header("X-Client-IP"))
            .on_warn(warn),
    )
    .await;

    for ip in &case.ips {
        let request = Req::nowhere().with("X-Client-IP", ip);
        let found = request.evaluate(&core).await.expect("evaluate");
        assert!(found.result.is_some_and(|result| result.is_bogon), "{ip}: {}", case.why);
    }
    assert_eq!(stub.count(), 0, "no lookup is sent: {}", case.why);
    {
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), case.warnings, "{}: {seen:?}", case.why);
        assert!(seen[0].contains(&case.ips[0]), "the first address is named: {}", seen[0]);
    }

    // A warning of another kind still comes out.
    Req::nowhere().with("X-Client-IP", PUBLIC_IP).evaluate(&core).await.expect("evaluate");
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), case.warnings + 1, "{seen:?}");
    assert!(seen[case.warnings].contains("is_hosting"), "{seen:?}");
}

// Any text may follow a zone's `%`, and a visitor can write the header it is in.
#[tokio::test]
async fn corpus_the_warning_of_a_zoned_address_leaves_its_zone_out() {
    let case = corpus::load().middleware.bogon_warning;
    let stub = Stub::start([]).await;
    let (seen, warn) = warnings();
    let core =
        serving(&stub, Options::new().ip_selector(header("X-Client-IP")).on_warn(warn)).await;

    let request = Req::nowhere().with("X-Client-IP", &case.zoned.ip);
    let found = request.evaluate(&core).await.expect("evaluate");

    assert_eq!(found.ip.as_deref(), Some(case.zoned.ip.as_str()), "the request keeps the text");
    let seen = seen.lock().unwrap();
    let named = format!("as {}, which is not a public address", case.zoned.names);
    assert!(seen.first().is_some_and(|warning| warning.contains(&named)), "{seen:?}");
    assert!(!seen[0].contains('%') && !seen[0].contains("forged"), "{:?}", seen[0]);
    assert!(!seen[0].chars().any(char::is_control), "{:?}", seen[0]);
}

#[tokio::test]
async fn each_member_the_plan_does_not_serve_is_named_once() {
    let other = "45.83.91.2";
    let stub = Stub::start([
        answer(PUBLIC_IP, json!({ "is_vpn": true })),
        answer(other, json!({ "is_hosting": false })),
    ])
    .await;
    let (seen, warn) = warnings();
    let core = serving(
        &stub,
        Options::new()
            .block_condition(vec![
                Condition::from([("is_hosting", true)]),
                Condition::from([("is_vpn", true)]),
            ])
            .on_warn(warn),
    )
    .await;

    for ip in [PUBLIC_IP, other, PUBLIC_IP, other, "10.0.0.1", "10.0.0.2"] {
        Req::from(ip).evaluate(&core).await.expect("evaluate");
    }

    let seen = seen.lock().unwrap();
    let gaps: Vec<&String> = seen.iter().filter(|w| w.contains("does not include")).collect();
    assert_eq!(gaps.len(), 2, "{seen:?}");
    assert!(gaps[0].contains("names is_hosting,"), "{seen:?}");
    assert!(gaps[1].contains("names is_vpn,"), "{seen:?}");
}

/// A bound written by hand as a nested condition reads as a condition on a member
/// named `gte`, which no answer holds: it built, never blocked and warned
/// nothing.
#[tokio::test]
async fn a_bound_written_as_a_nested_condition_is_refused_when_it_is_built() {
    let stub = Stub::start([answer(PUBLIC_IP, json!({}))]).await;
    let asn = |written: Condition| Condition::from([("asn", Condition::from([("asn", written)]))]);
    let written = [
        Condition::from([("gte", 5)]),
        Condition::from([("gt", 5)]),
        Condition::from([("lte", 5)]),
        Condition::from([("lt", 5)]),
        Condition::from([("gte", 1), ("lt", 100)]),
    ];
    for bound in written {
        let client = stub.client().no_cache().retries(0).build().expect("build");
        let options = Options::new().client(client).block_condition(vec![asn(bound.clone())]);
        let Err(refused) = Core::new(options) else {
            let core =
                serving(&stub, Options::new().block_condition(vec![asn(bound.clone())])).await;
            let found = Req::from(PUBLIC_IP).evaluate(&core).await.expect("evaluate");
            panic!("{bound:?}: built, and blocked a public peer: {}", found.blocked);
        };
        let refused = refused.to_string();
        assert!(refused.contains("\"asn.asn\""), "{refused}");
        assert!(refused.contains("Bound::gte"), "{refused}");
    }

    // One alternative of an any-of, in a second condition of the list, is walked too.
    let port = vec![Value::from(80), Value::from(Condition::from([("gte", 8000)]))];
    let listed = vec![
        Condition::from([("is_vpn", true)]),
        Condition::from([("web", Condition::from([("port", port)]))]),
    ];
    let Err(refused) = Core::new(Options::new().block_condition(listed)) else {
        panic!("a bound inside an any-of: built");
    };
    assert!(refused.to_string().contains("\"web.port\""), "{refused}");

    // The Bound the message points at matches what the nested condition never did.
    let core = serving(
        &stub,
        Options::new().block_condition(vec![Condition::from([(
            "asn",
            Condition::from([("asn", Bound::gte(5.0))]),
        )])]),
    )
    .await;
    assert!(Req::from(PUBLIC_IP).evaluate(&core).await.expect("evaluate").blocked);
}

/// A number, a string or a flag holds no members, so a nested condition over one
/// can never match: its terms are reported by their paths, as a member the plan
/// does not serve is.
#[tokio::test]
async fn a_nested_condition_over_a_number_string_or_flag_is_reported_by_its_path() {
    let stub = Stub::start([answer(PUBLIC_IP, json!({}))]).await;
    let nested = [
        ("asn.asn.foo", json!({ "asn": { "asn": { "foo": 5 } } })),
        ("ip.foo", json!({ "ip": { "foo": "x" } })),
        ("is_tor.provider", json!({ "is_tor": { "provider": "nordvpn" } })),
    ];
    for (path, written) in nested {
        let condition = from_json(&written).expect("a readable condition");
        let (seen, warn) = warnings();
        let core =
            serving(&stub, Options::new().block_condition(condition.clone()).on_warn(warn)).await;
        for _ in 0..2 {
            let found = Req::from(PUBLIC_IP).evaluate(&core).await.expect("evaluate");
            assert!(!found.blocked, "{path}");
        }
        let seen = seen.lock().unwrap().clone();
        assert_eq!(seen.len(), 1, "{path}: {seen:?}");
        assert!(seen[0].contains(&format!("names {path},")), "{path}: {}", seen[0]);

        let strict = serving(
            &stub,
            Options::new().block_condition(condition).on_missing_field(OnMissingField::Fail),
        )
        .await;
        assert!(Req::from(PUBLIC_IP).evaluate(&strict).await.is_err(), "{path}");
    }
}

/// A `Bound` holding no limit constrains nothing, so beside another term it is
/// ignored, as a `false` is.
#[tokio::test]
async fn an_empty_bound_beside_another_term_is_ignored() {
    let stub = Stub::start([answer(PUBLIC_IP, json!({ "is_hosting": true }))]).await;
    let empty = Condition::from([("asn", Bound::default())]);
    let (seen, warn) = warnings();
    let condition = Condition::new().with("is_hosting", true).with("asn", empty.clone());
    let core = serving(&stub, Options::new().block_condition(vec![condition]).on_warn(warn)).await;

    assert!(Req::from(PUBLIC_IP).evaluate(&core).await.expect("evaluate").blocked);
    assert!(seen.lock().unwrap().is_empty());
    let alone = vec![Condition::from([("asn", empty)])];
    assert!(Core::new(Options::new().block_condition(alone)).is_err());
}

#[tokio::test]
async fn a_missing_member_warns_once_or_fails_on_request() {
    let stub = Stub::start([answer(PUBLIC_IP, json!({ "is_vpn": true }))]).await;
    let (seen, warn) = warnings();
    let warned = serving(
        &stub,
        Options::new().block_condition(vec![Condition::from([("is_hosting", true)])]).on_warn(warn),
    )
    .await;

    for _ in 0..2 {
        Req::from(PUBLIC_IP).evaluate(&warned).await.expect("evaluate");
    }
    let reported = seen.lock().unwrap().clone();
    assert_eq!(reported.len(), 1);
    assert!(reported[0].contains("is_hosting"));

    let strict = serving(
        &stub,
        Options::new()
            .block_condition(vec![Condition::from([("is_hosting", true)])])
            .on_missing_field(OnMissingField::Fail),
    )
    .await;
    assert!(Req::from(PUBLIC_IP).evaluate(&strict).await.is_err());
}

#[tokio::test]
async fn an_unresolvable_address_warns_and_does_not_block() {
    let stub = Stub::start([]).await;
    let (seen, warn) = warnings();
    let core = serving(
        &stub,
        Options::new().block_condition(vec![Condition::from([("is_vpn", true)])]).on_warn(warn),
    )
    .await;

    let found = Req::nowhere().evaluate(&core).await.expect("evaluate");

    assert!(!found.blocked);
    assert!(found.error.is_some());
    assert!(seen.lock().unwrap()[0].contains("could not resolve a client address"));
}

#[test]
fn selectors_read_what_they_say_they_read() {
    let chained =
        Req::from("10.0.0.1").with("X-Forwarded-For", "203.0.113.9, 70.41.3.18, 150.172.238.178");

    chained.view(|v| {
        assert_eq!(internetdata::middleware::framework_ip()(v).as_deref(), Some("10.0.0.1"));
        assert_eq!(xff(0)(v).as_deref(), Some("203.0.113.9"));
        assert_eq!(xff(1)(v).as_deref(), Some("150.172.238.178"));
        assert_eq!(xff(2)(v).as_deref(), Some("70.41.3.18"));
        // Past the chain's length the depth is meaningless, so this falls back
        // to the left-most rather than indexing off the end.
        assert_eq!(xff(9)(v).as_deref(), Some("203.0.113.9"));
        assert_eq!(header("CF-Connecting-IP")(v).as_deref(), Some("10.0.0.1"));
    });

    Req::from("10.0.0.1").with("CF-Connecting-IP", "198.51.100.4").view(|v| {
        assert_eq!(header("CF-Connecting-IP")(v).as_deref(), Some("198.51.100.4"));
    });
    Req::from("10.0.0.1").view(|v| assert_eq!(xff(0)(v).as_deref(), Some("10.0.0.1")));
}

// Azure's gateways, among others, forward a visitor as `address:port`, and sent
// so the lookup failed as a bad request that let the visitor in.
#[tokio::test]
async fn corpus_an_address_with_its_port_is_looked_up_without_it() {
    let section = corpus::load().middleware.forwarded_port;
    let condition = internetdata::middleware::from_json(&section.condition).expect("condition");
    let own: internetdata::middleware::IpSelector = Arc::new(|view| (view.header)("x-client-ip"));

    for case in &section.cases {
        let (name, address, asked) = (&case.name, &case.address, &case.asked);
        let by_header = Req::nowhere().with("X-Client-IP", address);
        let forwarded = Req::nowhere().with("X-Forwarded-For", address);
        for (from, request, selector) in [
            ("the framework's accessor", Req::from(address), None),
            ("xff", forwarded, Some(xff(0))),
            ("header", Req::nowhere().with("X-Client-IP", address), Some(header("X-Client-IP"))),
            ("a selector of the app's own", by_header, Some(own.clone())),
        ] {
            let stub = Stub::start([answer(asked, json!({ "is_vpn": true }))]).await;
            let mut options = Options::new().block_condition(condition.clone());
            if let Some(selector) = selector {
                options = options.ip_selector(selector);
            }
            let core = serving(&stub, options).await;

            let found = request.evaluate(&core).await.expect("evaluate");

            assert_eq!(found.blocked, section.expect.blocked, "{name}, {from}: {}", section.why);
            assert_eq!(found.ip.as_deref(), Some(asked.as_str()), "{name}, {from}");
            assert_eq!(stub.count(), section.expect.requests, "{name}, {from}");
            assert_eq!(stub.calls(), [format!("/{asked}")], "{name}, {from}");
        }
    }
}

#[tokio::test]
async fn corpus_a_private_address_with_its_port_is_still_not_looked_up() {
    let section = corpus::load().middleware.forwarded_port;
    let private = section.private;
    let stub = Stub::start([]).await;
    let (seen, warn) = warnings();
    let core = serving(&stub, Options::new().on_warn(warn)).await;

    let found = Req::from(&private.address).evaluate(&core).await.expect("evaluate");

    assert_eq!(found.ip.as_deref(), Some(private.names.as_str()));
    assert!(found.result.is_some_and(|result| result.is_bogon), "{}", section.why);
    assert_eq!(stub.count(), private.requests);
    {
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), private.warnings, "{seen:?}");
        let named = format!("as {}, which is not a public address", private.names);
        assert!(seen[0].contains(&named), "{seen:?}");
    }

    // Only a proxy writes a port, so a lookup of the app's own still refuses one.
    let client = stub.client().build().expect("build");
    for case in &section.cases {
        if case.address != case.asked {
            let err = client.lookup(&case.address).await.expect_err(&case.address);
            assert_eq!(err.kind(), ErrorKind::BadRequest, "{}: {err}", case.name);
        }
    }
    assert_eq!(stub.count(), private.requests);
}

// Anything else reaches the app, and the client, as the selector answered it.
#[tokio::test]
async fn only_a_port_or_brackets_are_read_off_an_address() {
    let stub = Stub::start([]).await;
    let core = serving(&stub, Options::new()).await;
    let long = format!("45.83.91.1:{}", "1".repeat(1 << 20));
    for address in [
        "45.83.91.1:",
        "45.83.91.1:123456",
        "45.83.91.1:https",
        "45.83.91.1:-1",
        "45.83.91.1:1:2",
        "example.com:443",
        "[45.83.91.1]:443",
        "[45.83.91.1]",
        "[2001:4860:4860::8888]443",
        "[2001:4860:4860::8888]:",
        "[2001:4860:4860::8888]:123456",
        "[2001:4860:4860::8888",
        "[]:443",
        long.as_str(),
    ] {
        let found = Req::from(address).evaluate(&core).await.expect("evaluate");

        assert_eq!(found.ip.as_deref(), Some(address));
        assert_eq!(found.error.map(|e| e.kind()), Some(ErrorKind::BadRequest), "{address:.60}");
    }
    assert_eq!(stub.count(), 0);
}

// The agents an address may claim are counted under it, whatever port each
// connection came from.
#[tokio::test]
async fn a_crawlers_agent_goes_with_an_address_written_with_its_port() {
    let stub = Stub::start([answer(PUBLIC_IP, json!({}))]).await;
    let core = serving(&stub, Options::new().allow_bots(true)).await;

    let address = format!("{PUBLIC_IP}:51234");
    Req::from(&address)
        .with("User-Agent", "Googlebot/2.1")
        .evaluate(&core)
        .await
        .expect("evaluate");

    let target = stub.target(&format!("/{PUBLIC_IP}")).expect("the lookup");
    assert!(target.contains("user_agent=Googlebot"), "{target}");
}

#[test]
fn a_condition_read_from_json_is_the_one_written_in_rust() {
    let written = vec![
        Condition::new()
            .with("is_vpn", true)
            .with("vpn", Condition::from([("confidence", vec!["high", "medium"])])),
        Condition::from([("resproxy", Condition::from([("hits", Bound::gte(5.0).and_lt(100.0))]))]),
    ];
    let read = from_json(&json!([
        { "is_vpn": true, "vpn": { "confidence": ["high", "medium"] } },
        { "resproxy": { "hits": { "gte": 5, "lt": 100 } } },
    ]))
    .expect("a readable condition");

    assert_eq!(read, written);
}

#[test]
fn a_condition_that_is_not_an_object_is_refused_rather_than_ignored() {
    assert!(from_json(&json!("is_vpn")).is_err());
    assert!(from_json(&json!([{ "is_vpn": true }, 7])).is_err());
}

/// A zone is free text a visitor may write, sent with the address, so its 404
/// says nothing of the base URL. A plain address's does.
#[tokio::test]
async fn a_zoned_addresss_404_is_not_taken_for_a_wrong_base_url() {
    let stub = Stub::start([]).await;
    let (errors, on_error) = warnings();
    let core = serving(&stub, Options::new().on_error(on_error)).await;

    let found = Req::from("2606:4700:4700::1111%x/y").evaluate(&core).await.expect("evaluate");
    assert_eq!(found.error.expect("failed").status(), Some(404));
    assert!(errors.lock().unwrap().is_empty(), "{:?}", errors.lock().unwrap());

    Req::from(PUBLIC_IP).evaluate(&core).await.expect("evaluate");
    assert_eq!(*errors.lock().unwrap(), [failed_line("error", "bad_request", false)]);
}

/// One web server, every member a row carries.
fn web_server(port: u16) -> serde_json::Value {
    json!({
        "web": [{
            "port": port, "tls_ok": true, "session_ok": true, "status_code": 200, "server": "nginx",
            "location": "", "title": "", "cert_subject_cn": "", "cert_subject_o": "",
            "cert_issuer_dn": "", "cert_browser_trusted": false, "tls_version": "TLSv1.3",
            "first_seen": "2026-12-01", "last_seen": "2026-12-20",
        }]
    })
}

/// An entry of a member's any-of list that names nothing is ignored. Through
/// 4.8.0 one that was an object naming nothing, a list holding one, or a bound
/// with no end set matched anything, so `{"web": [{"port": 443}, {"port": null}]}`
/// refused an address whose only web server was on port 80.
#[tokio::test]
async fn an_any_of_entry_that_names_nothing_is_ignored() {
    let other = "45.83.91.2";
    let stub =
        Stub::start([answer(PUBLIC_IP, web_server(80)), answer(other, web_server(443))]).await;
    let mut cases: Vec<(String, Vec<Condition>)> = [
        json!({ "web": [{ "port": 443 }, { "port": null }] }),
        json!({ "web": [{ "port": 443 }, { "port": false }] }),
        json!({ "web": [{ "port": 443 }, { "port": [] }] }),
        json!({ "web": [{ "port": 443 }, { "port": [null, false] }] }),
        json!({ "web": [{ "port": 443 }, {}] }),
        json!({ "web": [{ "port": 443 }, []] }),
        json!({ "web": [{ "port": 443 }, null] }),
        json!({ "web": [{ "port": 443 }, false] }),
        json!({ "web": [[{ "port": null }], { "port": 443 }] }),
        json!({ "web": [[{}, { "port": 443 }]] }),
        json!({ "web": { "port": [443, {}] } }),
        json!({ "web": { "port": [443, [{}]] } }),
    ]
    .into_iter()
    .map(|raw| (raw.to_string(), from_json(&raw).expect("a readable condition")))
    .collect();
    // JSON cannot write a bound with no end set, and code can.
    let ports = Value::AnyOf(vec![Value::from(443), Value::Bound(Bound::default())]);
    cases.push((
        "a bound with no end set".to_owned(),
        vec![Condition::from([("web", Condition::new().with("port", ports))])],
    ));

    let mut failed = Vec::new();
    for (name, condition) in cases {
        let core = serving(&stub, Options::new().block_condition(condition)).await;
        let on_80 = Req::from(PUBLIC_IP).evaluate(&core).await.expect("evaluate");
        assert!(on_80.result.is_some(), "{name}: {:?}", on_80.error);
        let on_443 = Req::from(other).evaluate(&core).await.expect("evaluate");
        if on_80.blocked {
            failed.push(format!("{name}: refused an address serving only port 80"));
        }
        if !on_443.blocked {
            failed.push(format!("{name}: let an address serving port 443 through"));
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

/// A `false` entry of a flag's any-of list is ignored too, so `[true, false]`
/// refuses on a true flag alone.
#[tokio::test]
async fn a_false_entry_of_a_flags_any_of_list_is_ignored() {
    let other = "45.83.91.2";
    let stub = Stub::start([
        answer(PUBLIC_IP, json!({ "is_vpn": false })),
        answer(other, json!({ "is_vpn": true })),
    ])
    .await;
    let condition = from_json(&json!({ "is_vpn": [true, false] })).expect("a readable condition");
    let core = serving(&stub, Options::new().block_condition(condition)).await;
    assert!(!Req::from(PUBLIC_IP).evaluate(&core).await.expect("evaluate").blocked);
    assert!(Req::from(other).evaluate(&core).await.expect("evaluate").blocked);
}

/// A condition left with nothing once those entries are ignored is refused.
#[test]
fn a_condition_of_entries_that_name_nothing_is_refused_when_it_is_built() {
    let mut cases: Vec<Vec<Condition>> = [
        json!({ "web": [{ "port": null }] }),
        json!({ "web": [{}] }),
        json!({ "web": [] }),
        json!({ "web": [null, false] }),
        json!({ "web": [[{ "port": null }], {}] }),
        json!({ "web": { "port": [{}] } }),
        json!([{ "is_vpn": true }, { "web": [{ "port": null }] }]),
    ]
    .into_iter()
    .map(|raw| from_json(&raw).expect("a readable condition"))
    .collect();
    let empty = Value::AnyOf(vec![Value::Bound(Bound::default())]);
    cases.push(vec![Condition::new().with("web", Condition::new().with("port", empty))]);

    for condition in cases {
        let shown = format!("{condition:?}");
        let Err(err) = Core::new(Options::new().api_key("k").block_condition(condition)) else {
            panic!("{shown}: built");
        };
        assert!(err.to_string().contains("constrains nothing"), "{shown}: {err}");
    }
}
