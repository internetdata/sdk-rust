// What an integration test cannot reach: how long, and how many, addresses
// remember their crawler agents, and how often a `quota_exceeded` is logged. Waiting
// out the hour, or the minute, is not a test.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::{
    AGENTS_ADDRESSES, AGENTS_TTL, Agents, Core, LOG_GAP, Options, RequestView, Throttle,
};
use crate::Client;

#[test]
fn an_address_is_remembered_for_an_hour_from_its_first_agent() {
    assert_eq!(AGENTS_TTL, Duration::from_secs(60 * 60));
    assert_eq!(AGENTS_ADDRESSES, 10_000);
    let policy = Agents::new().seen.policy();
    assert_eq!(policy.time_to_live(), Some(AGENTS_TTL), "counted from the entry's write");
    assert_eq!(policy.time_to_idle(), None, "a read would extend the hour");
    assert_eq!(policy.max_capacity(), Some(AGENTS_ADDRESSES));
}

async fn classify(core: &Core, ip: &str) {
    let header = |name: &str| (name == "user-agent").then(|| "Googlebot/2.1".to_owned());
    let framework_ip = || Some(ip.to_owned());
    let view = RequestView { header: &header, framework_ip: &framework_ip };
    core.evaluate(&view).await.expect("evaluate");
}

/// A visitor writing a new private address a request into a trusted header costs
/// one warning and one remembered entry, however many addresses it writes.
#[tokio::test]
async fn private_addresses_without_end_are_warned_of_once_and_remembered_once() {
    let said = Arc::new(Mutex::new(0));
    let count = Arc::clone(&said);
    let options = Options::new().api_key("key");
    let options = options.on_warn(Arc::new(move |_: &str| *count.lock().unwrap() += 1));
    let core = Core::new(options).expect("core");

    for n in 0..20_000 {
        classify(&core, &format!("10.{}.{}.{}", n >> 16, (n >> 8) & 255, n & 255)).await;
    }

    assert_eq!(*said.lock().unwrap(), 1);
    assert_eq!(core.warned.lock().unwrap().len(), 1);
}

/// Only a public address takes room among the addresses whose agents are
/// remembered: a bogon's agent is never sent, and no other text a visitor writes
/// is an address a lookup answers.
#[tokio::test]
async fn text_that_is_no_public_address_takes_no_room_for_its_agent() {
    // Nothing listens there, for the zoned addresses that are sent.
    let client =
        Client::builder().base_url("http://127.0.0.1:9").retries(0).build().expect("build");
    let options = Options::new().client(client).allow_bots(true).on_warn(Arc::new(|_: &str| {}));
    let core = Core::new(options).expect("core");

    for ip in ["10.0.0.1", "fe80::1%eth0"] {
        classify(&core, ip).await;
    }
    for n in 0..2_000 {
        let long = format!("{n:0>8192}");
        let ip = if n % 2 == 0 { format!("2606:4700:4700::1111%{long}") } else { long };
        classify(&core, &ip).await;
    }

    let seen = &core.agents.as_ref().expect("allow_bots").seen;
    seen.run_pending_tasks().await;
    assert_eq!(seen.entry_count(), 0);
}

#[test]
fn a_quota_exceeded_is_logged_once_a_minute() {
    assert_eq!(LOG_GAP, Duration::from_secs(60));
    let start = Instant::now();
    let mut throttle = Throttle::new(LOG_GAP);

    assert!(throttle.due(start), "the first is said at once");
    assert!(!throttle.due(start), "and not again in the same instant");
    assert!(!throttle.due(start + Duration::from_secs(59)), "nor 59 seconds on");
    assert!(throttle.due(start + Duration::from_secs(60)), "the minute is a gap, said again");
    assert!(!throttle.due(start + Duration::from_secs(61)), "counted from the last said");
    assert!(throttle.due(start + Duration::from_secs(120)));
}
