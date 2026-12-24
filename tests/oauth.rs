// The `oauth` accessor against the shared corpus: what leaves the client, how
// answers decode, how failures classify, and which calls retry. The poll's
// timing cases need its clock replaced, so they are unit tests in
// src/oauth/tests.rs; this file only proves the real clock is wired in.

mod support;

use std::time::{Duration, Instant};

use internetdata::{
    AuthorizationUrlOptions, Client, DeviceAuthorization, DeviceAuthorizationOptions, ErrorKind,
    OauthError, OauthOptions, RegisterOptions, TokenResponse,
};
use serde_json::Value;
use support::corpus::{self, OauthArgs};
use support::oauth::{
    assert_failure, assert_members, device_member, form, metadata_member, registration_member,
    route, token_member,
};
use support::{Call, Route, Stub};

const CLIENT_ID: &str = "internetdata-cli";
/// Satisfies every operation's required members at once.
const EVERY_REQUIRED_MEMBER: &str = r#"{"issuer":"https://api.example.test",
    "authorization_endpoint":"https://api.example.test/oauth/authorize",
    "token_endpoint":"https://api.example.test/oauth/token","device_code":"mo_dc_x",
    "user_code":"BCDF-GHJK","verification_uri":"https://app.example.test/device",
    "expires_in":900,"interval":1,"access_token":"mo_at_x","token_type":"Bearer",
    "client_id":"dcr_x","client_id_issued_at":1792304178,"client_name":"Example CLI",
    "redirect_uris":["http://127.0.0.1/cb"],"token_endpoint_auth_method":"none"}"#;
const STALL: Duration = Duration::from_secs(60);
const CLIENT_TIMEOUT: Duration = Duration::from_secs(10);
const CALL_TIMEOUT: Duration = Duration::from_millis(150);

#[tokio::test]
async fn no_oauth_request_carries_the_api_key() {
    let data = corpus::load().oauth;
    let stub = Stub::start(every_path(Route::ok(EVERY_REQUIRED_MEMBER))).await;
    let client = stub.anonymous().api_key(&data.no_credential.api_key).build().expect("build");
    let oauth = client.oauth();

    oauth.metadata().await.expect("metadata");
    let device = oauth
        .device_authorization_with(
            CLIENT_ID,
            DeviceAuthorizationOptions::new().scope("account.read").resource("https://x.test/"),
        )
        .await
        .expect("device authorization");
    oauth.exchange_device_code(CLIENT_ID, "mo_dc_x").await.expect("exchange device code");
    oauth.exchange_refresh_token(CLIENT_ID, "mo_rt_x").await.expect("exchange refresh token");
    oauth.revoke(CLIENT_ID, "mo_rt_x").await.expect("revoke");
    oauth.poll_device_token(CLIENT_ID, &device).await.expect("poll");
    oauth
        .exchange_authorization_code(CLIENT_ID, "mo_ac_x", "verifier", "http://127.0.0.1:8765/cb")
        .await
        .expect("exchange authorization code");
    oauth
        .register_with(&["http://127.0.0.1/cb"], RegisterOptions::new().client_name("Example CLI"))
        .await
        .expect("register");
    let url = oauth
        .authorization_url_with(
            CLIENT_ID,
            "http://127.0.0.1:8765/cb",
            "challenge",
            AuthorizationUrlOptions::new()
                .scope("apikeys.use")
                .state("s")
                .resource("https://x.test/"),
        )
        .expect("authorization url");
    assert!(!url.contains(data.no_credential.api_key.as_str()), "the key is in {url}");
    let query = url.split_once('?').map(|(_, q)| q).unwrap_or_default();
    for pair in query.split('&') {
        let key = pair.split('=').next().unwrap_or_default();
        assert!(!data.no_credential.forbidden_query.iter().any(|q| q == key), "{url}");
    }

    let requests = stub.requests();
    assert_eq!(requests.len(), 8, "every operation reached the stub once");
    for call in &requests {
        for name in &data.no_credential.forbidden_headers {
            assert_eq!(call.header(name), None, "{}: carried {name}", call.path);
        }
        let target = call.header("x-stub-target").expect("the stub records the target");
        let query = target.split_once('?').map(|(_, q)| q).unwrap_or_default();
        for pair in query.split('&') {
            let key = pair.split('=').next().unwrap_or_default();
            assert!(!data.no_credential.forbidden_query.iter().any(|q| q == key), "{target}");
        }
        let key = &data.no_credential.api_key;
        assert!(!call.body.contains(key.as_str()), "{}: the key is in the body", call.path);
        for (name, value) in &call.headers {
            assert!(!value.contains(key.as_str()), "{}: the key is in {name}", call.path);
        }
    }
}

/// Asserted on what the client REQUESTED, and on a client built with no key,
/// which is how these calls are meant to be made.
#[tokio::test]
async fn each_form_goes_to_its_endpoint_with_exactly_its_fields() {
    let data = corpus::load().oauth;
    for case in data.forms.cases.iter().chain(&data.deferred.forms) {
        let stub = Stub::start(every_path(Route::ok(EVERY_REQUIRED_MEMBER))).await;
        let client = stub.anonymous().build().expect("build");

        call(&client, &case.operation, &case.args).await.unwrap_or_else(|e| panic!("{e}"));

        let requests = stub.requests();
        assert_eq!(requests.len(), 1, "{}: one request", case.name);
        let endpoint = &data.endpoints[&case.endpoint];
        assert_sent_to(&case.name, &requests[0], &endpoint.method, &endpoint.path);
        let content_type = requests[0].header("content-type").unwrap_or_default();
        assert!(
            content_type.starts_with(&data.forms.content_type),
            "{}: {content_type}",
            case.name
        );
        assert_eq!(form(&requests[0]), case.fields, "{}: fields", case.name);
    }

    let stub = Stub::start(every_path(Route::ok(EVERY_REQUIRED_MEMBER))).await;
    let client = stub.anonymous().build().expect("build");
    client.oauth().metadata().await.expect("metadata");
    let endpoint = &data.endpoints["metadata"];
    assert_sent_to("metadata", &stub.requests()[0], &endpoint.method, &endpoint.path);
}

#[tokio::test]
async fn answers_decode_with_absent_members_absent() {
    let data = corpus::load().oauth;
    for case in &data.responses.metadata {
        let client = serving(&case.served).await;
        let got = client.oauth().metadata().await.unwrap_or_else(|e| panic!("{}: {e}", case.name));
        let member = |name: &str| metadata_member(&got, name);
        assert_members(&case.name, member, &case.expect.present, &case.expect.absent);
    }
    for case in &data.responses.device_authorization {
        let client = serving(&case.served).await;
        let got = client.oauth().device_authorization(CLIENT_ID).await;
        let got = got.unwrap_or_else(|e| panic!("{}: {e}", case.name));
        let member = |name: &str| device_member(&got, name);
        assert_members(&case.name, member, &case.expect.present, &case.expect.absent);
    }
    for case in &data.responses.token {
        let client = serving(&case.served).await;
        let got = client.oauth().exchange_device_code(CLIENT_ID, "mo_dc_x").await;
        let got = got.unwrap_or_else(|e| panic!("{}: {e}", case.name));
        let member = |name: &str| token_member(&got, name);
        assert_members(&case.name, member, &case.expect.present, &case.expect.absent);
    }
    for served in &data.responses.revoke {
        let client = serving(served).await;
        client.oauth().revoke(CLIENT_ID, "mo_rt_x").await.unwrap_or_else(|e| panic!("{e}"));
    }
}

#[tokio::test]
async fn failures_are_classified_as_the_corpus_says() {
    for case in corpus::load().oauth.errors.cases {
        let client = serving(&case.served).await;
        let err =
            client.oauth().exchange_device_code(CLIENT_ID, "mo_dc_x").await.expect_err(&case.name);
        assert_failure(&case.name, &err, &case.expect);
    }
}

/// With the client at its default retries. The count is asserted before the
/// outcome, so an extra attempt fails here rather than on what it was answered.
#[tokio::test]
async fn only_the_calls_that_consume_nothing_are_retried() {
    let data = corpus::load().oauth;
    for case in data.retries.cases.iter().chain(&data.deferred.retries) {
        let stub = Stub::start([]).await;
        let path = &data.endpoints[endpoint_of(&case.operation)].path;
        stub.sequence(path.as_str(), case.responses.iter().map(route));
        let client = stub.anonymous().build().expect("build");

        let outcome = call(&client, &case.operation, &case.args).await;

        assert_eq!(Some(stub.count()), case.expect.requests, "{}: requests", case.name);
        match outcome {
            Ok(()) => assert_eq!(case.expect.outcome, "ok", "{}: succeeded", case.name),
            Err(err) => assert_failure(&case.name, &err, &case.expect),
        }
    }
}

#[tokio::test]
async fn register_posts_exactly_its_json_body_and_refuses_an_empty_uri_unsent() {
    let data = corpus::load().oauth.register;
    for case in &data.bodies.cases {
        let stub = Stub::start(every_path(Route::json(201, EVERY_REQUIRED_MEMBER))).await;
        let base = format!("{}///", stub.base_url);
        let client = Client::builder().base_url(base).build().expect("build");
        let mut opts = RegisterOptions::new().timeout(CLIENT_TIMEOUT);
        if let Some(name) = &case.args.client_name {
            opts = opts.client_name(name);
        }
        client.oauth().register_with(&case.args.redirect_uris, opts).await.expect(&case.name);

        let requests = stub.requests();
        assert_eq!(requests.len(), 1, "{}", case.name);
        assert_sent_to(&case.name, &requests[0], &data.endpoint.method, &data.endpoint.path);
        let content_type = requests[0].header("content-type").unwrap_or_default();
        assert!(content_type.starts_with(&data.content_type), "{}: {content_type}", case.name);
        let sent: Value = serde_json::from_str(&requests[0].body).expect("the body is JSON");
        assert_eq!(sent, case.body, "{}", case.name);
    }
    for case in &data.refusals.cases {
        let stub = Stub::start(every_path(Route::json(201, EVERY_REQUIRED_MEMBER))).await;
        let client = stub.anonymous().build().expect("build");
        let err = client.oauth().register(&case.args.redirect_uris).await.expect_err(&case.name);
        assert!(matches!(err, OauthError::Client(_)), "{}: {err}", case.name);
        assert_eq!(err.kind(), ErrorKind::BadRequest, "{}", case.name);
        assert_eq!(stub.count(), 0, "{}: sent", case.name);
    }
}

#[tokio::test]
async fn register_answers_decode_and_anything_unreadable_is_a_server_error() {
    let data = corpus::load().oauth.register;
    for case in &data.responses.cases {
        let client = serving(&case.served).await;
        let got = client.oauth().register(&["http://127.0.0.1/cb"]).await;
        let got = got.unwrap_or_else(|e| panic!("{}: {e}", case.name));
        let member = |name: &str| registration_member(&got, name);
        assert_members(&case.name, member, &case.expect.present, &case.expect.absent);
    }
    for served in &data.unreadable.cases {
        let stub = Stub::start(every_path(route(served))).await;
        let client = stub.anonymous().retries(0).build().expect("build");
        let err = client.oauth().register(&["http://127.0.0.1/cb"]).await.expect_err(&served.name);
        assert!(matches!(err, OauthError::Client(_)), "{}: {err}", served.name);
        assert_eq!(err.kind(), ErrorKind::ServerError, "{}", served.name);
        assert_eq!(err.status(), Some(served.status), "{}", served.name);
        assert_eq!(stub.count(), 1, "{}: requests", served.name);
    }
    for case in &data.errors {
        let client = serving(&case.served).await;
        let err = client.oauth().register(&["http://127.0.0.1/cb"]).await.expect_err(&case.name);
        assert_failure(&case.name, &err, &case.expect);
    }
    for case in &data.retries {
        let stub = Stub::start([]).await;
        stub.sequence(data.endpoint.path.as_str(), case.responses.iter().map(route));
        let client = stub.anonymous().build().expect("build");

        let outcome = client.oauth().register(&case.args.redirect_uris).await;

        assert_eq!(Some(stub.count()), case.expect.requests, "{}: requests", case.name);
        match outcome {
            Ok(_) => assert_eq!(case.expect.outcome, "ok", "{}: succeeded", case.name),
            Err(err) => assert_failure(&case.name, &err, &case.expect),
        }
    }
}

/// Each required member left out on its own, then a body that is not JSON: every
/// one is the crate's ordinary server error carrying the status, never a value
/// with a hole in it.
#[tokio::test]
async fn a_2xx_without_a_required_member_is_an_ordinary_error() {
    let required = [
        ("metadata", &["issuer", "authorization_endpoint", "token_endpoint"][..]),
        (
            "deviceAuthorization",
            &["device_code", "user_code", "verification_uri", "expires_in", "interval"][..],
        ),
        ("exchangeDeviceCode", &["access_token", "token_type", "expires_in"][..]),
        ("exchangeRefreshToken", &["access_token", "token_type", "expires_in"][..]),
    ];
    let complete: serde_json::Map<String, Value> =
        serde_json::from_str(EVERY_REQUIRED_MEMBER).expect("a JSON object");
    let mut cases: Vec<(&str, String)> = vec![("metadata", "<html>not json</html>".to_owned())];
    for (operation, members) in required {
        for member in members {
            let mut body = complete.clone();
            body.remove(*member);
            cases.push((operation, Value::Object(body).to_string()));
        }
    }
    for (operation, body) in cases {
        let stub = Stub::start(every_path(Route::ok(body.as_str()))).await;
        let client = stub.anonymous().retries(0).build().expect("build");
        let args = OauthArgs {
            device_code: Some("x".into()),
            refresh_token: Some("x".into()),
            ..OauthArgs::default()
        };

        let err = call(&client, operation, &args).await.expect_err(&format!("{operation} {body}"));

        assert!(matches!(err, OauthError::Client(_)), "{operation} {body}: {err:?}");
        assert_eq!(err.kind(), ErrorKind::ServerError, "{operation} {body}");
        assert_eq!(err.status(), Some(200), "{operation} {body}");
        assert_eq!(err.error_code(), None, "{operation} {body}");
    }
}

/// Every network method takes the per-call timeout, and it is the one that
/// fires when it is the shorter. The poll's includes its one-second wait.
#[tokio::test]
async fn every_oauth_call_takes_a_per_call_timeout() {
    let stub = Stub::start(every_path(Route::ok(EVERY_REQUIRED_MEMBER).waiting(STALL))).await;
    let client = stub.anonymous().retries(0).timeout(CLIENT_TIMEOUT).build().expect("build");
    let oauth = client.oauth();
    let opts = || OauthOptions::new().timeout(CALL_TIMEOUT);
    let device_opts = DeviceAuthorizationOptions::new().timeout(CALL_TIMEOUT);
    let device = device(1);

    let calls = [
        ("metadata", timed(oauth.metadata_with(opts())).await, CALL_TIMEOUT),
        (
            "device_authorization",
            timed(oauth.device_authorization_with(CLIENT_ID, device_opts)).await,
            CALL_TIMEOUT,
        ),
        (
            "exchange_device_code",
            timed(oauth.exchange_device_code_with(CLIENT_ID, "x", opts())).await,
            CALL_TIMEOUT,
        ),
        (
            "exchange_refresh_token",
            timed(oauth.exchange_refresh_token_with(CLIENT_ID, "x", opts())).await,
            CALL_TIMEOUT,
        ),
        ("revoke", timed(oauth.revoke_with(CLIENT_ID, "x", opts())).await, CALL_TIMEOUT),
        (
            "exchange_authorization_code",
            timed(oauth.exchange_authorization_code_with(CLIENT_ID, "x", "v", "http://r", opts()))
                .await,
            CALL_TIMEOUT,
        ),
        (
            "poll_device_token",
            timed(oauth.poll_device_token_with(CLIENT_ID, &device, opts())).await,
            Duration::from_secs(1) + CALL_TIMEOUT,
        ),
    ];
    for (name, (err, took), bound) in calls {
        assert!(took >= bound, "{name} failed after {took:?}, before its {bound:?}");
        assert!(took < bound + Duration::from_secs(2), "{name} waited {took:?}: ignored");
        assert!(matches!(err, OauthError::Client(_)), "{name}: {err:?}");
        assert_eq!(err.kind(), ErrorKind::Network, "{name}: {err}");
        assert!(err.retryable(), "{name}: a timeout is worth another attempt");
        assert!(err.message().contains("timed out"), "{name}: {}", err.message());
    }
}

/// Dropping the future is Rust's cancellation: the wait ends, and no request
/// goes out afterwards.
#[tokio::test]
async fn dropping_a_poll_during_its_wait_sends_nothing() {
    let stub =
        Stub::start(every_path(Route::json(400, r#"{"error":"authorization_pending"}"#))).await;
    let client = stub.anonymous().build().expect("build");
    let device = device(1);

    let start = Instant::now();
    let dropped = tokio::time::timeout(
        Duration::from_millis(200),
        client.oauth().poll_device_token(CLIENT_ID, &device),
    )
    .await;

    assert!(dropped.is_err(), "the poll settled before it was dropped: {dropped:?}");
    assert!(start.elapsed() < Duration::from_secs(1), "settled after {:?}", start.elapsed());
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(stub.count(), 0, "a dropped poll still sent a request");
}

/// The corpus's pending-then-token case on the real clock, within its
/// tolerance, so the clock the unit tests replace is known to be the one used.
#[tokio::test]
async fn the_poll_waits_on_the_real_clock() {
    let data = corpus::load().oauth;
    let case = data.poll.cases.iter().find(|c| c.name == "pending-then-token").expect("case");
    let stub = Stub::start([]).await;
    stub.sequence("/oauth/token", case.responses.iter().map(route));
    let client = stub.anonymous().build().expect("build");
    let device: DeviceAuthorization = serde_json::from_value(case.device.clone()).expect("device");

    let start = Instant::now();
    let token = client.oauth().poll_device_token(&case.client_id, &device).await.expect("poll");
    let settled = start.elapsed();

    let requests = stub.requests();
    assert_eq!(Some(requests.len()), case.expect.requests, "requests");
    let mut previous = start;
    for (call, wait) in requests.iter().zip(&case.expect.waits) {
        let gap = call.at.duration_since(previous);
        let wait = Duration::from_secs(*wait);
        assert!(gap + Duration::from_millis(50) >= wait, "waited {gap:?}, want {wait:?}");
        assert!(gap < wait + Duration::from_secs(1), "waited {gap:?}, want {wait:?}");
        previous = call.at;
    }
    let total: u64 = case.expect.waits.iter().sum();
    assert!(settled + Duration::from_millis(50) >= Duration::from_secs(total), "{settled:?}");
    assert_eq!(token.access_token, "mo_at_poll");
}

/// The time left is rarely whole seconds here, so a sleep dropping the fraction
/// polls again short of the deadline, and only such a poll reaches the approval.
/// Every corpus case replaces the sleep, so only the real clock catches it.
#[tokio::test]
async fn the_poll_sleeps_the_fraction_left_before_its_deadline() {
    let stub = Stub::start([]).await;
    stub.sequence(
        "/oauth/token",
        [
            Route::json(400, r#"{"error":"authorization_pending"}"#),
            Route::ok(EVERY_REQUIRED_MEMBER),
        ],
    );
    let client = stub.anonymous().build().expect("build");
    let device: DeviceAuthorization = serde_json::from_value(serde_json::json!({
        "device_code": "mo_dc_x", "user_code": "BCDF-GHJK",
        "verification_uri": "https://app.example.test/device", "expires_in": 2, "interval": 1,
    }))
    .expect("device");

    let start = Instant::now();
    let err = client.oauth().poll_device_token(CLIENT_ID, &device).await.expect_err("expired");
    let settled = start.elapsed();

    assert_eq!(stub.count(), 1, "polled again before the deadline");
    assert!(matches!(err, OauthError::ExpiredToken(ref e) if e.status.is_none()), "{err:?}");
    assert!(settled >= Duration::from_millis(1950), "expired before its deadline: {settled:?}");
    assert!(settled < Duration::from_millis(3500), "{settled:?}");
}

/// No attempt can meet a zero timeout, so every OAuth call refuses it before
/// any request, the poll before its first wait rather than an interval later.
#[tokio::test]
async fn a_zero_oauth_timeout_is_refused_before_any_request() {
    let stub = Stub::start(every_path(Route::ok(EVERY_REQUIRED_MEMBER))).await;
    let client = stub.anonymous().build().expect("build");
    let oauth = client.oauth();
    let zero = || OauthOptions::new().timeout(Duration::ZERO);
    let device = device(5);

    let start = Instant::now();
    for (call, answer) in [
        ("metadata", oauth.metadata_with(zero()).await.map(drop)),
        (
            "device_authorization",
            oauth
                .device_authorization_with(
                    CLIENT_ID,
                    DeviceAuthorizationOptions::new().timeout(Duration::ZERO),
                )
                .await
                .map(drop),
        ),
        (
            "exchange_device_code",
            oauth.exchange_device_code_with(CLIENT_ID, "mo_dc_x", zero()).await.map(drop),
        ),
        (
            "exchange_refresh_token",
            oauth.exchange_refresh_token_with(CLIENT_ID, "mo_rt_x", zero()).await.map(drop),
        ),
        ("revoke", oauth.revoke_with(CLIENT_ID, "mo_rt_x", zero()).await),
        (
            "exchange_authorization_code",
            oauth
                .exchange_authorization_code_with(CLIENT_ID, "mo_ac_x", "v", "http://r", zero())
                .await
                .map(drop),
        ),
        ("poll", oauth.poll_device_token_with(CLIENT_ID, &device, zero()).await.map(drop)),
    ] {
        match answer {
            Err(OauthError::Client(err)) => assert_eq!(err.kind(), ErrorKind::BadRequest, "{call}"),
            other => panic!("{call}: {other:?}"),
        }
    }
    assert!(start.elapsed() < Duration::from_secs(1), "the poll waited before refusing");
    assert_eq!(stub.count(), 0, "a refused call still sent a request");
}

/// RFC 7636's vector, then a generated pair: 43 characters of base64url, its
/// own challenge, and a different verifier every time.
#[test]
fn pkce_pairs_match_the_rfc_vector_and_are_never_reused() {
    let vector = corpus::load().oauth.deferred.pkce;
    let client = Client::builder().build().expect("build");
    let oauth = client.oauth();
    assert_eq!(oauth.pkce_challenge(&vector.verifier), vector.challenge);

    // The corpus states the pattern; this checks the one it states today.
    assert_eq!(vector.generated_verifier_pattern, "^[A-Za-z0-9_-]{43}$");
    let first = oauth.create_pkce().expect("pkce");
    let second = oauth.create_pkce().expect("pkce");
    for pkce in [&first, &second] {
        assert_eq!(pkce.verifier.len(), 43, "{}", pkce.verifier);
        assert!(
            pkce.verifier.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
            "{}",
            pkce.verifier
        );
        assert_eq!(pkce.challenge, oauth.pkce_challenge(&pkce.verifier));
        assert_eq!(pkce.method, vector.method);
    }
    assert_ne!(first.verifier, second.verifier, "the same verifier twice");
    assert!(!format!("{first:?}").contains(&first.verifier), "Debug shows the verifier");
}

#[tokio::test]
async fn authorization_urls_are_built_exactly_and_send_nothing() {
    for case in corpus::load().oauth.deferred.authorization_url {
        let client = Client::builder().base_url(&case.base_url).build().expect("build");
        let mut opts = AuthorizationUrlOptions::new();
        if let Some(scope) = &case.scope {
            opts = opts.scope(scope);
        }
        if let Some(state) = &case.state {
            opts = opts.state(state);
        }
        if let Some(resource) = &case.resource {
            opts = opts.resource(resource);
        }
        let url = client
            .oauth()
            .authorization_url_with(&case.client_id, &case.redirect_uri, &case.code_challenge, opts)
            .unwrap_or_else(|e| panic!("{}: {e}", case.name));
        assert_eq!(url, case.expect, "{}", case.name);
    }

    let stub = Stub::start(every_path(Route::ok(EVERY_REQUIRED_MEMBER))).await;
    let client = stub.anonymous().build().expect("build");
    client.oauth().authorization_url(CLIENT_ID, "http://127.0.0.1:8765/cb", "c").expect("url");
    assert_eq!(stub.count(), 0, "building the URL sent a request");
}

/// The OAuth host of a base URL is its apex, and any other base URL as given, as the corpus says.
/// The stub is a forward proxy so each base URL keeps its own host: an https one arrives as
/// `CONNECT host:port`, which names the host and never the path.
#[tokio::test]
async fn the_oauth_host_is_the_base_url_apex_and_any_other_base_url_as_given() {
    let data = corpus::load().oauth;
    assert!(data.apex.cases.len() >= 12, "an empty section must not pass");
    let metadata = &data.endpoints["metadata"].path;
    for case in &data.apex.cases {
        let (base, apex) = (&case.base_url, &case.apex);
        let target = reqwest::Url::parse(apex).expect(apex);
        let stub =
            Stub::start([(format!("{apex}{metadata}"), Route::ok(EVERY_REQUIRED_MEMBER))]).await;
        let http = reqwest::Client::builder()
            .proxy(reqwest::Proxy::all(&stub.base_url).expect("proxy"))
            .build()
            .expect("http client");
        let client =
            Client::builder().base_url(base).retries(0).http_client(http).build().expect(base);

        let answer = client.oauth().metadata().await;

        let [call] = stub.requests().try_into().expect("one request");
        if target.scheme() == "http" {
            answer.expect(base);
            assert_sent_to(base, &call, "GET", &format!("{apex}{metadata}"));
        } else {
            answer.expect_err(base);
            let host = target.host_str().expect(apex);
            let port = target.port_or_known_default().expect(apex);
            assert_sent_to(base, &call, "CONNECT", &format!("{host}:{port}"));
        }
        let url = client.oauth().authorization_url(CLIENT_ID, "http://127.0.0.1/cb", "c");
        let url = url.expect(base);
        assert!(url.starts_with(&format!("{apex}/oauth/authorize?")), "{base}: {url}");
    }

    let client = Client::new().expect("build");
    let url = client.oauth().authorization_url(CLIENT_ID, "http://127.0.0.1/cb", "c").expect("url");
    assert!(url.starts_with("https://internetdata.io/oauth/authorize?"), "{url}");
}

/// An empty option is left out like an unset one; an empty required value is
/// refused, since the server could only answer it with an error page.
#[test]
fn empty_values_are_left_out_or_refused() {
    let client = Client::builder().base_url("https://internetdata.io").build().expect("build");
    let oauth = client.oauth();
    let empty = AuthorizationUrlOptions::new().scope("").state("").resource("");
    let url = oauth.authorization_url_with("c", "https://app.example/cb", "x", empty).expect("url");
    assert_eq!(url, oauth.authorization_url("c", "https://app.example/cb", "x").expect("url"));
    assert!(!url.contains("scope") && !url.contains("state") && !url.contains("resource"), "{url}");

    for (client_id, redirect_uri, challenge) in [("", "r", "x"), ("c", "", "x"), ("c", "r", "")] {
        let err = oauth.authorization_url(client_id, redirect_uri, challenge).expect_err("refused");
        assert_eq!(err.kind(), ErrorKind::BadRequest, "{err}");
        assert!(!err.retryable(), "{err}");
    }
}

async fn call(client: &Client, operation: &str, args: &OauthArgs) -> Result<(), OauthError> {
    let oauth = client.oauth();
    let client_id = args.client_id.as_deref().unwrap_or(CLIENT_ID);
    let arg = |value: &Option<String>| value.clone().unwrap_or_default();
    match operation {
        "metadata" => oauth.metadata().await.map(drop),
        "deviceAuthorization" => {
            let mut opts = DeviceAuthorizationOptions::new();
            if let Some(scope) = &args.scope {
                opts = opts.scope(scope);
            }
            if let Some(resource) = &args.resource {
                opts = opts.resource(resource);
            }
            oauth.device_authorization_with(client_id, opts).await.map(drop)
        }
        "exchangeDeviceCode" => {
            oauth.exchange_device_code(client_id, &arg(&args.device_code)).await.map(drop)
        }
        "exchangeRefreshToken" => {
            oauth.exchange_refresh_token(client_id, &arg(&args.refresh_token)).await.map(drop)
        }
        "revoke" => oauth.revoke(client_id, &arg(&args.token)).await,
        "exchangeAuthorizationCode" => oauth
            .exchange_authorization_code(
                client_id,
                &arg(&args.code),
                &arg(&args.code_verifier),
                &arg(&args.redirect_uri),
            )
            .await
            .map(drop),
        other => panic!("the corpus names an operation this release lacks: {other}"),
    }
}

fn endpoint_of(operation: &str) -> &'static str {
    match operation {
        "metadata" => "metadata",
        "deviceAuthorization" => "deviceAuthorization",
        "exchangeDeviceCode" | "exchangeRefreshToken" | "exchangeAuthorizationCode" => "token",
        "revoke" => "revoke",
        other => panic!("no endpoint for {other}"),
    }
}

fn assert_sent_to(case: &str, call: &Call, method: &str, path: &str) {
    assert_eq!((call.method.as_str(), call.path.as_str()), (method, path), "{case}: endpoint");
}

async fn serving(served: &corpus::Served) -> Client {
    let stub = Stub::start(every_path(route(served))).await;
    stub.anonymous().retries(0).build().expect("build")
}

/// Awaits a call that must fail, and how long it took to.
async fn timed<T: std::fmt::Debug>(
    call: impl Future<Output = Result<T, OauthError>>,
) -> (OauthError, Duration) {
    let start = Instant::now();
    let err = call.await.expect_err("a stalled origin cannot have answered");
    (err, start.elapsed())
}

fn every_path(route: Route) -> Vec<(String, Route)> {
    [
        "/.well-known/oauth-authorization-server",
        "/oauth/device_authorization",
        "/oauth/token",
        "/oauth/revoke",
        "/oauth/register",
    ]
    .into_iter()
    .map(|path| (path.to_owned(), route.clone()))
    .collect()
}

/// Through 4.7.0 it printed whole, so a line logging a sign-in held live
/// credentials.
#[test]
fn a_printed_token_response_never_shows_a_token_or_the_key() {
    let token: TokenResponse = serde_json::from_value(serde_json::json!({
        "access_token": "secret-access", "token_type": "Bearer", "expires_in": 3600,
        "refresh_token": "secret-refresh", "scope": "apikeys.use",
        "mslm:apikey_id": "key-1", "mslm:apikey": "secret-apikey",
    }))
    .expect("a token response");
    let printed = format!("{token:?} {token:#?}");
    assert!(!printed.contains("secret-"), "{printed}");
    for member in ["refresh_token", "apikey"] {
        assert!(printed.contains(&format!(r#"{member}: Some("[redacted]")"#)), "{printed}");
    }
    assert!(printed.contains("key-1"), "the key's ID is no secret: {printed}");

    let bare: TokenResponse = serde_json::from_value(serde_json::json!({
        "access_token": "secret-access", "token_type": "Bearer", "expires_in": 3600,
    }))
    .expect("a token response");
    let printed = format!("{bare:?}");
    assert!(!printed.contains("secret-"), "{printed}");
    assert!(printed.contains("refresh_token: None"), "{printed}");
    assert!(printed.contains("apikey: None"), "{printed}");
}

/// Through 4.7.0 it printed the code a sign-in is collected with.
#[test]
fn a_printed_device_authorization_never_shows_the_device_code() {
    let device: DeviceAuthorization = serde_json::from_value(serde_json::json!({
        "device_code": "secret-device", "user_code": "BCDF-GHJK",
        "verification_uri": "https://app.example.test/device", "expires_in": 900, "interval": 5,
    }))
    .expect("a device authorization");
    let printed = format!("{device:?} {device:#?}");
    assert!(!printed.contains("secret-"), "{printed}");
    assert!(printed.contains("BCDF-GHJK"), "{printed}");
}

fn device(interval: i64) -> DeviceAuthorization {
    let value: Value = serde_json::json!({
        "device_code": "mo_dc_x", "user_code": "BCDF-GHJK",
        "verification_uri": "https://app.example.test/device", "expires_in": 900,
        "interval": interval,
    });
    serde_json::from_value(value).expect("a device authorization")
}
