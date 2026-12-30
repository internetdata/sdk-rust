// The lookups' Rust surface, as distinct from the shared conformance corpus in
// conformance.rs: the batch's concurrency and chunks, each call's own options,
// the cache sharing one request per address, the self-endpoints, the AS and
// domain lookups, and the host the OAuth requests go to.

mod support;

use std::time::{Duration, Instant};

use internetdata::{
    BatchOptions, Client, Error, ErrorKind, IspproxyConfidence, IspproxyDetail, LookupOptions,
    PlaceDetail, ProxyDetail, ProxyMatch,
};
use support::{KEY, Route, Stub, answer, answer_value};

/// An origin that holds every request this long before answering, so only a
/// timeout ends the wait, and how long a call took says WHICH timeout fired.
const STALL: Duration = Duration::from_secs(60);
/// Far above the per-call value, so a per-call timeout that was accepted and
/// ignored shows up as a call that ran long.
const CLIENT_TIMEOUT: Duration = Duration::from_secs(10);
const CALL_TIMEOUT: Duration = Duration::from_millis(150);
/// Short enough to wait for, long above `CALL_TIMEOUT`, and far below the
/// client's 30 second read timeout, so only the whole-attempt deadline fits.
const BODY_CLIENT_TIMEOUT: Duration = Duration::from_secs(1);
/// Long enough that a call started a quarter of it later is still concurrent.
const STAGGER: Duration = Duration::from_millis(400);

/// Enough addresses for seven chunks of the batch endpoint's 1000, so a
/// concurrency bound has something to bound: one request per chunk, and only
/// the chunks overlap.
fn many_addrs() -> Vec<String> {
    (0..6001).map(|i| format!("9.{}.{}.{}", 1 + i / 65536, (i / 256) % 256, i % 256)).collect()
}

fn many_routes() -> Vec<(String, Route)> {
    let addrs = many_addrs();
    Stub::ok_routes(&addrs.iter().map(String::as_str).collect::<Vec<_>>())
}

fn served(ip: &str) -> (String, Route) {
    (format!("/{ip}"), Route::ok(answer(ip)))
}

/// Peak in-flight is the only measurement that tells a real limit from an option
/// that was accepted and ignored.
#[tokio::test]
async fn batch_concurrency_is_configurable_per_call() {
    let stub = Stub::start_with_delay(many_routes(), Duration::from_millis(20)).await;
    let client = stub.client().no_cache().build().expect("build");

    client.lookup_batch(many_addrs(), BatchOptions::new().concurrency(3)).await;

    assert_eq!(stub.count(), 7, "one request per chunk of 1000");
    assert!(
        stub.peak_in_flight() <= 3,
        "peak in flight was {}, want at most 3",
        stub.peak_in_flight()
    );
    assert!(stub.peak_in_flight() > 1, "requests never overlapped");
}

#[tokio::test]
async fn a_per_call_concurrency_overrides_the_client_default() {
    let stub = Stub::start_with_delay(many_routes(), Duration::from_millis(20)).await;
    let client = stub.client().no_cache().concurrency(2).build().expect("build");

    client.lookup_batch(many_addrs(), BatchOptions::new().concurrency(6)).await;

    let peak = stub.peak_in_flight();
    assert!(peak > 2, "override ignored: peak in flight was {peak}, want above 2");
    assert!(peak <= 6, "peak in flight was {peak}, want at most 6");
}

#[tokio::test]
async fn without_an_override_the_client_concurrency_still_applies() {
    let stub = Stub::start_with_delay(many_routes(), Duration::from_millis(20)).await;
    let client = stub.client().no_cache().concurrency(2).build().expect("build");

    client.lookup_batch(many_addrs(), BatchOptions::new()).await;

    assert!(stub.peak_in_flight() <= 2, "peak in flight was {}", stub.peak_in_flight());
}

/// Zero would leave nothing to run the chunks, so the whole batch is refused as a
/// bad request, every address answered with that refusal, before any request.
#[tokio::test]
async fn a_per_call_concurrency_below_one_is_refused_before_any_request() {
    let stub = Stub::start(Stub::ok_routes(&["1.1.1.1", "9.9.9.9"])).await;
    let client = stub.client().no_cache().build().expect("build");

    // Bounded: a limit of zero handed to the stream never polls a chunk at all,
    // so without the refusal this call would wait forever.
    let got = tokio::time::timeout(
        Duration::from_secs(10),
        client.lookup_batch(["1.1.1.1", "10.0.0.1", "9.9.9.9"], BatchOptions::new().concurrency(0)),
    )
    .await
    .expect("a batch at concurrency 0 never settled");

    assert_eq!(stub.count(), 0, "a refused batch still sent a request");
    assert_eq!(got.keys().collect::<Vec<_>>(), ["1.1.1.1", "10.0.0.1", "9.9.9.9"]);
    for (ip, answer) in &got {
        let err = answer.as_ref().expect_err("a refused batch answered an address");
        assert_eq!(err.kind(), ErrorKind::BadRequest, "{ip}: {err}");
        assert!(!err.retryable(), "{ip}: retrying cannot fix the option");
    }
}

/// Chunking is the SDK's job, so a batch has no size limit of its own: 2,500
/// addresses are three requests of at most 1000, never a refusal and never a
/// request per address.
#[tokio::test]
async fn a_batch_of_any_size_is_chunked_rather_than_refused() {
    let addrs: Vec<String> = many_addrs().into_iter().take(2500).collect();
    let stub =
        Stub::start(Stub::ok_routes(&addrs.iter().map(String::as_str).collect::<Vec<_>>())).await;
    let client = stub.client().no_cache().build().expect("build");

    let got = client.lookup_batch(&addrs, BatchOptions::new()).await;

    let requests = stub.requests();
    assert_eq!(requests.len(), 3, "2500 addresses are three chunks of up to 1000");
    for call in &requests {
        assert_eq!((call.method.as_str(), call.path.as_str()), ("POST", "/batch"));
        let body: serde_json::Value = serde_json::from_str(&call.body).expect("a JSON body");
        assert_eq!(body.as_object().map(|body| body.len()), Some(1), "only ips: {body}");
        let sent = body["ips"].as_array().expect("an ips array").len();
        assert!(sent <= 1000, "a chunk carried {sent} addresses");
    }
    assert_eq!(got.len(), 2500);
    for ip in &addrs {
        let answer = got[ip].as_ref().unwrap_or_else(|e| panic!("{ip}: {e}"));
        assert_eq!(&answer.ip, ip, "{ip} should be answered for itself");
    }
}

#[tokio::test]
async fn retries_are_configurable_per_call() {
    let stub =
        Stub::start([("/9.9.9.9".to_owned(), Route::json(500, r#"{"error":"lookup failed"}"#))])
            .await;
    let client = stub.client().no_cache().retries(0).build().expect("build");

    client
        .lookup_with("9.9.9.9", LookupOptions::new().retries(2))
        .await
        .expect_err("a 500 should have failed the lookup");

    // One initial attempt plus two retries, rather than the client's zero.
    assert_eq!(stub.count(), 3);
}

/// Every call that takes `LookupOptions` is held to it, because each one reads
/// the option separately and a call that forgot would still compile.
#[tokio::test]
async fn a_per_call_timeout_below_the_clients_is_the_one_that_fires() {
    let stub = Stub::start_with_delay(Stub::ok_routes(&["9.9.9.9"]), STALL).await;
    let client =
        stub.client().no_cache().retries(0).timeout(CLIENT_TIMEOUT).build().expect("build");
    let opts = || LookupOptions::new().timeout(CALL_TIMEOUT);

    for (call, (err, took)) in [
        ("lookup_with", stalled(client.lookup_with("9.9.9.9", opts())).await),
        ("lookup_asn_with", stalled(client.lookup_asn_with(9009, opts())).await),
        ("lookup_domain_with", stalled(client.lookup_domain_with("example.com", opts())).await),
        ("my_ip_with", stalled(client.my_ip_with(opts())).await),
        ("my_entitlement_with", stalled(client.my_entitlement_with(opts())).await),
    ] {
        assert!(
            took < CLIENT_TIMEOUT / 2,
            "{call} waited {took:?}: the call's timeout was ignored"
        );
        assert_timed_out(call, &err);
    }
}

/// Per attempt at each chunk. A chunk that runs out of time marks every address
/// in it, the same as any other chunk that fails as a whole.
#[tokio::test]
async fn a_per_call_timeout_bounds_each_chunk_of_a_batch() {
    let stub = Stub::start_with_delay(Stub::ok_routes(&["1.1.1.1", "9.9.9.9"]), STALL).await;
    let client =
        stub.client().no_cache().retries(0).timeout(CLIENT_TIMEOUT).build().expect("build");

    let start = Instant::now();
    let got = client
        .lookup_batch(["1.1.1.1", "9.9.9.9"], BatchOptions::new().timeout(CALL_TIMEOUT))
        .await;

    let took = start.elapsed();
    assert!(took < CLIENT_TIMEOUT / 2, "the batch waited {took:?}: its timeout was ignored");
    assert_eq!(got.len(), 2);
    for (ip, answer) in &got {
        assert_timed_out(ip, answer.as_ref().expect_err("a stalled chunk cannot have answered"));
    }
}

/// A deadline that stopped at the response head would never end a body stalled
/// after it, nor one trickled a byte at a time so that no single read stalls.
/// The call's own value fires first, then a call without one is held to the
/// client's.
#[tokio::test]
async fn the_timeout_covers_a_body_that_stalls_or_trickles() {
    let mut padded = answer_value("9.9.9.9");
    padded["pad"] = serde_json::json!("x".repeat(400));
    let padded = padded.to_string();
    for (shape, route) in [
        ("stalled", Route::ok(padded.clone()).stalling_after(8)),
        ("trickled", Route::ok(padded.clone()).trickling(Duration::from_millis(20))),
    ] {
        let stub = Stub::start([("/9.9.9.9".to_owned(), route)]).await;
        let client = stub
            .client()
            .no_cache()
            .retries(0)
            .timeout(BODY_CLIENT_TIMEOUT)
            .build()
            .expect("build");

        let opts = LookupOptions::new().timeout(CALL_TIMEOUT);
        let (err, took) = stalled(client.lookup_with("9.9.9.9", opts)).await;
        assert_timed_out(shape, &err);
        assert!(
            took >= CALL_TIMEOUT && took < BODY_CLIENT_TIMEOUT,
            "{shape}: the call's timeout fired after {took:?}"
        );

        let (err, took) = stalled(client.lookup("9.9.9.9")).await;
        assert_timed_out(shape, &err);
        assert!(
            took >= BODY_CLIENT_TIMEOUT && took < BODY_CLIENT_TIMEOUT * 3,
            "{shape}: the client's timeout fired after {took:?}"
        );
    }
}

#[tokio::test]
async fn is_bogon_is_on_the_client_and_agrees_with_the_standalone_function() {
    let stub = Stub::start([]).await;
    let client = stub.client().build().expect("build");
    for case in support::corpus::load().is_bogon {
        assert_eq!(client.is_bogon(&case.ip), case.expect, "{} ({})", case.ip, case.why);
        assert_eq!(client.is_bogon(&case.ip), internetdata::is_bogon(&case.ip), "{}", case.ip);
    }
}

/// The single most important semantic in the library, asserted natively rather
/// than through the corpus's JSON view: a plan that omits a field leaves `None`,
/// and a plan that includes it answers `Some(false)`, inside a shared object too.
#[tokio::test]
async fn absent_and_false_are_different_values() {
    let mut paid = answer_value("8.8.4.4");
    paid["is_hosting"] = serde_json::json!(false);
    paid["location"]["city"] = serde_json::json!("");
    let stub = Stub::start([
        ("/1.1.1.1".to_owned(), Route::ok(answer("1.1.1.1"))),
        ("/8.8.4.4".to_owned(), Route::ok(paid.to_string())),
    ])
    .await;
    let client = stub.client().build().expect("build");

    let basics = client.lookup("1.1.1.1").await.expect("lookup");
    assert_eq!(basics.is_hosting, None, "a field the plan omits must be None");
    assert_eq!(basics.location.city, None, "a member the plan omits must be None");
    assert!(!basics.is_hosting_or_false());

    let served = client.lookup("8.8.4.4").await.expect("lookup");
    assert_eq!(served.is_hosting, Some(false), "a checked-and-no answer must be Some(false)");
    assert_eq!(served.location.city.as_deref(), Some(""), "served empty is not absent");
    assert!(!served.is_hosting_or_false());
}

#[tokio::test]
async fn or_false_readers_coalesce_an_absent_flag() {
    let mut body = answer_value("45.83.91.1");
    body["is_vpn"] = serde_json::json!(true);
    body["is_hosting"] = serde_json::json!(true);
    body["is_cdn"] = serde_json::json!(false);
    let stub = Stub::start([("/45.83.91.1".to_owned(), Route::ok(body.to_string()))]).await;
    let client = stub.client().build().expect("build");

    let result = client.lookup("45.83.91.1").await.expect("lookup");

    assert!(!result.is_tor, "the wire answer reads straight off the result");
    assert!(result.is_vpn_or_false());
    assert!(result.is_hosting_or_false());
    assert!(!result.is_cdn_or_false(), "a present false flag reads as false");
    assert!(!result.is_dcproxy_or_false(), "an absent flag reads as false");
    assert_eq!(result.is_dcproxy, None, "the reader must not populate what it reads");
    assert!(!result.is_ispproxy_or_false(), "an absent flag reads as false");
    assert_eq!(result.is_ispproxy, None, "the reader must not populate what it reads");
}

/// A paid answer's `is_ispproxy` and `ispproxy` say an address is an ISP proxy
/// and whose, with the days and a confidence but no counts; a free key's answer
/// carries neither, and a confidence this release was not built with comes
/// back as served.
#[tokio::test]
async fn an_isp_proxys_answer_says_so_and_whose_it_is() {
    let isp = |confidence: &str| {
        serde_json::json!({
            "provider": "example_isp_proxies",
            "provider_name": "Example ISP Proxies",
            "first_seen": "2026-11-20",
            "last_seen": "2026-12-03",
            "confidence": confidence,
        })
    };
    let paid = |ip: &str, confidence: &str| {
        let mut body = answer_value(ip);
        body["is_ispproxy"] = serde_json::json!(true);
        body["ispproxy"] = isp(confidence);
        (format!("/{ip}"), Route::ok(body.to_string()))
    };
    let mut flagless = answer_value("45.83.91.4");
    flagless["is_ispproxy"] = serde_json::json!(false);
    flagless["ispproxy"] = serde_json::json!({});
    let stub = Stub::start([
        paid("45.83.91.1", "medium"),
        paid("45.83.91.2", "certain"),
        ("/45.83.91.3".to_owned(), Route::ok(answer_value("45.83.91.3").to_string())),
        ("/45.83.91.4".to_owned(), Route::ok(flagless.to_string())),
    ])
    .await;
    let client = stub.client().retries(0).build().expect("build");

    let result = client.lookup("45.83.91.1").await.expect("lookup");
    assert_eq!(result.is_ispproxy, Some(true), "is_ispproxy reads straight off the result");
    assert!(result.is_ispproxy_or_false());
    let detail = result.ispproxy.as_deref().expect("a paid answer's ispproxy");
    assert_eq!(detail.provider.as_deref(), Some("example_isp_proxies"));
    assert_eq!(detail.provider_name.as_deref(), Some("Example ISP Proxies"));
    assert_eq!(detail.first_seen.as_deref(), Some("2026-11-20"));
    assert_eq!(detail.last_seen.as_deref(), Some("2026-12-03"));
    assert_eq!(detail.confidence, Some(IspproxyConfidence::Medium));
    assert_eq!(detail.confidence.as_ref().map(ToString::to_string).as_deref(), Some("medium"));

    let result = client.lookup("45.83.91.2").await.expect("an unknown confidence reads");
    let confidence = result.ispproxy.as_deref().and_then(|d| d.confidence.clone());
    assert_eq!(confidence, Some(IspproxyConfidence::Other("certain".to_owned())));

    let free = client.lookup("45.83.91.3").await.expect("a free key's answer");
    assert_eq!(free.is_ispproxy, None, "absent on a free answer");
    assert!(free.ispproxy.is_none(), "absent on a free answer");

    let no = client.lookup("45.83.91.4").await.expect("a paid answer, not an ISP proxy");
    assert_eq!(no.is_ispproxy, Some(false));
    assert_eq!(no.ispproxy.as_deref(), Some(&IspproxyDetail::default()), "served as `{{}}`");
}

/// A residential or mobile proxy's detail says how the address matched, a value
/// no list holds comes back as served, and a datacenter proxy's never says.
#[tokio::test]
async fn a_proxys_detail_says_how_the_address_matched() {
    let mut body = answer_value("45.83.91.1");
    body["resproxy"] = serde_json::json!({"match": "address"});
    body["mobproxy"] = serde_json::json!({"match": "block"});
    body["dcproxy"] = serde_json::json!({"provider": "x"});
    let mut unknown = answer_value("45.83.91.2");
    unknown["resproxy"] = serde_json::json!({"match": "range"});
    let stub = Stub::start([
        ("/45.83.91.1".to_owned(), Route::ok(body.to_string())),
        ("/45.83.91.2".to_owned(), Route::ok(unknown.to_string())),
    ])
    .await;
    let client = stub.client().retries(0).build().expect("build");
    let matched = |detail: &Option<Box<ProxyDetail>>| detail.as_ref()?.r#match.clone();

    let result = client.lookup("45.83.91.1").await.expect("lookup");
    assert_eq!(matched(&result.resproxy), Some(ProxyMatch::Address));
    assert_eq!(matched(&result.mobproxy), Some(ProxyMatch::Block));
    assert_eq!(matched(&result.dcproxy), None);
    assert_eq!(matched(&result.resproxy).expect("match").as_str(), "address");

    let result = client.lookup("45.83.91.2").await.expect("an unknown match reads");
    assert_eq!(matched(&result.resproxy), Some(ProxyMatch::Other("range".to_owned())));
}

#[tokio::test]
async fn a_match_of_the_wrong_type_or_null_fails_the_call() {
    for wrong in [serde_json::json!(1), serde_json::json!(null), serde_json::json!([])] {
        let mut body = answer_value("45.83.91.1");
        body["resproxy"] = serde_json::json!({ "match": wrong });
        let stub = Stub::start([("/45.83.91.1".to_owned(), Route::ok(body.to_string()))]).await;
        let client = stub.client().retries(0).build().expect("build");

        let err = client.lookup("45.83.91.1").await.expect_err("an unreadable answer");

        assert_eq!(err.kind(), ErrorKind::ServerError, "{wrong}: {err}");
    }
}

/// `POST /batch` refuses a body past 512 KB whole, so a chunk is cut by its
/// bytes as well as its count, and over-long lines never fail the good ones.
#[tokio::test]
async fn long_lines_in_a_batch_never_fail_the_addresses_sent_with_them() {
    let good: Vec<String> =
        (0..940).map(|i| format!("45.83.{}.{}", i / 200, i % 200 + 1)).collect();
    let junk = (0..60).map(|i| format!("{i:02}{}", "x".repeat(8_998)));
    let refs: Vec<&str> = good.iter().map(String::as_str).collect();
    let stub = Stub::start(Stub::ok_routes(&refs)).await;
    stub.limit_batch_body(524_288);
    let client = stub.client().retries(0).build().expect("build");
    let input: Vec<String> = good.iter().cloned().chain(junk).collect();

    let got = client.lookup_batch(&input, BatchOptions::new()).await;

    assert_eq!(got.keys().cloned().collect::<Vec<_>>(), input, "the order as asked");
    let failed = good.iter().filter(|ip| got[ip.as_str()].is_err()).count();
    assert_eq!(failed, 0, "good addresses failed");
    let longest = stub.requests().iter().map(|call| call.body.len()).max().expect("a call");
    assert!(longest <= 524_288, "a body of {longest} bytes");
}

/// An entry too long to fit alone is sent alone, and the 413 is its own error.
#[tokio::test]
async fn an_entry_too_long_for_any_request_fails_alone() {
    let stub = Stub::start(Stub::ok_routes(&["45.83.91.1", "45.83.91.2"])).await;
    stub.limit_batch_body(524_288);
    let client = stub.client().retries(2).build().expect("build");
    let long = "x".repeat(600_000);

    let got =
        client.lookup_batch(["45.83.91.1", long.as_str(), "45.83.91.2"], BatchOptions::new()).await;

    assert!(got["45.83.91.1"].is_ok() && got["45.83.91.2"].is_ok());
    let err = got[long.as_str()].as_ref().expect_err("too long for any request");
    assert_eq!((err.status(), err.kind()), (Some(413), ErrorKind::BadRequest), "{err}");
    assert_eq!(stub.count(), 2, "one request for the long line and one for the rest");
}

/// An agent counts against the body as it is written: a control character is
/// six bytes of JSON.
#[tokio::test]
async fn a_batch_counts_its_agents_as_json_writes_them() {
    let good: Vec<String> = (1..=100).map(|i| format!("45.83.91.{i}")).collect();
    let refs: Vec<&str> = good.iter().map(String::as_str).collect();
    let stub = Stub::start(Stub::ok_routes(&refs)).await;
    stub.limit_batch_body(524_288);
    let client = stub.client().retries(0).build().expect("build");
    let agents = good.iter().map(|ip| (ip.clone(), "\u{1}".repeat(2_000)));

    let got = client.lookup_batch(&good, BatchOptions::new().user_agents(agents)).await;

    assert_eq!(got.values().filter(|answer| answer.is_err()).count(), 0);
    let longest = stub.requests().iter().map(|call| call.body.len()).max().expect("a call");
    assert!(longest <= 524_288, "a body of {longest} bytes");
}

/// A wrong TYPE in an ISP proxy's detail fails the call as a retried server
/// error, the way every other member's does.
#[tokio::test]
async fn an_isp_proxys_detail_of_the_wrong_type_fails_the_call() {
    for (shape, detail) in [
        ("a numeric provider", serde_json::json!({"provider": 1})),
        ("a numeric confidence", serde_json::json!({"confidence": 5})),
        ("an array confidence", serde_json::json!({"confidence": []})),
        ("a string detail", serde_json::json!("yes")),
    ] {
        let mut body = answer_value("45.83.91.1");
        body["is_ispproxy"] = serde_json::json!(true);
        body["ispproxy"] = detail;
        let stub = Stub::start([("/45.83.91.1".to_owned(), Route::ok(body.to_string()))]).await;
        let client = stub.client().retries(1).no_cache().build().expect("build");

        let err = client.lookup("45.83.91.1").await.expect_err(shape);

        assert_eq!(err.kind(), ErrorKind::ServerError, "{shape}: {err}");
        assert_eq!(err.status(), Some(200), "{shape}: {err}");
        assert_eq!(stub.count(), 2, "{shape}: an unreadable answer was not retried");
    }
}

/// A place's own point is `null` where it is not known, which reads as `None`
/// (never zero), and a number reads as the double served; a free key's answer
/// carries neither `is_place` nor `place`, and a paid answer for an address with
/// no place serves `place` as `{}`.
#[tokio::test]
async fn a_places_answer_says_so_and_a_null_point_is_none() {
    let place = |latitude: serde_json::Value, longitude: serde_json::Value| {
        serde_json::json!({
            "category": "airport",
            "name": "Heathrow Airport",
            "brand": "Heathrow Airport Holdings",
            "latitude": latitude,
            "longitude": longitude,
            "city": "West Drayton",
            "country": "GB",
            "iata": "LHR",
            "confidence": "high",
        })
    };
    let paid = |ip: &str, place: serde_json::Value| {
        let mut body = answer_value(ip);
        body["is_place"] = serde_json::json!(true);
        body["place"] = place;
        (format!("/{ip}"), Route::ok(body.to_string()))
    };
    let mut no_place = answer_value("45.83.91.5");
    no_place["is_place"] = serde_json::json!(false);
    no_place["place"] = serde_json::json!({});
    let mut no_point = place(serde_json::json!(null), serde_json::json!(null));
    no_point.as_object_mut().expect("an object").retain(|member, _| !member.ends_with("itude"));
    let stub = Stub::start([
        paid("45.83.91.1", place(serde_json::json!(51.4775), serde_json::json!(-0.46139))),
        paid("45.83.91.2", place(serde_json::json!(null), serde_json::json!(null))),
        paid("45.83.91.3", place(serde_json::json!(0), serde_json::json!(-2))),
        ("/45.83.91.4".to_owned(), Route::ok(answer_value("45.83.91.4").to_string())),
        ("/45.83.91.5".to_owned(), Route::ok(no_place.to_string())),
        paid("45.83.91.6", no_point),
    ])
    .await;
    let client = stub.client().retries(0).build().expect("build");

    let result = client.lookup("45.83.91.1").await.expect("a place with a point");
    assert_eq!(result.is_place, Some(true), "is_place reads straight off the result");
    let detail = result.place.as_deref().expect("a paid answer's place");
    assert_eq!(detail.category.as_deref(), Some("airport"));
    assert_eq!(detail.name.as_deref(), Some("Heathrow Airport"));
    assert_eq!(detail.brand.as_deref(), Some("Heathrow Airport Holdings"));
    assert_eq!(detail.latitude, Some(51.4775));
    assert_eq!(detail.longitude, Some(-0.46139));
    assert_eq!(detail.city.as_deref(), Some("West Drayton"));
    assert_eq!(detail.country.as_deref(), Some("GB"));
    assert_eq!(detail.iata.as_deref(), Some("LHR"));
    assert_eq!(detail.confidence.as_deref(), Some("high"));

    let result = client.lookup("45.83.91.2").await.expect("a place with a null point reads");
    let detail = result.place.as_deref().expect("the place");
    assert_eq!(detail.latitude, None, "a null latitude is not 0");
    assert_eq!(detail.longitude, None, "a null longitude is not 0");
    assert_eq!(detail.name.as_deref(), Some("Heathrow Airport"), "the rest of it still reads");

    let result = client.lookup("45.83.91.3").await.expect("a point at zero reads");
    let detail = result.place.as_deref().expect("the place");
    assert_eq!(detail.latitude, Some(0.0), "a served 0 is a point");
    assert_eq!(detail.longitude, Some(-2.0), "an integer reads as a double");

    let result = client.lookup("45.83.91.6").await.expect("a place with no point at all reads");
    let detail = result.place.as_deref().expect("the place");
    assert_eq!((detail.latitude, detail.longitude), (None, None), "a missing point is None");

    let free = client.lookup("45.83.91.4").await.expect("a free key's answer");
    assert_eq!(free.is_place, None, "absent on a free answer");
    assert!(free.place.is_none(), "absent on a free answer");

    let no = client.lookup("45.83.91.5").await.expect("a paid answer with no place");
    assert_eq!(no.is_place, Some(false));
    assert_eq!(no.place.as_deref(), Some(&PlaceDetail::default()), "served as `{{}}`");
}

/// A wrong TYPE in a place fails the call as a retried server error, the way
/// every other member's does, a point of `"x"` included.
#[tokio::test]
async fn a_places_detail_of_the_wrong_type_fails_the_call() {
    for (shape, detail) in [
        ("a string latitude", serde_json::json!({"latitude": "x"})),
        ("a numeric string longitude", serde_json::json!({"longitude": "51.4"})),
        ("a boolean latitude", serde_json::json!({"latitude": true})),
        ("an array longitude", serde_json::json!({"longitude": []})),
        ("a numeric category", serde_json::json!({"category": 1})),
        ("a numeric iata", serde_json::json!({"iata": 5})),
        ("a string place", serde_json::json!("airport")),
    ] {
        let mut body = answer_value("45.83.91.1");
        body["is_place"] = serde_json::json!(true);
        body["place"] = detail;
        let stub = Stub::start([("/45.83.91.1".to_owned(), Route::ok(body.to_string()))]).await;
        let client = stub.client().retries(1).no_cache().build().expect("build");

        let err = client.lookup("45.83.91.1").await.expect_err(shape);

        assert_eq!(err.kind(), ErrorKind::ServerError, "{shape}: {err}");
        assert_eq!(err.status(), Some(200), "{shape}: {err}");
        assert_eq!(stub.count(), 2, "{shape}: an unreadable answer was not retried");
    }

    let mut body = answer_value("45.83.91.1");
    body["is_place"] = serde_json::json!("yes");
    let stub = Stub::start([("/45.83.91.1".to_owned(), Route::ok(body.to_string()))]).await;
    let client = stub.client().retries(0).no_cache().build().expect("build");
    let err = client.lookup("45.83.91.1").await.expect_err("a string flag");
    assert_eq!(err.kind(), ErrorKind::ServerError, "{err}");
}

/// serde's derive also reads a struct from an array, field by field, so a
/// detail object served as `[]` came back as one with nothing in it, which is
/// what a false flag serves.
#[tokio::test]
async fn an_object_served_as_an_array_is_a_retried_server_error() {
    use serde_json::json;
    let asn = json!([
        9009,
        "M247 Europe SRL",
        "m247global.com",
        "hosting",
        "146.70.116.0/24",
        "RO",
        "valid"
    ]);
    for (member, value) in [
        ("tor", json!([])),
        ("relay", json!([])),
        ("vpn", json!([])),
        ("hosting", json!([])),
        ("resproxy", json!([])),
        ("ispproxy", json!([])),
        ("pubproxy", json!([])),
        ("bot", json!([])),
        ("carrier", json!([])),
        ("satellite", json!([])),
        ("ssh", json!([])),
        ("smtp", json!([])),
        ("dns_resolver", json!([])),
        ("bittorrent", json!([])),
        ("place", json!([])),
        ("asn", asn),
    ] {
        let mut body = answer_value("45.83.91.1");
        body[member] = value;
        let stub = Stub::start([("/45.83.91.1".to_owned(), Route::ok(body.to_string()))]).await;
        let client = stub.client().retries(1).no_cache().build().expect("build");

        let Err(err) = client.lookup("45.83.91.1").await else {
            panic!("{member}: an array read as an object")
        };

        assert_eq!(err.kind(), ErrorKind::ServerError, "{member}: {err}");
        assert_eq!(err.status(), Some(200), "{member}: {err}");
        assert_eq!(stub.count(), 2, "{member}: an unreadable answer was not retried");
    }
}

/// A paid answer's `is_bot` and `bot` say whose bot it is: both read off the
/// result.
#[tokio::test]
async fn a_bots_answer_says_so_and_whose_bot_it_is() {
    let mut body = answer_value("66.249.66.1");
    body["is_bot"] = serde_json::json!(true);
    body["bot"] = serde_json::json!({
        "provider": "google",
        "provider_name": "Google",
        "agents": ["Googlebot"],
        "categories": ["search_engine"],
        "verified": true,
        "identity": "verified",
        "verified_by": "list",
        "confidence": "high",
        "first_seen": "2026-11-21",
        "last_seen": "2026-11-21",
    });
    let stub = Stub::start([("/66.249.66.1".to_owned(), Route::ok(body.to_string()))]).await;
    let client = stub.client().retries(0).build().expect("build");

    let result = client.lookup("66.249.66.1").await.expect("lookup");
    assert_eq!(result.is_bot, Some(true), "is_bot reads straight off the result");
    let bot = result.bot.as_deref().expect("a paid answer's bot");
    assert_eq!(bot.provider_name.as_deref(), Some("Google"));
    assert_eq!(bot.agents.as_deref(), Some(&["Googlebot".to_owned()][..]));
    assert_eq!(bot.verified, Some(true));
}

// The eight flags a paid plan or a free key's full answers serve and the basics
// do not: an answer without one reads `None`, never false.
const HELD: [&str; 8] = [
    "is_bot",
    "is_carrier",
    "is_satellite",
    "is_ssh",
    "is_smtp",
    "is_web",
    "is_dns_resolver",
    "is_bittorrent",
];

fn held_flags(answer: &internetdata::LookupResponse) -> [Option<bool>; 8] {
    [
        answer.is_bot,
        answer.is_carrier,
        answer.is_satellite,
        answer.is_ssh,
        answer.is_smtp,
        answer.is_web,
        answer.is_dns_resolver,
        answer.is_bittorrent,
    ]
}

/// A basics answer carries none of the eight, and they read absent, never false,
/// from a lookup, my_ip, the cache and a batch entry alike. One that serves them
/// reads them as served.
#[tokio::test]
async fn an_answer_without_the_eight_paid_flags_reads_them_absent() {
    let mut paid = answer_value("66.249.66.1");
    for flag in HELD {
        paid[flag] = serde_json::json!(true);
    }
    let basics = answer_value("45.83.91.1");
    assert!(HELD.iter().all(|flag| basics.get(flag).is_none()), "the stub serves the basics");
    let stub = Stub::start([
        ("/66.249.66.1".to_owned(), Route::ok(paid.to_string())),
        ("/45.83.91.1".to_owned(), Route::ok(basics.to_string())),
        ("/myip".to_owned(), Route::ok(basics.to_string())),
        ("/8.8.4.4".to_owned(), Route::ok(answer("8.8.4.4"))),
    ])
    .await;
    let client = stub.client().retries(0).build().expect("build");

    let served = client.lookup("66.249.66.1").await.expect("lookup");
    assert_eq!(held_flags(&served), [Some(true); 8], "a served true reads true");
    let lookup = client.lookup("45.83.91.1").await.expect("an answer without the eight");
    assert_eq!(held_flags(&lookup), [None; 8], "an absent flag reads absent");
    let myip = client.my_ip().await.expect("my_ip without the eight");
    assert_eq!(held_flags(&myip), [None; 8], "my_ip reads them absent");
    let again = client.lookup("45.83.91.1").await.expect("from the cache");
    assert_eq!(held_flags(&again), [None; 8], "a cached answer reads them absent");

    let mut batch =
        client.lookup_batch(["66.249.66.1", "8.8.4.4"], BatchOptions::new().concurrency(1)).await;
    let paid = batch.swap_remove("66.249.66.1").expect("answered").expect("a batch entry");
    assert_eq!(held_flags(&paid), [Some(true); 8], "a batch entry that serves them");
    let plain = batch.swap_remove("8.8.4.4").expect("answered").expect("a batch entry");
    assert_eq!(held_flags(&plain), [None; 8], "a batch entry without them");
}

/// A held flag the wire does serve is read as strictly as it was when the spec
/// required it: no string, number or null stands in for a boolean.
#[tokio::test]
async fn a_paid_flag_that_is_no_boolean_is_a_retried_server_error() {
    let wrong = [("a string", serde_json::json!("true")), ("a number", serde_json::json!(1))];
    let wrong = wrong.into_iter().chain([("null", serde_json::Value::Null)]);
    for (kind, value) in wrong {
        for flag in HELD {
            let mut body = answer_value("9.9.9.9");
            body[flag] = value.clone();
            let stub = Stub::start([("/9.9.9.9".to_owned(), Route::ok(body.to_string()))]).await;
            let client = stub.client().no_cache().retries(0).build().expect("build");

            let err = client.lookup("9.9.9.9").await.expect_err("an unreadable flag");

            assert_eq!(err.kind(), ErrorKind::ServerError, "{flag} as {kind}: {err}");
            assert_eq!(err.status(), Some(200), "{flag} as {kind}: the status");

            let results =
                serde_json::json!({ "9.9.9.9": body, "8.8.4.4": answer_value("8.8.4.4") });
            let batch = serde_json::json!({ "results": results, "errors": {} });
            let stub = Stub::start([]).await;
            stub.sequence("/batch", [Route::ok(batch.to_string())]);
            let client = stub.client().retries(0).build().expect("build");

            let mut answers =
                client.lookup_batch(["9.9.9.9", "8.8.4.4"], BatchOptions::new()).await;

            let Err(err) = answers.swap_remove("9.9.9.9").expect("answered") else {
                panic!("{flag} as {kind}: a batch entry read as an answer")
            };
            assert_eq!(err.kind(), ErrorKind::ServerError, "{flag} as {kind}: {err}");
            answers.swap_remove("8.8.4.4").expect("answered").expect("the other entry");
        }
    }
}

/// The network's `type` is a paid plan's: a basics answer carries none, and it
/// reads absent, never empty, from a lookup, my_ip, the cache and a batch entry
/// alike. One that serves it reads it as served.
#[tokio::test]
async fn an_answer_without_the_networks_type_reads_it_absent() {
    let mut paid = answer_value("66.249.66.1");
    paid["asn"]["type"] = serde_json::json!("hosting");
    let basics = answer_value("45.83.91.1");
    assert!(basics["asn"].get("type").is_none(), "the stub serves the basics");
    let stub = Stub::start([
        ("/66.249.66.1".to_owned(), Route::ok(paid.to_string())),
        ("/45.83.91.1".to_owned(), Route::ok(basics.to_string())),
        ("/myip".to_owned(), Route::ok(basics.to_string())),
        ("/8.8.4.4".to_owned(), Route::ok(answer("8.8.4.4"))),
    ])
    .await;
    let client = stub.client().retries(0).build().expect("build");

    let served = client.lookup("66.249.66.1").await.expect("lookup");
    assert_eq!(served.asn.r#type.as_deref(), Some("hosting"), "a served type reads as served");
    let lookup = client.lookup("45.83.91.1").await.expect("an answer without the type");
    assert_eq!(lookup.asn.r#type, None, "an absent type reads absent");
    assert_eq!(lookup.asn.name, "M247 Europe SRL", "the rest of the AS reads as served");
    let myip = client.my_ip().await.expect("my_ip without the type");
    assert_eq!(myip.asn.r#type, None, "my_ip reads it absent");
    let again = client.lookup("45.83.91.1").await.expect("from the cache");
    assert_eq!(again.asn.r#type, None, "a cached answer reads it absent");

    let mut batch =
        client.lookup_batch(["66.249.66.1", "8.8.4.4"], BatchOptions::new().concurrency(1)).await;
    let paid = batch.swap_remove("66.249.66.1").expect("answered").expect("a batch entry");
    assert_eq!(paid.asn.r#type.as_deref(), Some("hosting"), "a batch entry that serves it");
    let plain = batch.swap_remove("8.8.4.4").expect("answered").expect("a batch entry");
    assert_eq!(plain.asn.r#type, None, "a batch entry without it");
}

/// A network type the wire does serve is read as strictly as it was when the
/// spec required it: no number, boolean, list, object or null stands in for the
/// string.
#[tokio::test]
async fn a_network_type_that_is_no_string_is_a_retried_server_error() {
    let wrong = [
        ("a number", serde_json::json!(1)),
        ("a boolean", serde_json::json!(true)),
        ("a list", serde_json::json!(["hosting"])),
        ("an object", serde_json::json!({})),
        ("null", serde_json::Value::Null),
    ];
    for (kind, value) in wrong {
        let mut body = answer_value("9.9.9.9");
        body["asn"]["type"] = value;
        let stub = Stub::start([("/9.9.9.9".to_owned(), Route::ok(body.to_string()))]).await;
        let client = stub.client().no_cache().retries(0).build().expect("build");

        let err = client.lookup("9.9.9.9").await.expect_err("an unreadable type");

        assert_eq!(err.kind(), ErrorKind::ServerError, "{kind}: {err}");
        assert_eq!(err.status(), Some(200), "{kind}: the status");

        let results = serde_json::json!({ "9.9.9.9": body, "8.8.4.4": answer_value("8.8.4.4") });
        let batch = serde_json::json!({ "results": results, "errors": {} });
        let stub = Stub::start([]).await;
        stub.sequence("/batch", [Route::ok(batch.to_string())]);
        let client = stub.client().retries(0).build().expect("build");

        let mut answers = client.lookup_batch(["9.9.9.9", "8.8.4.4"], BatchOptions::new()).await;

        let Err(err) = answers.swap_remove("9.9.9.9").expect("answered") else {
            panic!("{kind}: a batch entry read as an answer")
        };
        assert_eq!(err.kind(), ErrorKind::ServerError, "{kind}: {err}");
        answers.swap_remove("8.8.4.4").expect("answered").expect("the other entry");
    }
}

/// The address's company and abuse contact are a paid plan's and a free key's
/// full answers': a basics answer carries neither, and each reads absent, never
/// an empty object, from a lookup, my_ip, the cache and a batch entry alike. One
/// that serves them reads as served.
#[tokio::test]
async fn an_answer_without_company_or_abuse_reads_them_absent() {
    let mut full = answer_value("66.249.66.1");
    full["company"] = serde_json::json!({
        "name": "Google LLC", "domain": "google.com", "type": "business", "country": "US"
    });
    full["abuse"] = serde_json::json!({ "email": "network-abuse@google.com", "name": "Abuse" });
    let basics = answer_value("45.83.91.1");
    assert!(basics.get("company").is_none() && basics.get("abuse").is_none(), "the stub's basics");
    let stub = Stub::start([
        ("/66.249.66.1".to_owned(), Route::ok(full.to_string())),
        ("/45.83.91.1".to_owned(), Route::ok(basics.to_string())),
        ("/myip".to_owned(), Route::ok(basics.to_string())),
        ("/8.8.4.4".to_owned(), Route::ok(answer("8.8.4.4"))),
    ])
    .await;
    let client = stub.client().retries(0).build().expect("build");

    let empty = |lookup: &internetdata::Lookup, what: &str| {
        assert_eq!(lookup.company, None, "{what}: company");
        assert_eq!(lookup.abuse, None, "{what}: abuse");
    };
    let served = client.lookup("66.249.66.1").await.expect("lookup");
    let company = served.company.as_deref().expect("a served company");
    assert_eq!(company.name, "Google LLC", "a served company reads as served");
    assert_eq!(company.r#type.as_deref(), Some("business"));
    let abuse = served.abuse.as_deref().expect("a served contact");
    assert_eq!(abuse.email, "network-abuse@google.com", "a served contact too");
    assert_eq!(abuse.name.as_deref(), Some("Abuse"));
    let lookup = client.lookup("45.83.91.1").await.expect("an answer without them");
    empty(&lookup, "a lookup");
    assert_eq!(lookup.asn.name, "M247 Europe SRL", "the rest of the answer reads as served");
    assert_eq!(lookup.hostname, "");
    let myip = client.my_ip().await.expect("my_ip without them");
    empty(&myip, "my_ip");
    let again = client.lookup("45.83.91.1").await.expect("from the cache");
    empty(&again, "the cache");

    let mut batch =
        client.lookup_batch(["66.249.66.1", "8.8.4.4"], BatchOptions::new().concurrency(1)).await;
    let full = batch.swap_remove("66.249.66.1").expect("answered").expect("a batch entry");
    let company = full.company.as_deref().expect("a batch entry's company");
    assert_eq!(company.domain, "google.com", "a batch entry that serves them");
    let plain = batch.swap_remove("8.8.4.4").expect("answered").expect("a batch entry");
    empty(&plain, "a batch entry");
}

/// A company or an abuse contact the wire does serve is read as strictly as it
/// was when the spec required it: `null` and no object fail, and so does an
/// object short of its own required members (the company's `name` and
/// `domain`, the contact's `email`).
#[tokio::test]
async fn a_company_or_abuse_that_is_unreadable_is_a_retried_server_error() {
    let wrong = [
        ("company", "null", serde_json::Value::Null),
        ("company", "a string", serde_json::json!("M247")),
        ("company", "a number", serde_json::json!(1)),
        ("company", "a boolean", serde_json::json!(false)),
        ("company", "an empty list", serde_json::json!([])),
        ("company", "no name", serde_json::json!({ "domain": "m247.ro" })),
        ("company", "no domain", serde_json::json!({ "name": "M247" })),
        ("company", "an empty object", serde_json::json!({})),
        ("company", "a null name", serde_json::json!({ "name": null, "domain": "m247.ro" })),
        ("abuse", "null", serde_json::Value::Null),
        ("abuse", "a string", serde_json::json!("abuse@m247.ro")),
        ("abuse", "a number", serde_json::json!(1)),
        ("abuse", "a boolean", serde_json::json!(false)),
        ("abuse", "an empty list", serde_json::json!([])),
        ("abuse", "an empty object", serde_json::json!({})),
        ("abuse", "a null email", serde_json::json!({ "email": null })),
    ];
    for (member, kind, value) in wrong {
        let mut body = answer_value("9.9.9.9");
        body[member] = value;
        let stub = Stub::start([("/9.9.9.9".to_owned(), Route::ok(body.to_string()))]).await;
        let client = stub.client().no_cache().retries(0).build().expect("build");

        let err = client.lookup("9.9.9.9").await.expect_err("an unreadable member");

        assert_eq!(err.kind(), ErrorKind::ServerError, "{member} as {kind}: {err}");
        assert_eq!(err.status(), Some(200), "{member} as {kind}: the status");

        let results = serde_json::json!({ "9.9.9.9": body, "8.8.4.4": answer_value("8.8.4.4") });
        let batch = serde_json::json!({ "results": results, "errors": {} });
        let stub = Stub::start([]).await;
        stub.sequence("/batch", [Route::ok(batch.to_string())]);
        let client = stub.client().retries(0).build().expect("build");

        let mut answers = client.lookup_batch(["9.9.9.9", "8.8.4.4"], BatchOptions::new()).await;

        let Err(err) = answers.swap_remove("9.9.9.9").expect("answered") else {
            panic!("{member} as {kind}: a batch entry read as an answer")
        };
        assert_eq!(err.kind(), ErrorKind::ServerError, "{member} as {kind}: {err}");
        answers.swap_remove("8.8.4.4").expect("answered").expect("the other entry");
    }
}

/// A 2xx a call cannot read is no answer: the server_error an outage is,
/// carrying the status, and retried like one.
#[tokio::test]
async fn an_answer_a_call_cannot_read_is_a_retried_server_error() {
    const BODIES: [(&str, &str); 9] = [
        ("an HTML page", "<html>gateway</html>"),
        ("a cut-off body", r#"{"ip":"9.9.9.9","is_b"#),
        ("an empty body", ""),
        ("an array", "[]"),
        ("a string", r#""x""#),
        ("null", "null"),
        ("an empty object", "{}"),
        (
            "members of the wrong type",
            r#"{"ip":9,"is_bogon":"no","results":[],"asn":"x","domain":5,"org_id":5}"#,
        ),
        (
            "entries without their members",
            r#"{"ip":"9.9.9.9","results":{"9.9.9.9":{}},"errors":{},"asn":9009,"domain":"example.com","apikey":{}}"#,
        ),
    ];
    const CALLS: [(&str, &str); 6] = [
        ("lookup", "/9.9.9.9"),
        ("lookup_asn", "/asn/9009"),
        ("lookup_domain", "/domain/example.com"),
        ("my_ip", "/myip"),
        ("my_entitlement", "/api/v1/entitlement"),
        ("lookup_batch", "/batch"),
    ];
    // Each case waits out two backoffs, so they run side by side.
    let mut cases = tokio::task::JoinSet::new();
    for (call, path) in CALLS {
        for (name, body) in BODIES {
            cases.spawn(async move {
                let stub = Stub::start([]).await;
                stub.sequence(path, [Route::ok(body), Route::ok(body), Route::ok(body)]);
                let client = stub.client().no_cache().retries(2).build().expect("build");
                let outcome = match call {
                    "lookup" => client.lookup("9.9.9.9").await.map(drop),
                    "lookup_asn" => client.lookup_asn(9009).await.map(drop),
                    "lookup_domain" => client.lookup_domain("example.com").await.map(drop),
                    "my_ip" => client.my_ip().await.map(drop),
                    "my_entitlement" => client.my_entitlement().await.map(drop),
                    _ => {
                        let mut answers =
                            client.lookup_batch(["9.9.9.9"], BatchOptions::new()).await;
                        answers.swap_remove("9.9.9.9").expect("answered").map(drop)
                    }
                };
                let Err(err) = outcome else { panic!("{call}, {name}: returned an answer") };
                assert_eq!(err.kind(), ErrorKind::ServerError, "{call}, {name}: {err}");
                assert_eq!(err.status(), Some(200), "{call}, {name}: the status");
                // A batch answer whose maps read fails only the entry it cannot
                // read, which is not sent again.
                let sends = if call == "lookup_batch" && name == "entries without their members" {
                    1
                } else {
                    3
                };
                assert_eq!(stub.count(), sends, "{call}, {name}: retried like an outage");
            });
        }
    }
    while let Some(case) = cases.join_next().await {
        case.expect("case");
    }
}

/// A batch entry, or an entry's error, this version cannot read is that
/// address's error alone: the rest of the chunk is answered, and the chunk is
/// sent once.
#[tokio::test]
async fn a_batch_entry_it_cannot_read_fails_only_its_address() {
    let served = format!(r#""8.8.4.4":{}"#, answer("8.8.4.4"));
    let entries = [
        (
            "a member of the wrong type",
            format!(
                r#""results":{{"9.9.9.9":{{"ip":"9.9.9.9","is_bogon":"no"}},{served}}},"errors":{{}}"#
            ),
        ),
        (
            "an entry without its members",
            format!(r#""results":{{"9.9.9.9":{{}},{served}}},"errors":{{}}"#),
        ),
        ("a null entry", format!(r#""results":{{"9.9.9.9":null,{served}}},"errors":{{}}"#)),
        (
            "an entry that is no object",
            format!(r#""results":{{"9.9.9.9":5,{served}}},"errors":{{}}"#),
        ),
        (
            "an entry error that is no object",
            format!(r#""results":{{{served}}},"errors":{{"9.9.9.9":5}}"#),
        ),
        (
            "an entry error without its status",
            format!(r#""results":{{{served}}},"errors":{{"9.9.9.9":{{"error":"x"}}}}"#),
        ),
    ];
    for (name, entries) in entries {
        let stub = Stub::start([]).await;
        stub.sequence("/batch", [Route::ok(format!("{{{entries}}}"))]);
        let client = stub.client().retries(2).build().expect("build");

        let mut answers = client.lookup_batch(["9.9.9.9", "8.8.4.4"], BatchOptions::new()).await;

        let Err(err) = answers.swap_remove("9.9.9.9").expect("answered") else {
            panic!("{name}: read as an answer")
        };
        assert_eq!(err.kind(), ErrorKind::ServerError, "{name}: {err}");
        assert_eq!(err.status(), Some(200), "{name}: the status");
        let served = answers.swap_remove("8.8.4.4").expect("answered").expect(name);
        assert_eq!(served.ip, "8.8.4.4", "{name}: the other entry");
        assert_eq!(stub.count(), 1, "{name}: the chunk sent again");
        client.lookup("8.8.4.4").await.expect("the served entry, from the cache");
        assert_eq!(stub.count(), 1, "{name}: the served entry was not cached");
    }
}

/// Bearer only, on a lookup and on a batch's POST alike, and nothing at all
/// from a client built without a key.
#[tokio::test]
async fn a_lookup_and_a_batch_carry_the_key_as_a_bearer_token_or_nothing() {
    let stub = Stub::start(Stub::ok_routes(&["1.1.1.1", "8.8.8.8"])).await;
    for client in [stub.client(), stub.anonymous()] {
        let client = client.no_cache().build().expect("build");
        client.lookup("1.1.1.1").await.expect("lookup");
        let answers = client.lookup_batch(["1.1.1.1", "8.8.8.8"], BatchOptions::new()).await;
        assert!(answers.values().all(Result::is_ok), "{answers:?}");
    }

    let calls = stub.requests();
    assert_eq!(calls.len(), 4);
    let bearer = format!("Bearer {KEY}");
    for (i, call) in calls.iter().enumerate() {
        let want = if i < 2 { Some(bearer.as_str()) } else { None };
        assert_eq!(call.header("authorization"), want, "{} {}", call.method, call.path);
        assert_eq!(call.header("x-api-key"), None, "{}", call.path);
        let target = call.header("x-stub-target").unwrap_or_default();
        assert!(!target.contains("apikey"), "the key went into the query string: {target}");
    }
}

#[test]
fn the_builder_rejects_unusable_options() {
    assert!(Client::builder().concurrency(0).build().is_err());
    assert!(Client::builder().cache(0, Duration::from_secs(60)).build().is_err());
    assert!(Client::builder().cache(10, Duration::ZERO).build().is_err());
    assert!(Client::builder().timeout(Duration::ZERO).build().is_err());
    assert!(Client::builder().base_url("not a url").build().is_err());
    assert!(Client::builder().base_url("/relative").build().is_err());
}

#[tokio::test]
async fn an_ipv6_address_survives_the_path_template() {
    let stub = Stub::start([served("2606:4700:4700::1111")]).await;
    let client = stub.client().build().expect("build");

    let result = client.lookup("2606:4700:4700::1111").await.expect("lookup");

    assert_eq!(result.ip, "2606:4700:4700::1111");
}

/// An empty `error` beside an `rc` read as the empty message, so the error
/// said only its status.
#[tokio::test]
async fn an_empty_error_message_gives_way_to_the_rc() {
    let stub = Stub::start([(
        "/9.9.9.9".to_owned(),
        Route::json(429, r#"{"error":"","rc":"QUOTA_EXCEEDED"}"#),
    )])
    .await;
    let client = stub.client().build().expect("build");

    let err = client.lookup("9.9.9.9").await.expect_err("a spent quota");

    assert_eq!(err.kind(), ErrorKind::QuotaExceeded);
    assert!(err.to_string().contains("QUOTA_EXCEEDED"), "{err}");
}

/// The API answers an AS or a domain at `GET /{ip}` too, in a shape a lookup
/// cannot read, so `lookup` refuses anything but an address before sending it,
/// pointing at the calls that take one. A batch's addresses are the API's to
/// refuse, entry by entry.
#[tokio::test]
async fn a_lookup_refuses_what_is_not_an_ip_address_before_sending_it() {
    let stub = Stub::start([]).await;
    let client = stub.client().retries(2).build().expect("build");

    for input in ["AS15169", "15169", "example.com", "", " 1.1.1.1", "1.1.1.1/32", "10.0.0.1%eth0"]
    {
        let err = client.lookup(input).await.expect_err(input);
        assert_eq!(err.kind(), ErrorKind::BadRequest, "{input:?}: {err}");
        assert!(!err.retryable(), "{input:?}: retrying cannot make it an address");
        assert_eq!(
            err.message(),
            "not an IP address: look up an AS with lookup_asn, and a domain with lookup_domain",
            "{input:?}"
        );
    }
    assert_eq!(stub.count(), 0, "a refused lookup still sent a request");

    let answers = client.lookup_batch(["example.com", "10.0.0.1"], BatchOptions::new()).await;
    let refused = answers["example.com"].as_ref().expect_err("the API refuses it per entry");
    assert_eq!(refused.status(), Some(400), "{refused}");
    assert_eq!(stub.calls(), ["/batch"], "a batch's entries are sent as given");
}

/// Every call goes to the base URL the client was built with, never to the host
/// the spec names for an operation: a generator that honored the spec's
/// per-path `servers` sent lookups to production whatever the base URL said.
#[tokio::test]
async fn every_lookup_goes_to_the_clients_base_url() {
    let asn = r#"{"asn":9009,"name":"M247 Europe SRL","country":"RO","registry":"ripe","allocated":"2005-06-06","domain":"m247global.com"}"#;
    let domain = r#"{"domain":"example.com","is_registered":true,"has_a":true,"has_aaaa":true,"has_mx":true,"has_ns":true,"has_cname":false}"#;
    let stub = Stub::start([
        served("146.70.116.130"),
        served("8.8.8.8"),
        ("/asn/9009".to_owned(), Route::ok(asn)),
        ("/domain/example.com".to_owned(), Route::ok(domain)),
        ("/myip".to_owned(), Route::ok(answer("146.70.116.130"))),
    ])
    .await;
    let client = stub.client().no_cache().build().expect("build");

    client.lookup("146.70.116.130").await.expect("lookup");
    client.lookup_asn(9009).await.expect("lookup_asn");
    client.lookup_domain("example.com").await.expect("lookup_domain");
    client.my_ip().await.expect("my_ip");
    let answers = client.lookup_batch(["146.70.116.130", "8.8.8.8"], BatchOptions::new()).await;
    assert!(answers.values().all(Result::is_ok), "{answers:?}");

    assert_eq!(
        stub.calls(),
        ["/146.70.116.130", "/asn/9009", "/domain/example.com", "/myip", "/batch"]
    );
}

/// The AS number goes out as given, all 32 bits of it, and each call is its own
/// request: an AS answer has no address to cache it under.
#[tokio::test]
async fn an_as_lookup_sends_its_number_as_given_and_is_never_cached() {
    let body = r#"{"asn":9009,"name":"M247 Europe SRL","country":"RO","registry":"ripe","allocated":"2005-06-06","domain":"m247global.com"}"#;
    let stub = Stub::start([("/asn/9009".to_owned(), Route::ok(body))]).await;
    let client = stub.client().build().expect("build");

    let first = client.lookup_asn(9009).await.expect("lookup_asn");
    client.lookup_asn(9009).await.expect("lookup_asn");
    client.lookup_asn(u32::MAX).await.expect_err("an AS the stub does not know");

    assert_eq!(first.asn, 9009);
    assert_eq!(first.r#type, None, "a member the plan omits must be None");
    assert_eq!(stub.calls(), ["/asn/9009", "/asn/9009", "/asn/4294967295"]);
}

/// A domain is sent as given, escaped so that it stays one path segment, and is
/// never cached either.
#[tokio::test]
async fn a_domain_lookup_escapes_its_domain_and_is_never_cached() {
    let body = r#"{"domain":"example.com","is_registered":true,"has_a":true,"has_aaaa":true,"has_mx":true,"has_ns":true,"has_cname":false}"#;
    let stub = Stub::start([("/domain/example.com".to_owned(), Route::ok(body))]).await;
    let client = stub.client().build().expect("build");

    let first = client.lookup_domain("example.com").await.expect("lookup_domain");
    client.lookup_domain("example.com").await.expect("lookup_domain");
    client.lookup_domain("a/b?c").await.expect_err("a domain the stub does not know");

    assert!(first.is_registered);
    assert_eq!(first.is_disposable, None, "a member the plan omits must be None");
    assert_eq!(stub.count(), 3, "a domain answer was cached");
    assert_eq!(stub.target("/domain/a/b?c").as_deref(), Some("/domain/a%2Fb%3Fc"));
}

/// A paid domain answer whose `ip_ranges` takes `ranges` and, when given, `domains`.
fn domain_with_ip_ranges(domains: Option<&str>, ranges: &str) -> String {
    let domains = domains.map(|d| format!(r#""domains":{d},"#)).unwrap_or_default();
    format!(
        r#"{{"domain":"zoom.us","is_registered":true,"has_a":true,"has_aaaa":true,"has_mx":true,"has_ns":true,"has_cname":false,"ip_ranges":{{"domain":"zoom.us","redirects_to":"","total":3,"ipv4":768,{domains}"ranges":{ranges}}}}}"#
    )
}

/// The domains an organization's ranges are listed under, and the domain each
/// range is listed under, read back as served; either left out reads as absent,
/// never as an empty list or an empty string.
#[tokio::test]
async fn an_ip_ranges_answer_reads_its_domains_and_each_ranges_domain() {
    let served = domain_with_ip_ranges(
        Some(
            r#"[{"domain":"zoom.us","total":2,"ipv4":512},{"domain":"zoom.com","total":1,"ipv4":256}]"#,
        ),
        r#"[{"range":"3.7.35.0/25","name":"A","country":"US","domain":"zoom.us"},{"range":"8.5.128.0/23","name":"B","country":"US","domain":"zoom.com"},{"range":"2600:9000::/32","name":"C","country":"US"}]"#,
    );
    let bare =
        domain_with_ip_ranges(None, r#"[{"range":"3.7.35.0/25","name":"A","country":"US"}]"#);
    let stub = Stub::start([
        ("/domain/zoom.us".to_owned(), Route::ok(served)),
        ("/domain/zoom.com".to_owned(), Route::ok(bare)),
    ])
    .await;
    let client = stub.client().build().expect("build");

    let grouped = client.lookup_domain("zoom.us").await.expect("lookup_domain");
    let ranges = grouped.ip_ranges.expect("ip_ranges");
    let domains = ranges.domains.expect("domains");
    assert_eq!(domains.len(), 2);
    assert_eq!(
        (domains[0].domain.as_str(), domains[0].total, domains[0].ipv4),
        ("zoom.us", 2, 512)
    );
    assert_eq!(
        (domains[1].domain.as_str(), domains[1].total, domains[1].ipv4),
        ("zoom.com", 1, 256)
    );
    assert_eq!(ranges.total, 3);
    let listed: Vec<Option<&str>> = ranges.ranges.iter().map(|r| r.domain.as_deref()).collect();
    assert_eq!(listed, [Some("zoom.us"), Some("zoom.com"), None]);

    let single = client.lookup_domain("zoom.com").await.expect("lookup_domain");
    let ranges = single.ip_ranges.expect("ip_ranges");
    assert_eq!(ranges.domains, None, "an absent domains must read as absent, not as []");
    assert_eq!(ranges.ranges[0].domain, None, "an absent domain must read as absent, not as \"\"");
}

/// A `domains` or a range's `domain` of a shape the API never serves is the
/// API's own fault, as a `ranges` entry without its members is: a retried
/// `ServerError` carrying the 200.
#[tokio::test]
async fn a_bad_ip_ranges_domains_or_range_domain_is_a_retried_server_error() {
    const RANGE: &str = r#"{"range":"3.7.35.0/25","name":"A","country":"US"}"#;
    let entry = |member: &str| format!("[{member}]");
    let with_domains = |domains: &str| domain_with_ip_ranges(Some(domains), &entry(RANGE));
    let with_range = |range: &str| domain_with_ip_ranges(None, &entry(range));
    let cases = [
        // What a bad `ranges` entry does today, the shapes below follow.
        ("a range without its country", with_range(r#"{"range":"3.7.35.0/25","name":"A"}"#)),
        ("a null range", domain_with_ip_ranges(None, "[null]")),
        (
            "a range whose name is a number",
            with_range(r#"{"range":"3.7.35.0/25","name":5,"country":"US"}"#),
        ),
        ("domains that is an object", with_domains("{}")),
        ("domains that is a string", with_domains(r#""zoom.us""#)),
        ("a null domains entry", with_domains("[null]")),
        ("an entry without domain", with_domains(r#"[{"total":1,"ipv4":256}]"#)),
        ("an entry without total", with_domains(r#"[{"domain":"zoom.us","ipv4":256}]"#)),
        ("an entry without ipv4", with_domains(r#"[{"domain":"zoom.us","total":1}]"#)),
        (
            "an entry whose domain is a number",
            with_domains(r#"[{"domain":5,"total":1,"ipv4":256}]"#),
        ),
        (
            "an entry whose total is a string",
            with_domains(r#"[{"domain":"zoom.us","total":"x","ipv4":256}]"#),
        ),
        (
            "an entry whose ipv4 is fractional",
            with_domains(r#"[{"domain":"zoom.us","total":1,"ipv4":1.5}]"#),
        ),
        (
            "a range whose domain is a number",
            with_range(r#"{"range":"3.7.35.0/25","name":"A","country":"US","domain":5}"#),
        ),
        (
            "a range whose domain is an object",
            with_range(r#"{"range":"3.7.35.0/25","name":"A","country":"US","domain":{}}"#),
        ),
    ];
    // Each case waits out two backoffs, so they run side by side.
    let mut checks = tokio::task::JoinSet::new();
    for (name, body) in cases {
        checks.spawn(async move {
            let stub = Stub::start([("/domain/zoom.us".to_owned(), Route::ok(body))]).await;
            let client = stub.client().retries(2).build().expect("build");
            let Err(err) = client.lookup_domain("zoom.us").await else {
                panic!("{name}: read as an answer")
            };
            assert_eq!(err.kind(), ErrorKind::ServerError, "{name}: {err}");
            assert_eq!(err.status(), Some(200), "{name}: the status");
            assert_eq!(stub.count(), 3, "{name}: retried like an outage");
        });
    }
    while let Some(check) = checks.join_next().await {
        check.expect("case");
    }
}

const ENTITLEMENT_BODY: &str = r#"{
  "org_id": "85bb51e4-2eb6-4a31-8e4d-02ba8b98fe61",
  "apikey": {
    "id": "0ab424cc-7619-4dad-b027-afacdc2cedb0",
    "expires": null,
    "allowed_cidrs": []
  },
  "plan": {"key": "max", "name": "Max", "tier": "max"},
  "usage": {
    "requests": 580,
    "quota": 5000000,
    "hard_limit": null,
    "window_start": "2026-09-04T07:00:00Z",
    "window_end": "2026-10-04T07:00:00Z"
  }
}"#;

#[tokio::test]
async fn my_ip_looks_up_the_calling_address() {
    let stub = Stub::start([("/myip".to_owned(), Route::ok(answer("45.83.91.1")))]).await;
    let client = stub.client().build().expect("build");

    let answer = client.my_ip().await.expect("my_ip");

    assert_eq!(answer.ip, "45.83.91.1");
    assert!(!answer.is_bogon);
}

/// The cache is keyed by address, and which address this is IS the question.
#[tokio::test]
async fn my_ip_is_not_cached() {
    let stub = Stub::start([("/myip".to_owned(), Route::ok(answer("45.83.91.1")))]).await;
    let client = stub.client().build().expect("build");

    client.my_ip().await.expect("my_ip");
    client.my_ip().await.expect("my_ip");

    assert_eq!(stub.count(), 2);
}

#[tokio::test]
async fn my_entitlement_reports_the_plan_and_the_usage() {
    let stub = Stub::start([("/api/v1/entitlement".to_owned(), Route::ok(ENTITLEMENT_BODY))]).await;
    let client = stub.client().build().expect("build");

    let ent = client.my_entitlement().await.expect("my_entitlement");

    assert_eq!(ent.plan.key, "max");
    assert_eq!(ent.plan.tier, "max");
    assert_eq!(ent.plan.name, "Max");
    assert_eq!(ent.usage.requests, 580);
    assert_eq!(ent.usage.quota, 5_000_000);
    // None means NEVER stop, which is not the same as a limit of zero.
    assert_eq!(ent.usage.hard_limit, None);
    assert!(ent.apikey.allowed_cidrs.is_empty());
    assert_eq!(ent.apikey.expires, None);
}

/// `tier` is a vocabulary the API may extend, so a plan whose tier no release
/// lists reads, the tier as served.
#[tokio::test]
async fn a_tier_this_release_was_not_built_with_reads() {
    let body = ENTITLEMENT_BODY.replace(
        r#""key": "max", "name": "Max", "tier": "max""#,
        r#""key": "data", "name": "Data", "tier": "data""#,
    );
    let stub = Stub::start([("/api/v1/entitlement".to_owned(), Route::ok(body))]).await;
    let client = stub.client().build().expect("build");

    let ent = client.my_entitlement().await.expect("my_entitlement");

    assert_eq!([ent.plan.key, ent.plan.name, ent.plan.tier], ["data", "Data", "data"]);
}

/// The whole point is what has been spent.
#[tokio::test]
async fn my_entitlement_is_not_cached() {
    let stub = Stub::start([("/api/v1/entitlement".to_owned(), Route::ok(ENTITLEMENT_BODY))]).await;
    let client = stub.client().build().expect("build");

    client.my_entitlement().await.expect("my_entitlement");
    client.my_entitlement().await.expect("my_entitlement");

    assert_eq!(stub.count(), 2);
}

#[tokio::test]
async fn my_entitlement_surfaces_a_missing_key() {
    let stub = Stub::start([(
        "/api/v1/entitlement".to_owned(),
        Route::json(401, r#"{"error":"an API key is required"}"#),
    )])
    .await;
    let client = stub.anonymous().retries(0).build().expect("build");

    let err = client.my_entitlement().await.expect_err("expected an error");
    assert_eq!(err.kind(), ErrorKind::Unauthorized);
    assert_eq!(err.message(), "an API key is required");
}

/// A middleware looks the visitor up on every request a page fires, all at once,
/// so concurrent misses for one address must share one request.
#[tokio::test]
async fn concurrent_misses_for_one_address_share_one_request() {
    let stub = Stub::start_with_delay([served("45.83.91.1")], Duration::from_millis(200)).await;
    let client = stub.client().build().expect("build");

    let answers =
        futures_util::future::join_all((0..20).map(|_| client.lookup("45.83.91.1"))).await;

    assert_eq!(stub.count(), 1, "20 concurrent callers sent {} requests", stub.count());
    for answer in answers {
        assert_eq!(answer.expect("every caller is answered").ip, "45.83.91.1");
    }
}

/// A failure is handed to every caller waiting on it and cached for none, so the
/// next call asks again.
#[tokio::test]
async fn a_shared_failure_reaches_every_waiter_and_is_not_cached() {
    let stub = Stub::start_with_delay([], Duration::from_millis(200)).await;
    stub.sequence(
        "/45.83.91.1",
        [Route::json(403, r#"{"error":"forbidden"}"#), Route::ok(answer("45.83.91.1"))],
    );
    let client = stub.client().build().expect("build");

    let answers = futures_util::future::join_all((0..5).map(|_| client.lookup("45.83.91.1"))).await;

    assert_eq!(stub.count(), 1);
    for answer in answers {
        assert_eq!(answer.expect_err("the one request failed").kind(), ErrorKind::Forbidden);
    }
    assert_eq!(client.lookup("45.83.91.1").await.expect("asked again").ip, "45.83.91.1");
    assert_eq!(stub.count(), 2, "the failure was cached");
}

/// A batch awaits the lookup already in flight for one of its addresses rather
/// than sending that address again.
#[tokio::test]
async fn a_batch_awaits_a_lookup_in_flight() {
    let stub = Stub::start_with_delay([served("45.83.91.1"), served("45.83.91.2")], STAGGER).await;
    let client = stub.client().build().expect("build");

    let (single, batch) = tokio::join!(client.lookup("45.83.91.1"), async {
        tokio::time::sleep(STAGGER / 4).await;
        client.lookup_batch(["45.83.91.1", "45.83.91.2"], BatchOptions::new()).await
    });

    single.expect("the lookup");
    assert!(batch.values().all(Result::is_ok), "{batch:?}");
    let calls = stub.requests();
    assert_eq!(calls.len(), 2, "{:?}", stub.calls());
    let posted = calls.iter().find(|call| call.path == "/batch").expect("the batch was sent");
    assert!(!posted.body.contains("45.83.91.1"), "the batch sent it again: {}", posted.body);
}

/// A lookup awaits the batch in flight that carries its address.
#[tokio::test]
async fn a_lookup_awaits_a_batch_in_flight() {
    let stub = Stub::start_with_delay([served("45.83.91.1"), served("45.83.91.2")], STAGGER).await;
    let client = stub.client().build().expect("build");

    let (batch, single) = tokio::join!(
        client.lookup_batch(["45.83.91.1", "45.83.91.2"], BatchOptions::new()),
        async {
            tokio::time::sleep(STAGGER / 4).await;
            client.lookup("45.83.91.2").await
        }
    );

    assert!(batch.values().all(Result::is_ok), "{batch:?}");
    assert_eq!(single.expect("the lookup").ip, "45.83.91.2");
    assert_eq!(stub.calls(), ["/batch"]);
}

/// A lookup that joined a batch takes the batch's answer for its address, a
/// failed one included, which the cache never holds for it to fall back on.
#[tokio::test]
async fn a_lookup_takes_the_failure_of_the_batch_it_joined() {
    let refused = ("/45.83.91.2".to_owned(), Route::json(403, r#"{"error":"forbidden"}"#));
    let stub = Stub::start_with_delay([served("45.83.91.1"), refused], STAGGER).await;
    let client = stub.client().build().expect("build");

    let (_, single) = tokio::join!(
        client.lookup_batch(["45.83.91.1", "45.83.91.2"], BatchOptions::new()),
        async {
            tokio::time::sleep(STAGGER / 4).await;
            client.lookup("45.83.91.2").await
        }
    );

    assert_eq!(single.expect_err("the batch's failure").kind(), ErrorKind::Forbidden);
    assert_eq!(stub.calls(), ["/batch"]);
}

/// Dropping the caller that leads a request must not fail the others waiting on
/// it: one of them asks again.
#[tokio::test]
async fn a_waiter_outlives_the_caller_it_joined() {
    let stub = Stub::start_with_delay([served("45.83.91.1")], STAGGER).await;
    let client = stub.client().build().expect("build");

    let leader = tokio::time::timeout(STAGGER / 2, client.lookup("45.83.91.1"));
    let waiter = async {
        tokio::time::sleep(STAGGER / 4).await;
        client.lookup("45.83.91.1").await
    };
    let (dropped, answer) = tokio::join!(leader, waiter);

    assert!(dropped.is_err(), "the leader should have been cut off");
    assert_eq!(answer.expect("the waiter asked again").ip, "45.83.91.1");
    assert_eq!(stub.count(), 2);
}

/// Without a cache every lookup is served, as `no_cache` promises.
#[tokio::test]
async fn a_client_without_a_cache_shares_nothing() {
    let stub = Stub::start_with_delay([served("45.83.91.1")], Duration::from_millis(100)).await;
    let client = stub.client().no_cache().build().expect("build");

    futures_util::future::join_all((0..3).map(|_| client.lookup("45.83.91.1"))).await;
    let batch = || client.lookup_batch(["45.83.91.1"], BatchOptions::new());
    tokio::join!(batch(), batch());

    assert_eq!(stub.calls(), ["/45.83.91.1", "/45.83.91.1", "/45.83.91.1", "/batch", "/batch"]);
}

/// No attempt can meet a zero timeout, so it is refused where it is set, before a
/// bogon or a cache hit can answer without a request to fail.
#[tokio::test]
async fn a_zero_per_call_timeout_is_refused_before_anything_answers() {
    let stub = Stub::start([served("45.83.91.1")]).await;
    let client = stub.client().build().expect("build");
    client.lookup("45.83.91.1").await.expect("warm the cache");
    let zero = || LookupOptions::new().timeout(Duration::ZERO);

    for (call, answer) in [
        ("a served address", client.lookup_with("45.83.91.2", zero()).await.map(drop)),
        ("a bogon", client.lookup_with("10.0.0.1", zero()).await.map(drop)),
        ("a cache hit", client.lookup_with("45.83.91.1", zero()).await.map(drop)),
        ("lookup_asn", client.lookup_asn_with(9009, zero()).await.map(drop)),
        ("lookup_domain", client.lookup_domain_with("example.com", zero()).await.map(drop)),
        ("my_ip", client.my_ip_with(zero()).await.map(drop)),
        ("my_entitlement", client.my_entitlement_with(zero()).await.map(drop)),
    ] {
        let err = answer.expect_err(call);
        assert_eq!(err.kind(), ErrorKind::BadRequest, "{call}: {err}");
    }
    let batch = client
        .lookup_batch(["10.0.0.1", "45.83.91.1"], BatchOptions::new().timeout(Duration::ZERO))
        .await;
    for (ip, answer) in batch {
        assert_eq!(answer.expect_err(&ip).kind(), ErrorKind::BadRequest, "{ip}");
    }
    assert_eq!(stub.count(), 1, "a refused call still sent a request");
}

#[test]
fn the_default_base_url_is_the_api_host() {
    assert_eq!(internetdata::DEFAULT_BASE_URL, "https://api.internetdata.io");
}

/// What leaves the client, by the host each request names: a lookup and a
/// database call go to the API host, and an OAuth request to its apex.
#[tokio::test]
async fn an_oauth_request_names_the_apex_and_a_lookup_the_api_host() {
    let stub = Stub::start([
        served("146.70.116.130"),
        ("/api/v2/database/list".to_owned(), Route::ok(r#"{"databases":[]}"#)),
        ("/oauth/revoke".to_owned(), Route::ok("")),
    ])
    .await;
    let port = stub.base_url.rsplit(':').next().expect("a port").to_owned();
    let local = std::net::SocketAddr::from(([127, 0, 0, 1], 0));
    let http = reqwest::Client::builder()
        .resolve("api.example.test", local)
        .resolve("example.test", local)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("http client");
    let client = Client::builder()
        .base_url(format!("http://api.example.test:{port}"))
        .http_client(http)
        .build()
        .expect("build");

    client.lookup("146.70.116.130").await.expect("lookup");
    client.database().list().await.expect("list");
    client.oauth().revoke("cid", "token").await.expect("revoke");

    let hosts: Vec<(String, String)> = stub
        .requests()
        .into_iter()
        .map(|call| (call.path.clone(), call.header("host").unwrap_or_default().to_owned()))
        .collect();
    let api = format!("api.example.test:{port}");
    let apex = format!("example.test:{port}");
    assert_eq!(
        hosts,
        [
            ("/146.70.116.130".to_owned(), api.clone()),
            ("/api/v2/database/list".to_owned(), api),
            ("/oauth/revoke".to_owned(), apex),
        ]
    );
}

/// A login in the base URL was written for the API host, so an OAuth request to
/// the apex carries none of it.
#[tokio::test]
async fn a_login_for_the_api_host_is_not_sent_to_the_apex() {
    let stub =
        Stub::start([served("146.70.116.130"), ("/oauth/revoke".to_owned(), Route::ok(""))]).await;
    let port = stub.base_url.rsplit(':').next().expect("a port").to_owned();
    let local = std::net::SocketAddr::from(([127, 0, 0, 1], 0));
    let http = reqwest::Client::builder()
        .resolve("api.example.test", local)
        .resolve("example.test", local)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("http client");
    let client = Client::builder()
        .base_url(format!("http://someone:hunter2@api.example.test:{port}"))
        .http_client(http)
        .build()
        .expect("build");

    client.lookup("146.70.116.130").await.expect("lookup");
    client.oauth().revoke("cid", "token").await.expect("revoke");

    let sent: Vec<(String, bool)> = stub
        .requests()
        .iter()
        .map(|call| (call.path.clone(), call.header("authorization").is_some()))
        .collect();
    assert_eq!(sent, [("/146.70.116.130".to_owned(), true), ("/oauth/revoke".to_owned(), false)]);
}

/// Awaits a call that must fail, and how long it took to.
async fn stalled<T: std::fmt::Debug>(
    call: impl Future<Output = Result<T, Error>>,
) -> (Error, Duration) {
    let start = Instant::now();
    let err = call.await.expect_err("a stalled origin cannot have answered");
    (err, start.elapsed())
}

/// A timeout is the crate's own retryable transport error, and says it timed out.
fn assert_timed_out(call: &str, err: &Error) {
    assert_eq!(err.kind(), ErrorKind::Network, "{call}: {err}");
    assert!(err.retryable(), "{call}: a timeout is worth another attempt");
    assert!(err.message().contains("timed out"), "{call}: {}", err.message());
}

/// A paid domain answer's network on each address, reverse IP, nameserver and
/// mail server domains, company, home page, redirects and backlinks are read as
/// served, and each is `None` on the free plan rather than an empty value. The
/// deprecated `cohosted_domains` still reads as it did.
#[tokio::test]
#[allow(deprecated)]
async fn a_paid_domain_answers_hosting_page_and_links_are_read() {
    let corpus = support::corpus::load();
    let body = |name: &str| {
        let case = corpus.lookup.iter().find(|c| c.name == name).expect(name);
        case.body.to_string()
    };
    let stub = Stub::start([]).await;
    stub.sequence(
        "/domain/example.com",
        [Route::ok(body("domain-paid-answer")), Route::ok(body("domain-free-answer"))],
    );
    let client = stub.client().no_cache().build().expect("build");

    let paid = client.lookup_domain("example.com").await.expect("paid");
    let hosting = paid.hosting.expect("hosting");
    assert_eq!(hosting.len(), 2);
    assert_eq!(hosting[1].ip, "2001:db8::10");
    assert_eq!(hosting[1].asn.prefix, "2001:db8::/32");
    assert_eq!(hosting[0].asn.asn, 64496);
    let reverse_ip = paid.reverse_ip.expect("reverse_ip");
    assert_eq!(
        (reverse_ip.ip.as_str(), reverse_ip.total, reverse_ip.domains.len()),
        ("192.0.2.10", 3, 3)
    );
    let cohosted = paid.cohosted_domains.expect("cohosted_domains");
    assert_eq!(
        (cohosted.ip.as_str(), cohosted.total, cohosted.domains.len()),
        ("192.0.2.10", 3, 3)
    );
    let reverse_ns = paid.reverse_ns.expect("reverse_ns");
    assert_eq!((reverse_ns.total, reverse_ns.domains.len()), (0, 0));
    let reverse_mx = paid.reverse_mx.expect("reverse_mx");
    assert_eq!(reverse_mx.total, 1);
    assert_eq!(reverse_mx.domains, ["example.net"]);
    let company = paid.company.expect("company");
    assert_eq!(
        (company.name.as_str(), company.domain.as_str(), company.r#type.as_str()),
        ("Example Corp", "example.com", "business")
    );
    assert_eq!(company.country, "US");
    let web = paid.web.expect("web");
    assert_eq!(web.url, "https://example.com/");
    assert_eq!(web.title, "Example Domain");
    assert_eq!(web.last_seen, "2026-11-18");
    assert_eq!(web.links.total, 1);
    assert_eq!(web.links.hosts, ["www.iana.org"]);
    let redirects = paid.redirects.expect("redirects");
    assert_eq!((redirects.total, redirects.domains.len()), (2, 2));
    let backlinks = paid.backlinks.expect("backlinks");
    assert_eq!(backlinks.total, 3);
    assert_eq!(backlinks.domains[2], "wiki.example");

    let free = client.lookup_domain("example.com").await.expect("free");
    assert!(free.hosting.is_none(), "hosting");
    assert!(free.reverse_ip.is_none(), "reverse_ip");
    assert!(free.cohosted_domains.is_none(), "cohosted_domains");
    assert!(free.reverse_ns.is_none(), "reverse_ns");
    assert!(free.reverse_mx.is_none(), "reverse_mx");
    assert!(free.company.is_none(), "company");
    assert!(free.web.is_none(), "web");
    assert!(free.redirects.is_none(), "redirects");
    assert!(free.backlinks.is_none(), "backlinks");
}

/// One of the paid domain members served short of a member it requires, or
/// holding the wrong type, is the answer unreadable, retried like an outage,
/// never an answer with a zero standing in.
#[tokio::test]
async fn a_paid_domain_member_it_cannot_read_is_a_retried_server_error() {
    let corpus = support::corpus::load();
    let paid = corpus.lookup.iter().find(|c| c.name == "domain-paid-answer").expect("case");
    let broken: [(&str, &str, serde_json::Value); 13] = [
        ("a hosting entry short of its asn", "hosting", serde_json::json!([{"ip": "192.0.2.10"}])),
        (
            "a hosting entry's asn short of a key",
            "hosting",
            serde_json::json!([{"ip": "192.0.2.10", "asn": {"asn": 64496}}]),
        ),
        (
            "cohosted_domains total a string",
            "cohosted_domains",
            serde_json::json!({"ip": "192.0.2.10", "total": "3", "domains": []}),
        ),
        (
            "reverse_ip total a string",
            "reverse_ip",
            serde_json::json!({"ip": "192.0.2.10", "total": "3", "domains": []}),
        ),
        (
            "reverse_ip short of its ip",
            "reverse_ip",
            serde_json::json!({"total": 3, "domains": []}),
        ),
        ("reverse_ns short of total", "reverse_ns", serde_json::json!({"domains": []})),
        ("reverse_mx domains null", "reverse_mx", serde_json::json!({"total": 0, "domains": null})),
        (
            "company short of its country",
            "company",
            serde_json::json!({"name": "Example Corp", "domain": "example.com", "type": "business"}),
        ),
        ("company a string", "company", serde_json::json!("Example Corp")),
        (
            "web short of its links",
            "web",
            serde_json::json!({"url": "https://example.com/", "title": "", "description": "", "last_seen": ""}),
        ),
        (
            "web links total a fraction",
            "web",
            serde_json::json!({"url": "", "title": "", "description": "", "last_seen": "",
                "links": {"total": 1.5, "hosts": []}}),
        ),
        ("redirects short of domains", "redirects", serde_json::json!({"total": 2})),
        (
            "backlinks holding a number",
            "backlinks",
            serde_json::json!({"total": 1, "domains": [7]}),
        ),
    ];
    for (name, member, value) in broken {
        let mut body = paid.body.clone();
        body[member] = value;
        let stub = Stub::start([]).await;
        stub.sequence(
            "/domain/example.com",
            [Route::ok(body.to_string()), Route::ok(body.to_string())],
        );
        let client = stub.client().no_cache().retries(1).build().expect("build");
        let err = client.lookup_domain("example.com").await.expect_err(name);
        assert_eq!(err.kind(), ErrorKind::ServerError, "{name}: {err}");
        assert_eq!(err.status(), Some(200), "{name}: the status");
        assert_eq!(stub.count(), 2, "{name}: retried like an outage");
    }
}

/// A paid address answer and an AS's carry `reverse_ip` and `reverse_asn` as
/// served, the deprecated `hosted_domains` beside each, equal; a bogon's carries
/// both, empty.
#[tokio::test]
#[allow(deprecated)]
async fn a_paid_answer_reads_the_reverse_members_beside_their_deprecated_twins() {
    let corpus = support::corpus::load();
    let body =
        |name: &str| corpus.lookup.iter().find(|c| c.name == name).expect(name).body.to_string();
    let stub = Stub::start([
        ("/1.1.1.1".to_owned(), Route::ok(body("paid-services"))),
        ("/asn/9009".to_owned(), Route::ok(body("asn-paid-answer"))),
    ])
    .await;
    let client = stub.client().no_cache().build().expect("build");

    let address = client.lookup("1.1.1.1").await.expect("the address");
    let reverse = address.reverse_ip.as_ref().expect("reverse_ip");
    assert_eq!(reverse.total, 23427);
    assert_eq!(reverse.domains.as_ref().map(Vec::len), Some(10));
    assert_eq!(reverse.domains.as_ref().map(|d| d[1].as_str()), Some("vetusware.com"));
    let twin = address.hosted_domains.as_ref().expect("hosted_domains");
    assert_eq!((twin.total, &twin.domains), (reverse.total, &reverse.domains));

    let asn = client.lookup_asn(9009).await.expect("the AS");
    let reverse = asn.reverse_asn.as_ref().expect("reverse_asn");
    assert_eq!(reverse.total, 51759);
    assert_eq!(
        reverse.domains.as_deref(),
        Some(&["fotopedia.com".to_owned(), "kissfm.ro".to_owned()][..])
    );
    let twin = asn.hosted_domains.as_ref().expect("hosted_domains");
    assert_eq!((twin.total, &twin.domains), (reverse.total, &reverse.domains));

    let bogon = client.lookup("10.0.0.1").await.expect("a bogon");
    let reverse = bogon.reverse_ip.as_ref().expect("a bogon's reverse_ip");
    assert_eq!((reverse.total, reverse.domains.as_deref()), (0, Some(&[][..])));
}

/// `reverse_ip` served short of its `total`, or with a wrong type, and
/// `reverse_asn` the same, are an unreadable answer, retried like an outage.
#[tokio::test]
async fn a_reverse_member_it_cannot_read_is_a_retried_server_error() {
    let corpus = support::corpus::load();
    let case = |name: &str| corpus.lookup.iter().find(|c| c.name == name).expect(name).body.clone();
    let broken = [
        (
            "reverse_ip short of total",
            "/1.1.1.1",
            "paid-services",
            "reverse_ip",
            serde_json::json!({"domains": []}),
        ),
        (
            "reverse_ip total a string",
            "/1.1.1.1",
            "paid-services",
            "reverse_ip",
            serde_json::json!({"total": "1", "domains": []}),
        ),
        (
            "reverse_ip domains holding a number",
            "/1.1.1.1",
            "paid-services",
            "reverse_ip",
            serde_json::json!({"total": 1, "domains": [7]}),
        ),
        (
            "reverse_asn short of total",
            "/asn/9009",
            "asn-paid-answer",
            "reverse_asn",
            serde_json::json!({"domains": []}),
        ),
        (
            "reverse_asn total a string",
            "/asn/9009",
            "asn-paid-answer",
            "reverse_asn",
            serde_json::json!({"total": "2", "domains": []}),
        ),
    ];
    for (name, path, answer, member, value) in broken {
        let mut body = case(answer);
        body[member] = value;
        let stub = Stub::start([]).await;
        stub.sequence(path, [Route::ok(body.to_string()), Route::ok(body.to_string())]);
        let client = stub.client().no_cache().retries(1).build().expect("build");
        let err = match path {
            "/asn/9009" => client.lookup_asn(9009).await.map(drop),
            _ => client.lookup("1.1.1.1").await.map(drop),
        }
        .expect_err(name);
        assert_eq!(err.kind(), ErrorKind::ServerError, "{name}: {err}");
        assert_eq!(err.status(), Some(200), "{name}: the status");
        assert_eq!(stub.count(), 2, "{name}: retried like an outage");
    }
}

/// Every seen day an answer carries is a full-date on a day that exists, and
/// comes back as served, a `String`. Anything else is the answer unreadable,
/// retried like an outage. The three members the spec leaves plain strings,
/// because each can be empty, still read `""`.
#[tokio::test]
async fn a_seen_day_that_is_no_full_date_is_a_retried_server_error() {
    const DAY: &str = "2026-11-08";
    let corpus = support::corpus::load();
    let web_row =
        corpus.lookup.iter().find(|c| c.name == "paid-services").expect("case").body["web"][0]
            .clone();
    let both = serde_json::json!({"first_seen": DAY, "last_seen": DAY});
    let mut address = answer_value("146.70.116.130");
    for member in ["vpn", "tor", "relay", "hosting", "cdn"] {
        address[member] = serde_json::json!({"last_seen": DAY});
    }
    for member in
        ["resproxy", "dcproxy", "mobproxy", "ispproxy", "bot", "ssh", "smtp", "dns_resolver"]
    {
        address[member] = both.clone();
    }
    address["pubproxy"] = serde_json::json!({"last_seen": DAY, "last_usable": ""});
    address["bittorrent"] =
        serde_json::json!({"first_seen": DAY, "last_seen": DAY, "last_reachable": ""});
    address["web"] = serde_json::json!([web_row]);
    let mut asn =
        corpus.lookup.iter().find(|c| c.name == "asn-paid-answer").expect("case").body.clone();
    asn["prefixes"][0]["first_seen"] = DAY.into();
    let mut domain =
        corpus.lookup.iter().find(|c| c.name == "domain-paid-answer").expect("case").body.clone();
    domain["dns"]["cname"] = serde_json::json!([{"target": "www.example.net", "last_seen": DAY}]);
    domain["disposable"] = both.clone();
    domain["web"]["last_seen"] = "".into();

    // Served whole, every seen day reads, and comes back as it was served.
    let stub = Stub::start([
        ("/146.70.116.130".to_owned(), Route::ok(address.to_string())),
        ("/asn/9009".to_owned(), Route::ok(asn.to_string())),
        ("/domain/example.com".to_owned(), Route::ok(domain.to_string())),
    ])
    .await;
    let client = stub.client().no_cache().retries(0).build().expect("build");
    let read = client.lookup("146.70.116.130").await.expect("the address");
    assert_eq!(read.bot.as_ref().and_then(|b| b.first_seen.as_deref()), Some(DAY));
    assert_eq!(read.web.as_ref().map(|rows| rows[0].last_seen.as_str()), Some("2026-10-31"));
    assert_eq!(read.bittorrent.as_ref().and_then(|b| b.last_reachable.as_deref()), Some(""));
    let read = client.lookup_asn(9009).await.expect("the AS");
    assert_eq!(read.prefixes.as_ref().map(|p| p[0].first_seen.as_str()), Some(DAY));
    let read = client.lookup_domain("example.com").await.expect("the domain");
    assert_eq!(read.dns.as_ref().map(|d| d.cname[0].last_seen.as_str()), Some(DAY));

    // Every seen day in each answer, by its path.
    fn seen_days(value: &serde_json::Value, path: String, out: &mut Vec<String>) {
        match value {
            serde_json::Value::Object(members) => {
                for (name, member) in members {
                    let at = format!("{path}/{name}");
                    if (name == "first_seen" || name == "last_seen") && member.is_string() {
                        out.push(at);
                    } else {
                        seen_days(member, at, out);
                    }
                }
            }
            serde_json::Value::Array(rows) => {
                for (i, row) in rows.iter().enumerate() {
                    seen_days(row, format!("{path}/{i}"), out);
                }
            }
            _ => {}
        }
    }
    let mut cases = Vec::new();
    for (route, body) in
        [("/146.70.116.130", &address), ("/asn/9009", &asn), ("/domain/example.com", &domain)]
    {
        let mut paths = Vec::new();
        seen_days(body, String::new(), &mut paths);
        // DomainWeb's day is empty where no page was read, and stays a plain string.
        paths.retain(|p| !(route.starts_with("/domain/") && p == "/web/last_seen"));
        for path in paths {
            for bad in ["", "x", "2026-02-30", "2026-11-8", " 2026-11-08", "2026-11-08T00:00:00Z"] {
                let mut served = body.clone();
                *served.pointer_mut(&path).expect("path") = bad.into();
                cases.push((route, path.clone(), bad, served.to_string()));
            }
        }
    }
    assert!(cases.len() >= 6 * 30, "every seen day is covered: {} cases", cases.len());
    let mut checks = tokio::task::JoinSet::new();
    for (route, path, bad, served) in cases {
        checks.spawn(async move {
            let stub = Stub::start([]).await;
            stub.sequence(route, [Route::ok(served.clone()), Route::ok(served)]);
            let client = stub.client().no_cache().retries(1).build().expect("build");
            let outcome = match route {
                "/asn/9009" => client.lookup_asn(9009).await.map(drop),
                "/domain/example.com" => client.lookup_domain("example.com").await.map(drop),
                _ => client.lookup("146.70.116.130").await.map(drop),
            };
            let Err(err) = outcome else { panic!("{route}{path} = {bad:?}: read as a day") };
            assert_eq!(err.kind(), ErrorKind::ServerError, "{route}{path} = {bad:?}: {err}");
            assert_eq!(err.status(), Some(200), "{route}{path} = {bad:?}: the status");
            assert_eq!(stub.count(), 2, "{route}{path} = {bad:?}: retried like an outage");
        });
    }
    while let Some(check) = checks.join_next().await {
        check.expect("case");
    }
}

/// A paid answer lists a private-use AS above 2^31 - 1 among a prefix's
/// `other_origins`, and it reads as served; as an `i32` it failed the whole
/// `lookup_asn` as a retried server error. A string, a number past `i64` and a
/// fraction there still do.
#[tokio::test]
async fn an_other_origin_above_2_to_the_31_reads_as_served() {
    let corpus = support::corpus::load();
    let mut asn =
        corpus.lookup.iter().find(|c| c.name == "asn-paid-answer").expect("case").body.clone();
    asn["prefixes"][0]["other_origins"] = serde_json::from_str("[4294836469, 64496]").unwrap();
    let stub = Stub::start([("/asn/9009".to_owned(), Route::ok(asn.to_string()))]).await;
    let client = stub.client().no_cache().build().expect("build");

    let read = client.lookup_asn(9009).await.expect("the AS");

    let origins = &read.prefixes.as_ref().expect("prefixes")[0].other_origins;
    assert_eq!(serde_json::to_string(origins).unwrap(), "[4294836469,64496]");
    assert_eq!(stub.count(), 1, "read on the first answer");

    for bad in ["\"4294836469\"", "9223372036854775808", "1.5", "null"] {
        asn["prefixes"][0]["other_origins"] =
            serde_json::from_str(&format!("[64496, {bad}]")).unwrap();
        let stub = Stub::start([]).await;
        stub.sequence("/asn/9009", [Route::ok(asn.to_string()), Route::ok(asn.to_string())]);
        let client = stub.client().no_cache().retries(1).build().expect("build");

        let err = client.lookup_asn(9009).await.expect_err(bad);

        assert_eq!(err.kind(), ErrorKind::ServerError, "{bad}: {err}");
        assert_eq!(err.status(), Some(200), "{bad}: the status");
        assert_eq!(stub.count(), 2, "{bad}: retried like an outage");
    }
}

fn capped_body(ip: &str) -> String {
    let mut body = answer_value(ip);
    body["cap_reached"] = serde_json::json!(true);
    body.to_string()
}

/// `my_ip` with a key raises as a lookup does, with the answer as its result,
/// and the default retries never resend it: a capped answer is no outage.
#[tokio::test]
async fn a_capped_my_ip_raises_with_its_answer_and_is_sent_once() {
    let stub = Stub::start([("/myip".to_owned(), Route::ok(capped_body("45.83.91.1")))]).await;
    let client = stub.client().build().expect("build");

    let err = client.my_ip().await.expect_err("a capped answer raises");

    assert_eq!(err.kind(), ErrorKind::QuotaExceeded);
    assert_eq!(err.status(), Some(200));
    assert!(!err.retryable());
    assert_eq!(err.message(), "this organization's quota is used up; this answer has the basics");
    let result = err.capped().and_then(|capped| capped.lookup()).expect("the answer");
    assert_eq!((result.ip.as_str(), result.cap_reached), ("45.83.91.1", Some(true)));
    assert_eq!(stub.count(), 1, "a capped answer was retried");
}

/// Callers that miss while a capped address is in flight share its one request,
/// and each of them raises, not only the one that led it.
#[tokio::test]
async fn lookups_sharing_a_capped_request_each_raise() {
    let ip = "45.83.91.1";
    let stub = Stub::start_with_delay(
        [(format!("/{ip}"), Route::ok(capped_body(ip)))],
        Duration::from_millis(200),
    )
    .await;
    let client = stub.client().build().expect("build");

    let (first, second, batch) = tokio::join!(
        client.lookup(ip),
        client.lookup(ip),
        client.lookup_batch([ip, "10.0.0.1"], BatchOptions::new()),
    );

    for (what, outcome) in [("first", first), ("second", second)] {
        let err = outcome.expect_err(what);
        assert_eq!(err.kind(), ErrorKind::QuotaExceeded, "{what}");
        assert!(err.capped().and_then(|capped| capped.lookup()).is_some(), "{what}: its answer");
    }
    let entry = batch[ip].as_ref().expect_err("the batch's entry raises too");
    assert_eq!(entry.kind(), ErrorKind::QuotaExceeded);
    assert!(batch["10.0.0.1"].is_ok(), "the batch still returns its bogon");
    assert_eq!(stub.count(), 1, "the three callers shared one request");
}

/// Only `cap_reached: true` raises: false, and no member at all (an answer to a
/// call with no key), are answers, and so is one still carrying the retired
/// `trial_expired`, which nothing reads any more.
#[tokio::test]
async fn only_cap_reached_true_raises() {
    let cases = [
        ("false", serde_json::json!({"cap_reached": false})),
        ("absent", serde_json::json!({})),
        ("a retired trial_expired", serde_json::json!({"trial_expired": true})),
    ];
    for (what, extra) in cases {
        let ip = "45.83.91.1";
        let mut body = answer_value(ip);
        body.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        let stub = Stub::start([(format!("/{ip}"), Route::ok(body.to_string()))]).await;
        let client = stub.client().build().expect("build");

        let result = client.lookup(ip).await.unwrap_or_else(|e| panic!("{what}: {e}"));

        assert_eq!(result.ip, ip, "{what}");
    }
}

/// An AS and a domain raise as an address does, carrying their own answer's type.
#[tokio::test]
async fn a_capped_as_and_domain_carry_their_own_answers() {
    let corpus = support::corpus::load();
    for case in corpus.lookup.iter().filter(|case| case.call != "lookup") {
        if case.expect.raises.is_none() {
            continue;
        }
        let target = match &case.target {
            serde_json::Value::String(target) => target.clone(),
            other => other.to_string(),
        };
        let path = if case.call == "lookupAsn" { "/asn/" } else { "/domain/" };
        let stub =
            Stub::start([(format!("{path}{target}"), Route::ok(case.body.to_string()))]).await;
        let client = stub.client().build().expect("build");

        let err = if case.call == "lookupAsn" {
            client.lookup_asn(target.parse().expect("an AS number")).await.map(drop)
        } else {
            client.lookup_domain(&target).await.map(drop)
        }
        .expect_err(&case.name);

        let capped = err.capped().expect("its answer");
        assert!(capped.lookup().is_none(), "{}: not an address's answer", case.name);
        assert_eq!(capped.asn().is_some(), case.call == "lookupAsn", "{}", case.name);
        assert_eq!(capped.domain().is_some(), case.call == "lookupDomain", "{}", case.name);
        assert_eq!(stub.count(), 1, "{}: a capped answer was retried", case.name);
    }
}

/// A batch sends what it is given, and an entry the answer leaves out or garbles
/// is named by its key alone: the text may be a visitor's.
#[tokio::test]
async fn a_batch_entrys_error_does_not_repeat_the_text_asked_about() {
    let stub = Stub::start([]).await;
    let text = "x\nforged log line";
    let body = serde_json::json!({ "results": { "y forged": 1 }, "errors": {} }).to_string();
    stub.sequence("/batch", [Route::ok(body)]);
    let client = stub.client().retries(0).build().expect("build");

    let answers = client.lookup_batch([text, "y forged"], BatchOptions::new()).await;

    for (key, answer) in answers {
        let err = answer.expect_err(&key);
        assert_eq!(err.kind(), ErrorKind::ServerError, "{err}");
        assert!(!err.to_string().contains("forged"), "{err}");
    }
}
