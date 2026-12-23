// One IPv6 address written several ways (the corpus's ipv6Spellings) is looked
// up, sent and cached as its RFC 5952 text: one cache entry, one request in
// flight and one address in a batch, whichever spelling arrives.

mod support;

use std::time::Duration;

use internetdata::BatchOptions;
use serde_json::{Value, json};
use support::{Route, Stub, answer, corpus};

/// Answers every spelling as the API does, with the address in its canonical
/// text, so a request that does arrive for another spelling is told apart by
/// what it asked for, never by an error.
fn routes(carries: &str, spellings: &[String]) -> Vec<(String, Route)> {
    let body = answer(carries);
    spellings
        .iter()
        .map(String::as_str)
        .chain([carries])
        .map(|ip| (format!("/{ip}"), Route::ok(body.clone())))
        .collect()
}

fn batch_ips(stub: &Stub) -> Vec<String> {
    stub.requests()
        .into_iter()
        .filter(|call| call.path == "/batch")
        .filter_map(|call| serde_json::from_str::<Value>(&call.body).ok())
        .flat_map(|body| body["ips"].as_array().cloned().unwrap_or_default())
        .filter_map(|ip| ip.as_str().map(str::to_owned))
        .collect()
}

#[tokio::test]
async fn every_spelling_of_an_ipv6_address_is_one_cache_entry() {
    let groups = corpus::load().ipv6_spellings;
    assert!(!groups.is_empty(), "no ipv6Spellings in the corpus");
    for case in groups {
        let stub = Stub::start(routes(&case.carries, &case.ips)).await;
        let client = stub.client().build().expect("build");
        for ip in &case.ips {
            let answer = client.lookup(ip).await.unwrap_or_else(|e| panic!("{ip}: {e}"));
            assert_eq!(answer.ip, case.carries, "{ip}");
        }
        assert_eq!(
            stub.calls(),
            [format!("/{}", case.carries)],
            "{} spellings of {} ({})",
            case.ips.len(),
            case.carries,
            case.why
        );
    }
}

#[tokio::test]
async fn spellings_of_one_ipv6_address_in_flight_together_share_one_request() {
    for case in corpus::load().ipv6_spellings {
        let stub =
            Stub::start_with_delay(routes(&case.carries, &case.ips), Duration::from_millis(200))
                .await;
        let client = stub.client().build().expect("build");
        let answers =
            futures_util::future::join_all(case.ips.iter().map(|ip| client.lookup(ip))).await;
        for answer in answers {
            assert_eq!(answer.expect("lookup").ip, case.carries);
        }
        assert_eq!(
            stub.calls(),
            [format!("/{}", case.carries)],
            "{} spellings of {} in flight together",
            case.ips.len(),
            case.carries
        );
    }
}

#[tokio::test]
async fn a_batch_of_spellings_sends_the_address_once_and_answers_each_as_passed() {
    for case in corpus::load().ipv6_spellings {
        for cached in [true, false] {
            let stub = Stub::start(routes(&case.carries, &case.ips)).await;
            let builder = stub.client();
            let client = if cached { builder } else { builder.no_cache() }.build().expect("build");
            let got = client.lookup_batch(&case.ips, BatchOptions::new()).await;
            assert_eq!(
                got.keys().cloned().collect::<Vec<_>>(),
                case.ips,
                "{}: one key per spelling, as passed",
                case.carries
            );
            for (ip, answer) in &got {
                let answer = answer.as_ref().unwrap_or_else(|e| panic!("{ip}: {e}"));
                assert_eq!(answer.ip, case.carries, "{ip}");
            }
            assert_eq!(
                batch_ips(&stub),
                [case.carries.as_str()],
                "{} spellings of {} (cached: {cached}) ({})",
                case.ips.len(),
                case.carries,
                case.why
            );
        }
    }
}

#[tokio::test]
async fn a_batch_sends_user_agents_keyed_by_the_text_it_sends_the_address_as() {
    const GOOGLEBOT: &str =
        "Mozilla/5.0 (compatible; Googlebot/2.1; +http://www.google.com/bot.html)";
    for case in corpus::load().ipv6_spellings {
        for ip in &case.ips {
            let stub = Stub::start(routes(&case.carries, &case.ips)).await;
            let client = stub.client().api_key("key").no_cache().build().expect("build");
            client
                .lookup_batch([ip], BatchOptions::new().user_agents([(ip.as_str(), GOOGLEBOT)]))
                .await;
            let bodies: Vec<Value> = stub
                .requests()
                .iter()
                .filter(|call| call.path == "/batch")
                .map(|call| serde_json::from_str(&call.body).expect("a JSON body"))
                .collect();
            assert_eq!(bodies.len(), 1, "{ip}");
            assert_eq!(bodies[0]["ips"], json!([case.carries]), "a batch of {ip}");
            assert_eq!(
                bodies[0]["user_agents"],
                json!({ case.carries.as_str(): GOOGLEBOT }),
                "a batch of {ip}"
            );
        }
    }
}

// A bogon is answered as it is written: its spelling is the caller's, and no
// request is made for any of them.
#[tokio::test]
async fn a_bogon_spelling_is_answered_as_passed_with_no_request() {
    const BOGON: &str = "FD00:0:0:0:0:0:0:1";
    assert!(internetdata::is_bogon(BOGON), "{BOGON} is no bogon");
    let stub = Stub::start([]).await;
    let client = stub.client().build().expect("build");
    let single = client.lookup(BOGON).await.expect("lookup");
    assert!(single.is_bogon);
    assert_eq!(single.ip, BOGON);
    let batch = client.lookup_batch([BOGON], BatchOptions::new()).await;
    let answer = batch[BOGON].as_ref().expect("the batch's answer");
    assert!(answer.is_bogon);
    assert_eq!(answer.ip, BOGON);
    assert_eq!(stub.count(), 0, "a bogon must not reach the network");
}
