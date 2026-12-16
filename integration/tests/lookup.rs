// The published crate looking addresses, AS numbers and domains up against the
// real API.
//
// Without a key on production and on staging, where a lookup answers the
// basics, and with the staging key on staging, a free key's: the same basics on
// its organization's quota, and past the quota a 429. Nothing here pins a field
// COUNT: what holds on every plan is that the answer the client holds is the
// answer the wire carried, member for member, so a served false survives and a
// member the plan leaves out stays absent. The key's plan is read from its
// entitlement rather than assumed, so a change of plan stays a change of plan.

use std::collections::BTreeSet;

use internetdata::{BatchOptions, Client, Error, ErrorKind};
use internetdata_integration::recorder::Recorder;
use internetdata_integration::{
    PROBE, PROBE_ASN, PROBE_DOMAIN, PROD, STAGING, assert_same_answer, client_for,
    keyless_client_for, skip_reason, skip_unless,
};
use serde_json::Value;

#[tokio::test]
async fn a_lookup_without_a_key_is_answered_on_production_and_staging() {
    for origin in [PROD, STAGING] {
        let (client, recorder) = keyless_client_for(origin).await;

        let result = client.lookup(PROBE).await.unwrap_or_else(|e| panic!("{origin}: {e}"));

        let facts = recorder.facts();
        assert!(!facts.is_empty(), "{origin}: nothing reached the wire");
        assert!(
            facts.iter().all(|fact| !fact.carried_key),
            "{origin}: a keyless client sent a key"
        );
        assert_eq!(result.ip, PROBE, "{origin}: answered about the wrong address");
        assert!(!result.is_bogon, "{origin}: a served answer is not a local one");
        let wire = recorder.json_body(&format!("/{PROBE}")).expect("the answer was captured");
        let held = serde_json::to_value(&result.answer).expect("re-encoding");
        assert_same_answer(origin, &wire, &held);
        // The one assertion a stub cannot make honestly: the basics leave the
        // paid members out, so they are ABSENT rather than false.
        assert_eq!(result.is_vpn, None, "{origin}: the basics carry no is_vpn");
        assert_no_paid_member(origin, &wire);
        assert_eq!(
            result.cap_reached, None,
            "{origin}: an answer without a key carries no cap_reached"
        );
        println!("{origin}: {PROBE} is in {}", result.location.country);
    }
}

#[tokio::test]
async fn an_as_and_a_domain_without_a_key_are_answered_on_production_and_staging() {
    for origin in [PROD, STAGING] {
        let (client, recorder) = keyless_client_for(origin).await;

        let asn = client.lookup_asn(PROBE_ASN).await.unwrap_or_else(|e| panic!("{origin}: {e}"));
        let domain =
            client.lookup_domain(PROBE_DOMAIN).await.unwrap_or_else(|e| panic!("{origin}: {e}"));

        assert!(recorder.facts().iter().all(|fact| !fact.carried_key), "{origin}: a key was sent");
        assert_eq!(asn.asn, i64::from(PROBE_ASN), "{origin}");
        assert_eq!(domain.domain, PROBE_DOMAIN, "{origin}");
        let wire = recorder.json_body(&format!("/asn/{PROBE_ASN}")).expect("the AS was captured");
        assert_same_answer(origin, &wire, &serde_json::to_value(&asn).expect("re-encoding"));
        let wire = recorder.json_body(&format!("/domain/{PROBE_DOMAIN}")).expect("captured");
        assert_same_answer(origin, &wire, &serde_json::to_value(&domain).expect("re-encoding"));
    }
}

#[tokio::test]
async fn a_bogon_is_answered_without_touching_the_network() {
    let (client, recorder) = keyless_client_for(STAGING).await;

    let result = client.lookup("10.0.0.1").await.expect("a private address");

    assert!(result.is_bogon, "a private address must be answered locally");
    assert!(internetdata::is_bogon("10.0.0.1"), "the standalone function must agree");
    assert!(recorder.facts().is_empty(), "the bogon path reached the network");
    // Computed rather than served, so it carries every flag whatever the plan.
    let wire = serde_json::to_value(&result.answer).expect("re-encoding");
    let flags =
        wire.as_object().expect("an object").iter().filter(|(name, _)| name.starts_with("is_"));
    for (name, value) in flags {
        let want = Value::Bool(name == "is_bogon");
        assert_eq!(value, &want, "{name} on a bogon");
    }
}

#[tokio::test]
async fn a_batch_without_a_key_is_refused_once_and_its_bogon_still_answered() {
    // The default retries, unlike the lookups' none: this test is that a refusal is not retried.
    let recorder = Recorder::start(STAGING, None).await;
    let client = Client::builder().base_url(&recorder.base_url).build().expect("building");

    // Two addresses on the wire: a keyless batch of one is answered as its lookup.
    let answers = client.lookup_batch([PROBE, "8.8.8.8", "10.0.0.1"], BatchOptions::new()).await;

    let bogon = answers["10.0.0.1"].as_ref().expect("10.0.0.1 was not answered locally");
    assert!(bogon.is_bogon);
    for ip in [PROBE, "8.8.8.8"] {
        let refused = answers[ip].as_ref().expect_err("a batch without a key must fail");
        assert_eq!(refused.kind(), ErrorKind::Unauthorized, "{ip}");
        assert_eq!(refused.status(), Some(401), "{ip}");
        assert!(!refused.retryable(), "{ip}");
    }
    let facts = recorder.facts();
    let routes: Vec<(&str, &str)> =
        facts.iter().map(|fact| (fact.method.as_str(), fact.path.as_str())).collect();
    assert_eq!(routes, [("POST", "/batch")], "one request, never retried");
    let sent: BTreeSet<&str> = facts[0].ips.iter().map(String::as_str).collect();
    assert_eq!(sent, BTreeSet::from([PROBE, "8.8.8.8"]), "the batch sent the wrong addresses");
}

/// The members a paid plan adds to an address's answer, by wire name: the flags,
/// the detail behind every flag but Tor's and relay's, `company`, `abuse` and
/// `user_agent`. A free key's answer and a keyless one carry none of them, so
/// each reads ABSENT rather than false, `is_ispproxy` and `ispproxy` among them.
const PAID_MEMBERS: [&str; 37] = [
    "is_vpn",
    "is_hosting",
    "is_cdn",
    "is_resproxy",
    "is_dcproxy",
    "is_mobproxy",
    "is_ispproxy",
    "is_pubproxy",
    "is_bot",
    "is_carrier",
    "is_satellite",
    "is_ssh",
    "is_smtp",
    "is_web",
    "is_dns_resolver",
    "is_bittorrent",
    "is_place",
    "vpn",
    "hosting",
    "cdn",
    "resproxy",
    "dcproxy",
    "mobproxy",
    "ispproxy",
    "pubproxy",
    "bot",
    "carrier",
    "satellite",
    "ssh",
    "smtp",
    "web",
    "dns_resolver",
    "bittorrent",
    "place",
    "company",
    "abuse",
    "user_agent",
];

fn assert_no_paid_member(label: &str, wire: &Value) {
    let wire = wire.as_object().expect("the answer is an object");
    for member in PAID_MEMBERS {
        assert!(!wire.contains_key(member), "{label}: the basics carry {member}");
    }
}

/// What a keyed call reads: its answer, or the 429 a spent quota gets, raised
/// as `quota_exceeded`, with no `Retry-After` and sent once. The key's
/// organization shares its quota with every CI run, so which of the two a call
/// gets is the day's, and every assertion below holds by relation to it, never
/// to a count or a fixed field set. `None` is the spent quota.
fn answer_or_spent<T>(
    call: &str,
    path: &str,
    recorder: &Recorder,
    outcome: Result<T, Error>,
) -> Option<T> {
    match outcome {
        Ok(answer) => Some(answer),
        Err(err) => {
            assert_eq!(err.kind(), ErrorKind::QuotaExceeded, "{call}: {err}");
            assert_eq!(err.status(), Some(429), "{call}: a spent quota is a 429");
            assert!(!err.retryable(), "{call}: a spent quota is never retried");
            assert_eq!(err.retry_after(), None, "{call}: a spent quota carries no Retry-After");
            let sent = recorder.facts().iter().filter(|fact| fact.path == path).count();
            assert_eq!(sent, 1, "{call}: a spent quota was sent {sent} times");
            None
        }
    }
}

/// A free key's lookup answers the basics on its organization's quota, every
/// paid member absent and `cap_reached` false, and a spent quota is a `429`
/// raised as `quota_exceeded` and sent once; either way the answer is the answer
/// the wire carried.
#[tokio::test]
async fn a_keys_lookup_reaches_the_wire_and_answers_as_its_plan() {
    skip_unless!(skip_reason());
    let (client, recorder) = client_for().await;

    let plan = client.my_entitlement().await.expect("my_entitlement").plan;
    let path = format!("/{PROBE}");
    let outcome = client.lookup(PROBE).await;

    // Checked before anything is compared: an unsent key answers the keyless
    // shape, which every comparison below would accept.
    assert!(recorder.carried_key(), "the key never reached the wire");
    println!("the key is on {} ({})", plan.key, plan.tier);
    let Some(result) = answer_or_spent("lookup", &path, &recorder, outcome) else {
        println!("the key's quota is spent: quota_exceeded");
        return;
    };
    let wire = recorder.json_body(&path).expect("the answer was captured");
    let held = serde_json::to_value(&result.answer).expect("re-encoding");
    assert_same_answer("with the key", &wire, &held);
    assert_eq!(result.cap_reached, Some(false), "a served answer says it is not capped");
    if plan.key == "free" {
        assert_no_paid_member("a free key's answer", &wire);
    }
}

#[tokio::test]
async fn a_keys_as_and_domain_lookups_keep_their_shape() {
    skip_unless!(skip_reason());
    let (client, recorder) = client_for().await;
    let asn_path = format!("/asn/{PROBE_ASN}");
    let domain_path = format!("/domain/{PROBE_DOMAIN}");

    let asn = client.lookup_asn(PROBE_ASN).await;
    let domain = client.lookup_domain(PROBE_DOMAIN).await;

    assert!(recorder.carried_key(), "the key never reached the wire");
    if let Some(asn) = answer_or_spent("lookup_asn", &asn_path, &recorder, asn) {
        assert_eq!(asn.cap_reached, Some(false), "a served AS says it is not capped");
        let wire = recorder.json_body(&asn_path).expect("the AS was captured");
        let held = serde_json::to_value(&asn).expect("re-encoding");
        assert_same_answer("the AS, with the key", &wire, &held);
    }
    if let Some(domain) = answer_or_spent("lookup_domain", &domain_path, &recorder, domain) {
        assert_eq!(domain.cap_reached, Some(false), "a served domain says it is not capped");
        let wire = recorder.json_body(&domain_path).expect("captured");
        let held = serde_json::to_value(&domain).expect("re-encoding");
        assert_same_answer("the domain, with the key", &wire, &held);
    }
}

#[tokio::test]
async fn a_keys_entitlement_names_its_plan_and_window() {
    skip_unless!(skip_reason());
    let (client, recorder) = client_for().await;

    let entitlement = client.my_entitlement().await.expect("my_entitlement");

    assert!(recorder.carried_key(), "the key never reached the wire");
    assert!(!entitlement.plan.key.is_empty(), "no plan");
    let tiers = ["free", "starter", "scale", "max"];
    assert!(tiers.contains(&entitlement.plan.tier.as_str()), "tier {}", entitlement.plan.tier);
    assert!(entitlement.usage.window_start < entitlement.usage.window_end, "an empty window");
}

/// A free-plan key's batch of two is refused once as a bad request (402), and a
/// paid plan's is answered; either way duplicates collapse and the bogon never
/// leaves the client.
#[tokio::test]
async fn a_keys_batch_follows_its_plan() {
    skip_unless!(skip_reason());
    let (client, recorder) = client_for().await;
    let plan = client.my_entitlement().await.expect("my_entitlement").plan;

    let answers =
        client.lookup_batch([PROBE, "8.8.8.8", PROBE, "10.0.0.1"], BatchOptions::new()).await;

    let keys: Vec<&str> = answers.keys().map(String::as_str).collect();
    assert_eq!(keys, [PROBE, "8.8.8.8", "10.0.0.1"], "duplicates collapse, first-seen order holds");
    assert!(answers["10.0.0.1"].as_ref().expect("answered locally").is_bogon);
    let batches: Vec<_> = recorder.facts().into_iter().filter(|f| f.path == "/batch").collect();
    let sent: BTreeSet<&str> =
        batches.iter().flat_map(|fact| fact.ips.iter().map(String::as_str)).collect();
    assert_eq!(sent, BTreeSet::from([PROBE, "8.8.8.8"]), "the batch sent the wrong addresses");
    for ip in [PROBE, "8.8.8.8"] {
        match (plan.key.as_str(), &answers[ip]) {
            ("free", Err(refused)) => {
                assert_eq!(refused.kind(), ErrorKind::BadRequest, "{ip}");
                assert_eq!(refused.status(), Some(402), "{ip}");
                assert_eq!(batches.len(), 1, "a refused batch was retried");
            }
            ("free", Ok(_)) => panic!("{ip}: a free-plan key's batch of two was answered"),
            (_, Ok(_)) => {}
            // A paid key past its quota or overage cap is refused a 429.
            (_, Err(err)) => assert_eq!(err.kind(), ErrorKind::QuotaExceeded, "{ip} failed: {err}"),
        }
    }
}
