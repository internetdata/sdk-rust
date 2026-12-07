// What an integration test cannot reach: how long, and how many, addresses
// remember their crawler agents, and how often a `quota_exceeded` is logged. Waiting
// out the hour, or the minute, is not a test.

use std::time::{Duration, Instant};

use super::{AGENTS_ADDRESSES, AGENTS_TTL, Agents, QUOTA_LOG_GAP, Throttle};

#[test]
fn an_address_is_remembered_for_an_hour_from_its_first_agent() {
    assert_eq!(AGENTS_TTL, Duration::from_secs(60 * 60));
    assert_eq!(AGENTS_ADDRESSES, 10_000);
    let policy = Agents::new().seen.policy();
    assert_eq!(policy.time_to_live(), Some(AGENTS_TTL), "counted from the entry's write");
    assert_eq!(policy.time_to_idle(), None, "a read would extend the hour");
    assert_eq!(policy.max_capacity(), Some(AGENTS_ADDRESSES));
}

#[test]
fn a_quota_exceeded_is_logged_once_a_minute() {
    assert_eq!(QUOTA_LOG_GAP, Duration::from_secs(60));
    let start = Instant::now();
    let mut throttle = Throttle::new(QUOTA_LOG_GAP);

    assert!(throttle.due(start), "the first is said at once");
    assert!(!throttle.due(start), "and not again in the same instant");
    assert!(!throttle.due(start + Duration::from_secs(59)), "nor 59 seconds on");
    assert!(throttle.due(start + Duration::from_secs(60)), "the minute is a gap, said again");
    assert!(!throttle.due(start + Duration::from_secs(61)), "counted from the last said");
    assert!(throttle.due(start + Duration::from_secs(120)));
}
