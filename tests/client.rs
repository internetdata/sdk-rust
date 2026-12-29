// The Rust-specific API surface, as distinct from the shared conformance corpus
// in conformance.rs: what each call unwraps, what it sends, and what the retry
// loop does with a 429.

mod support;

use std::time::{Duration, Instant};

use internetdata::{
    BatchOptions, Client, DatabaseFormat, Error, ErrorKind, LicenseType, Outcome, Standing,
};
use support::{KEY, Route, Stub};

const LIST: &str = "/api/v2/database/list";
const METADATA: &str = "/api/v2/database/metadata";
const CHECKSUM: &str = "/api/v2/database/checksum";
const DOWNLOADS: &str = "/api/v2/database/downloads";
const DOWNLOAD: &str = "/api/v2/database/download";

/// A license is held against a FAMILY, and the IDs a download takes are one
/// level further down. Reading `{id, formats}` off the family is how list ->
/// download broke in every VPNDetection SDK, so the depth is pinned here.
#[tokio::test]
async fn the_listing_unwraps_a_family_and_its_versions() {
    let stub = Stub::start([(
        LIST.to_owned(),
        Route::ok(
            r#"{"databases":[{"base":"bogon_ip","name":"Bogon IP","summary":"unroutable ranges","standing":"licensed","open":false,"license_type":"standard","starts":"2026-01-01T00:00:00.000Z","expires":null,"renews_at":null,"notice_due_at":null,"versions":[{"id":"bogon_ip_v1","version":1,"summary":"v1","formats":["csvgz","mmdb"]}]},{"base":"asn","name":"ASN","summary":"every ASN","standing":"unlicensed","open":true,"license_type":null,"starts":null,"expires":null,"renews_at":null,"notice_due_at":null,"versions":[{"id":"asn_v1","version":1,"summary":"v1","formats":["csvgz"]}]}]}"#,
        ),
    )])
    .await;
    let client = stub.client().build().expect("build");

    let databases = client.database().list().await.expect("list");

    assert_eq!(databases.len(), 2);
    let family = &databases[0];
    assert_eq!(family.base, "bogon_ip");
    assert_eq!(family.standing, Standing::Licensed);
    assert_eq!(
        [
            (databases[0].open, databases[0].standing.clone()),
            (databases[1].open, databases[1].standing.clone())
        ],
        [(false, Standing::Licensed), (true, Standing::Unlicensed)],
        "an Open family's standing stays as served, never derived from open"
    );
    assert!(family.expires.is_none(), "a license with no end date reads as None");
    assert!(family.starts.is_some(), "starts is present and non-null here");
    let version = &family.versions[0];
    assert_eq!(version.id, "bogon_ip_v1", "the ID a download takes lives on the VERSION");
    assert_eq!(version.version, 1);
    assert_eq!(version.formats, vec![DatabaseFormat::Csvgz, DatabaseFormat::Mmdb]);
}

/// Which digests a database publishes is the API's choice, so the whole set
/// comes back. They nest under `checksums`, and reading a top-level `sha256` is
/// how the VPNDetection Node SDK shipped this broken in 1.0.x.
#[tokio::test]
async fn checksums_returns_the_whole_digest_set_from_under_its_key() {
    let stub = Stub::start([(
        CHECKSUM.to_owned(),
        Route::ok(
            r#"{"id":"bogon_ip_v1","format":"mmdb","checksums":{"md5":"m","sha1":"s1","sha256":"s256","sha512":"s512"}}"#,
        ),
    )])
    .await;
    let client = stub.client().build().expect("build");

    let sums =
        client.database().checksums("bogon_ip_v1", DatabaseFormat::Mmdb).await.expect("checksums");

    assert_eq!(sums.md5, "m");
    assert_eq!(sums.sha1, "s1");
    assert_eq!(sums.sha256, "s256");
    assert_eq!(sums.sha512, "s512");
    let target = stub.target(CHECKSUM).expect("the checksum endpoint was never asked");
    assert!(target.contains("id=bogon_ip_v1") && target.contains("format=mmdb"), "{target}");
}

/// The metadata document is what a caller budgets a transfer against, so `size`
/// and `entries` have to survive the decode, and `sample`/`update_freq` have to
/// be optional rather than required.
#[tokio::test]
async fn metadata_carries_the_sizes_a_transfer_is_budgeted_against() {
    let stub = Stub::start([(
        METADATA.to_owned(),
        Route::ok(
            r#"{"id":"bogon_ip_v1","update_freq":"daily","updated":"2026-09-04","entries":1234,"schema":{"csvgz":[{"name":"ip_range_start","type":"string","description":"first address"}]},"size":{"csvgz":760,"mmdb":3524}}"#,
        ),
    )])
    .await;
    let client = stub.client().build().expect("build");

    let meta = client.database().metadata("bogon_ip_v1").await.expect("metadata");

    assert_eq!(meta.id, "bogon_ip_v1");
    assert_eq!(meta.entries, 1234);
    assert_eq!(meta.update_freq.as_deref(), Some("daily"));
    assert_eq!(meta.updated.to_string(), "2026-09-04");
    assert_eq!(meta.size.get("csvgz"), Some(&760));
    assert_eq!(meta.size.get("mmdb"), Some(&3524));
    assert_eq!(meta.schema["csvgz"][0].name, "ip_range_start");
    assert!(meta.sample.is_none(), "a document without samples must decode, not fail");
}

#[tokio::test]
async fn a_metadata_document_without_its_optional_fields_still_decodes() {
    let stub = Stub::start([(
        METADATA.to_owned(),
        Route::ok(
            r#"{"id":"bogon_asn_v1","updated":"2026-09-04","entries":7,"schema":{},"size":{"csvgz":264}}"#,
        ),
    )])
    .await;
    let client = stub.client().build().expect("build");

    let meta = client.database().metadata("bogon_asn_v1").await.expect("metadata");

    assert_eq!(meta.update_freq, None);
    assert_eq!(meta.sample, None);
}

/// A closed vocabulary in an ANSWER is the API's to extend, so a value this
/// release was not built with comes back as served, in `Other`, and the call
/// answers. Refusing it failed every installed copy the day the API added one
/// (2.12.0). A name spelled like a variant's or in another case is a value no
/// list holds, so it comes back as served too.
#[tokio::test]
async fn a_value_this_release_was_not_built_with_comes_back_as_served() {
    let stub = Stub::start([
        (
            LIST.to_owned(),
            Route::ok(
                r#"{"databases":[{"base":"bogon_ip","name":"Bogon IP","summary":"unroutable ranges","standing":"suspended","open":false,"license_type":"oem","starts":"2026-01-01T00:00:00Z","expires":null,"renews_at":null,"notice_due_at":null,"versions":[{"id":"bogon_ip_v1","version":1,"summary":"v1","formats":["csvgz","parquet","Mmdb","MMDB"]}]}]}"#,
            ),
        ),
        (
            CHECKSUM.to_owned(),
            Route::ok(
                r#"{"id":"bogon_ip_v1","format":"parquet","checksums":{"md5":"m","sha1":"s1","sha256":"s256","sha512":"s512"}}"#,
            ),
        ),
        (
            DOWNLOADS.to_owned(),
            Route::ok(
                r#"{"downloads":[{"dataset_id":"bogon_ip_v1","format":"parquet","outcome":"throttled","sample":false,"open":false,"bytes":null,"http_status":429,"apikey_id":null,"client_ip":null,"user_agent":null,"created":"2026-09-04T10:00:00Z"}]}"#,
            ),
        ),
    ])
    .await;
    let client = stub.client().retries(0).build().expect("build");
    let database = client.database();

    let family = database.list().await.expect("list").remove(0);
    let sums = database.checksums("bogon_ip_v1", DatabaseFormat::Csvgz).await.expect("checksums");
    let attempt = database.downloads(None).await.expect("downloads").remove(0);

    assert_eq!(family.standing, Standing::Other("suspended".to_owned()));
    assert_eq!(family.license_type, Some(LicenseType::Other("oem".to_owned())));
    assert_eq!(
        family.versions[0].formats,
        [
            DatabaseFormat::Csvgz,
            DatabaseFormat::Other("parquet".to_owned()),
            DatabaseFormat::Other("Mmdb".to_owned()),
            DatabaseFormat::Other("MMDB".to_owned()),
        ]
    );
    assert_eq!(sums.sha256, "s256");
    assert_eq!(attempt.outcome, Outcome::Other("throttled".to_owned()));

    // Both readers print the value as served, and serde sends it back as one.
    assert_eq!(
        [family.standing.as_str(), family.license_type.as_ref().expect("oem").as_str()],
        ["suspended", "oem"]
    );
    assert_eq!(
        [family.versions[0].formats[1].to_string(), attempt.outcome.to_string()],
        ["parquet", "throttled"]
    );
    assert_eq!(serde_json::to_string(&family.standing).expect("serialize"), r#""suspended""#);
}

/// A value of the wrong TYPE is no value at all, so it still fails the call,
/// as the API's own fault: a retried `ServerError` carrying the 200.
#[tokio::test]
async fn a_vocabulary_member_of_the_wrong_type_still_fails_the_call() {
    let family = |standing: &str, license_type: &str, formats: &str| {
        format!(
            r#"{{"databases":[{{"base":"bogon_ip","name":"Bogon IP","summary":"s","standing":{standing},"open":false,"license_type":{license_type},"starts":null,"expires":null,"renews_at":null,"notice_due_at":null,"versions":[{{"id":"bogon_ip_v1","version":1,"summary":"v1","formats":{formats}}}]}}]}}"#
        )
    };
    for (shape, body) in [
        ("a numeric standing", family("1", "null", r#"["csvgz"]"#)),
        ("a null standing", family("null", "null", r#"["csvgz"]"#)),
        ("an object standing", family(r#"{"x":1}"#, "null", r#"["csvgz"]"#)),
        ("a boolean license type", family(r#""licensed""#, "true", r#"["csvgz"]"#)),
        ("a null format", family(r#""licensed""#, "null", "[null]")),
        ("a numeric format", family(r#""licensed""#, "null", "[1]")),
    ] {
        let stub = Stub::start([(LIST.to_owned(), Route::ok(body))]).await;
        let client = stub.client().retries(1).build().expect("build");

        let err = client.database().list().await.expect_err(shape);

        assert_eq!(err.kind(), ErrorKind::ServerError, "{shape}: {err}");
        assert_eq!(err.status(), Some(200), "{shape}: {err}");
        assert_eq!(stub.count(), 2, "{shape}: an unreadable answer was not retried");
    }
}

/// `Other` lets a caller NAME a format no release was built with, which the
/// API answers with a 400. It is refused before the network instead, as every
/// other SDK refuses an unpublished format.
#[tokio::test]
async fn a_format_this_release_cannot_request_is_refused_before_the_network() {
    let stub = Stub::start([]).await;
    let client = stub.client().build().expect("build");
    let database = client.database();
    let zip = || DatabaseFormat::Other("zip".to_owned());
    let scratch = std::env::temp_dir().join("internetdata-other-format.zip");

    for (call, err) in [
        ("checksums", database.checksums("bogon_ip_v1", zip()).await.map(drop)),
        ("download_url", database.download_url("bogon_ip_v1", zip()).await.map(drop)),
        ("download_bytes", database.download_bytes("bogon_ip_v1", zip()).await.map(drop)),
        ("download", database.download("bogon_ip_v1", zip(), &scratch).await.map(drop)),
    ]
    .map(|(call, result)| (call, result.expect_err(call)))
    {
        assert!(matches!(err, Error::Config(_)), "{call}: {err}");
        assert_eq!(err.kind(), ErrorKind::BadRequest, "{call}");
        assert!(err.to_string().contains(r#""zip""#), "{call}: {err}");
    }
    assert_eq!(stub.count(), 0, "a format no release publishes reached the network");
    assert!(!scratch.exists(), "a refused download left a file");
}

/// A format read off an answer is handed to a download by reference.
#[tokio::test]
async fn a_format_read_off_an_answer_is_taken_by_reference() {
    let stub = Stub::start([(
        DOWNLOAD.to_owned(),
        Route::json(302, "").header("Location", "https://s3.example/bogon_ip_v1.mmdb"),
    )])
    .await;
    let client = stub.client().build().expect("build");
    let formats = [DatabaseFormat::Mmdb];

    client.database().download_url("bogon_ip_v1", &formats[0]).await.expect("link");

    let target = stub.target(DOWNLOAD).expect("the download endpoint was never asked");
    assert!(target.contains("format=mmdb"), "{target}");
}

/// Refusals are listed alongside successes, and their nullable columns are
/// nullable rather than missing, so a denied attempt has to decode.
#[tokio::test]
async fn the_download_history_decodes_a_refusal_as_well_as_a_success() {
    let stub = Stub::start([(
        DOWNLOADS.to_owned(),
        Route::ok(
            r#"{"downloads":[{"dataset_id":"bogon_ip_v1","format":"csvgz","outcome":"ok","sample":false,"open":true,"bytes":760,"http_status":302,"apikey_id":"ak_1","client_ip":"203.0.113.7","user_agent":"curl/8","created":"2026-09-04T10:00:00.000Z"},{"dataset_id":"vpn_ip_v1","format":"mmdb","outcome":"denied","sample":true,"open":false,"bytes":null,"http_status":403,"apikey_id":null,"client_ip":null,"user_agent":null,"created":"2026-09-04T09:00:00.000Z"}]}"#,
        ),
    )])
    .await;
    let client = stub.client().build().expect("build");

    let attempts = client.database().downloads(Some(2)).await.expect("downloads");

    assert_eq!(attempts.len(), 2);
    assert_eq!(attempts[0].outcome, Outcome::Ok);
    assert_eq!(attempts[0].bytes, Some(760));
    assert_eq!(attempts[1].outcome, Outcome::Denied);
    assert_eq!(attempts[1].bytes, None, "a refusal moved no bytes and says so with null");
    assert_eq!(attempts[1].apikey_id, None);
    assert_eq!([attempts[0].sample, attempts[1].sample], [false, true]);
    assert_eq!([attempts[0].open, attempts[1].open], [true, false]);
    let target = stub.target(DOWNLOADS).expect("the downloads endpoint was never asked");
    assert!(target.contains("limit=2"), "{target}");
}

/// `None` must send no `limit` at all rather than a literal, so the API's own
/// default applies and a later change to it reaches this client for free.
#[tokio::test]
async fn no_limit_sends_no_limit() {
    let stub = Stub::start([(DOWNLOADS.to_owned(), Route::ok(r#"{"downloads":[]}"#))]).await;
    let client = stub.client().build().expect("build");

    client.database().downloads(None).await.expect("downloads");

    let target = stub.target(DOWNLOADS).expect("the downloads endpoint was never asked");
    assert!(!target.contains("limit"), "{target}");
}

/// The download endpoint answers 302 to object storage, and the database behind
/// it reaches gigabytes. The origin here PROMISES 8 GiB, so a client that
/// follows the redirect is caught by the request count rather than by the wait.
#[tokio::test]
async fn download_url_returns_the_redirect_rather_than_following_it() {
    let stub = Stub::start([]).await;
    let location = format!("{}/huge.mmdb", stub.base_url);
    stub.route(DOWNLOAD, Route::json(302, "").header("Location", &location));
    stub.route("/huge.mmdb", Route::ok("").promising(8 * 1024 * 1024 * 1024));
    let client = stub.client().build().expect("build");

    let url = client
        .database()
        .download_url("bogon_ip_v1", DatabaseFormat::Mmdb)
        .await
        .expect("download_url");

    assert_eq!(url, location);
    assert_eq!(stub.calls(), vec![DOWNLOAD], "the redirect must not be followed");
}

/// The link authorizes itself, so it can be handed to anything that speaks HTTP.
/// That is only true if none of the caller's credential rode along in it.
#[tokio::test]
async fn the_returned_link_carries_no_credential_of_ours() {
    let stub = Stub::start([]).await;
    let location = format!("{}/files/bogon_ip_v1.csv.gz?X-Amz-Signature=presigned", stub.base_url);
    stub.route(DOWNLOAD, Route::json(302, "").header("Location", &location));
    let client = stub.client().build().expect("build");

    let url = client
        .database()
        .download_url("bogon_ip_v1", DatabaseFormat::Csvgz)
        .await
        .expect("download_url");

    assert!(!url.contains(KEY), "the API key came back inside the presigned link");
}

/// reqwest follows redirects by DEFAULT and the policy is a client-level setting
/// with no per-request override, so a caller-supplied client is the one way this
/// can still go wrong. It is refused rather than silently downloaded.
#[tokio::test]
async fn a_redirect_following_http_client_is_refused_not_obeyed() {
    let stub = Stub::start([]).await;
    let location = format!("{}/huge.mmdb", stub.base_url);
    stub.route(DOWNLOAD, Route::json(302, "").header("Location", &location));
    stub.route("/huge.mmdb", Route::ok("").promising(8 * 1024 * 1024 * 1024));
    let client = stub.client().http_client(reqwest::Client::new()).build().expect("build");

    let err = client
        .database()
        .download_url("bogon_ip_v1", DatabaseFormat::Mmdb)
        .await
        .expect_err("a followed redirect has no Location left to return");

    assert!(err.message().contains("redirect::Policy::none"), "{}", err.message());
}

/// With neither TLS feature no `https` request can leave, and the error said
/// only that the request could not be sent.
#[cfg(not(any(feature = "rustls-tls", feature = "native-tls")))]
#[tokio::test]
async fn a_build_without_tls_says_which_features_would_send() {
    let client = internetdata::Client::builder()
        .base_url("https://127.0.0.1:9")
        .retries(0)
        .build()
        .expect("build");

    let err = client.lookup("8.8.8.8").await.expect_err("nothing can speak TLS");

    assert_eq!(err.kind(), ErrorKind::Network, "{err}");
    for named in ["without a TLS feature", "rustls-tls", "native-tls"] {
        assert!(err.to_string().contains(named), "{named}: {err}");
    }
}

/// A redirect with no usable `Location` is no link: an empty one was handed back
/// as the download link, `""`.
#[tokio::test]
async fn a_redirect_without_a_location_is_a_retried_server_error() {
    for (name, route) in
        [("missing", Route::json(302, "")), ("empty", Route::json(302, "").header("Location", ""))]
    {
        let stub = Stub::start([(DOWNLOAD.to_owned(), route)]).await;
        let client = stub.client().retries(2).build().expect("build");

        let outcome = client.database().download_url("bogon_ip_v1", DatabaseFormat::Csvgz).await;

        let Err(err) = outcome else { panic!("{name}: handed back {outcome:?}") };
        assert_eq!(err.kind(), ErrorKind::ServerError, "{name}: {err}");
        assert_eq!(err.status(), Some(302), "{name}: the status");
        assert_eq!(stub.count(), 3, "{name}: retried like an outage");
    }
}

/// A `Location` that is no whole `http(s)` URL is no link anyone can fetch, and
/// the error does not print it: a link's query is its signature.
#[tokio::test]
async fn a_location_that_is_no_whole_url_is_a_retried_server_error() {
    const LOCATIONS: [&str; 8] = [
        "/dl/x?sig=topsecret",
        "//host.example/x?sig=topsecret",
        "topsecret",
        "ftp://host.example/topsecret",
        "http:topsecret",
        "https:///topsecret",
        "https://?sig=topsecret",
        "file:///topsecret",
    ];
    // Each case waits out two backoffs, so they run side by side.
    let mut cases = tokio::task::JoinSet::new();
    for location in LOCATIONS {
        cases.spawn(async move {
            let route = Route::json(302, "").header("Location", location);
            let stub = Stub::start([(DOWNLOAD.to_owned(), route)]).await;
            let client = stub.client().retries(2).build().expect("build");

            let got = client.database().download_url("bogon_ip_v1", DatabaseFormat::Csvgz).await;

            let Err(err) = got else { panic!("{location}: handed back {got:?}") };
            assert_eq!(err.kind(), ErrorKind::ServerError, "{location}: {err}");
            assert_eq!(err.status(), Some(302), "{location}");
            assert_eq!(stub.count(), 3, "{location}: retried like an outage");
            assert!(!format!("{err} {err:?}").contains("topsecret"), "{location}: {err}");
        });
    }
    while let Some(case) = cases.join_next().await {
        case.expect("case");
    }
}

/// A 2xx a call cannot read is no answer: the server_error an outage is,
/// carrying the status, and retried like one. download_url read every 2xx as a
/// redirect a caller's client had followed, a bad_request sent once (2.4.2,
/// measured 2026-10-08), so its answer is in the table too.
#[tokio::test]
async fn an_answer_a_call_cannot_read_is_a_retried_server_error() {
    const BODIES: [(&str, &str); 9] = [
        ("an HTML page", "<html>gateway</html>"),
        ("a cut-off body", r#"{"databases":["#),
        ("an empty body", ""),
        ("an array", "[]"),
        ("a string", r#""x""#),
        ("null", "null"),
        ("an empty object", "{}"),
        (
            "members of the wrong type",
            r#"{"databases":{},"checksums":[],"downloads":"x","id":"x"}"#,
        ),
        (
            "entries without their members",
            r#"{"databases":[{}],"checksums":{},"downloads":[{}],"id":"x","format":"csvgz"}"#,
        ),
    ];
    // Each case waits out two backoffs, so they run side by side.
    let mut cases = tokio::task::JoinSet::new();
    for path in [LIST, METADATA, CHECKSUM, DOWNLOADS, DOWNLOAD] {
        for (name, body) in BODIES {
            cases.spawn(async move {
                let stub = Stub::start([(path.to_owned(), Route::ok(body))]).await;
                let client = stub.client().retries(2).build().expect("build");
                let db = client.database();
                let outcome = match path {
                    LIST => db.list().await.map(drop),
                    METADATA => db.metadata("bogon_ip_v1").await.map(drop),
                    CHECKSUM => db.checksums("bogon_ip_v1", DatabaseFormat::Csvgz).await.map(drop),
                    DOWNLOADS => db.downloads(None).await.map(drop),
                    _ => db.download_url("bogon_ip_v1", DatabaseFormat::Csvgz).await.map(drop),
                };
                let Err(err) = outcome else { panic!("{path}, {name}: returned an answer") };
                assert_eq!(err.kind(), ErrorKind::ServerError, "{path}, {name}: {err}");
                assert_eq!(err.status(), Some(200), "{path}, {name}: the status");
                assert_eq!(stub.count(), 3, "{path}, {name}: retried like an outage");
            });
        }
    }
    while let Some(case) = cases.join_next().await {
        case.expect("case");
    }
}

/// A date member is read only in the form its `format` names, on a day and at
/// a time that exist. chrono's own reader took `2026-10-5`, ` 2026-10-20`,
/// `+0500`, a space for the `T` and a leap second as some date through 2.7.2.
#[tokio::test]
async fn a_date_in_any_other_form_is_a_retried_server_error() {
    const DATE_TIMES: [&str; 12] = [
        "x",
        "tomorrow",
        "2026-02-30T00:00:00Z",
        "2026-10-20T24:00:00Z",
        "2026-10-20T10:00:00",
        "2026-10-20",
        "2026-10-20 10:00:00Z",
        "2026-10-20T10:00:00Z\n",
        "2026-10-20T10:00:00+0500",
        "2026-10-20T23:59:60Z",
        " 2026-10-20T10:00:00Z",
        "+002026-10-20T10:00:00Z",
    ];
    const DATES: [&str; 8] = [
        "x",
        "2026-02-30",
        "2026-10-5",
        "2026-1-05",
        " 2026-10-20",
        "+2026-10-20",
        "-0001-10-20",
        "2026-10-20T00:00:00Z",
    ];
    let family = |starts: &str| {
        format!(
            r#"{{"databases":[{{"base":"asn","name":"ASN","summary":"s","standing":"licensed","open":false,"license_type":"standard","starts":"{starts}","expires":null,"renews_at":null,"notice_due_at":null,"versions":[]}}]}}"#
        )
    };
    let attempt = |created: &str| {
        format!(
            r#"{{"downloads":[{{"dataset_id":"asn_v1","format":"csvgz","outcome":"ok","sample":false,"open":true,"bytes":1,"http_status":302,"apikey_id":null,"client_ip":null,"user_agent":null,"created":"{created}"}}]}}"#
        )
    };
    let metadata = |updated: &str| {
        format!(
            r#"{{"id":"asn_v1","updated":"{updated}","entries":1,"schema":{{}},"size":{{"csvgz":1}}}}"#
        )
    };
    let mut cases = Vec::new();
    for value in DATE_TIMES {
        cases.push((LIST, value, family(value)));
        cases.push((DOWNLOADS, value, attempt(value)));
    }
    cases.extend(DATES.map(|value| (METADATA, value, metadata(value))));
    // Each case waits out two backoffs, so they run side by side.
    let mut checks = tokio::task::JoinSet::new();
    for (path, value, body) in cases {
        checks.spawn(async move {
            let stub = Stub::start([(path.to_owned(), Route::ok(body))]).await;
            let client = stub.client().retries(2).build().expect("build");
            let db = client.database();
            let outcome = match path {
                LIST => db.list().await.map(drop),
                DOWNLOADS => db.downloads(None).await.map(drop),
                _ => db.metadata("asn_v1").await.map(drop),
            };
            let Err(err) = outcome else { panic!("{path}, {value:?}: read as a date") };
            assert_eq!(err.kind(), ErrorKind::ServerError, "{path}, {value:?}: {err}");
            assert_eq!(err.status(), Some(200), "{path}, {value:?}: the status");
            assert_eq!(stub.count(), 3, "{path}, {value:?}: retried like an outage");
        });
    }
    while let Some(check) = checks.join_next().await {
        check.expect("case");
    }
}

/// A `sample` row is an object, and the generator reads one as any JSON value,
/// so a row of `1`, `"x"`, `[]`, `true` or `null` came back as the answer
/// through 2.7.4.
#[tokio::test]
async fn a_sample_row_that_is_no_object_is_a_retried_server_error() {
    const ROWS: [&str; 6] = ["1", r#""x""#, "[]", "[1,2]", "true", "null"];
    let metadata = |row: &str| {
        format!(
            r#"{{"id":"asn_v1","updated":"2026-10-20","entries":2,"schema":{{}},"size":{{"csvgz":1}},"sample":{{"csvgz":[{{"asn":1}},{row}]}}}}"#
        )
    };
    // Each case waits out two backoffs, so they run side by side.
    let mut checks = tokio::task::JoinSet::new();
    for row in ROWS {
        let body = metadata(row);
        checks.spawn(async move {
            let stub = Stub::start([(METADATA.to_owned(), Route::ok(body))]).await;
            let client = stub.client().retries(2).build().expect("build");
            let Err(err) = client.database().metadata("asn_v1").await else {
                panic!("{row}: read as a sample row")
            };
            assert_eq!(err.kind(), ErrorKind::ServerError, "{row}: {err}");
            assert_eq!(err.status(), Some(200), "{row}: the status");
            assert_eq!(stub.count(), 3, "{row}: retried like an outage");
        });
    }
    while let Some(check) = checks.join_next().await {
        check.expect("case");
    }

    let stub = Stub::start([(METADATA.to_owned(), Route::ok(metadata(r#"{"asn":2}"#)))]).await;
    let client = stub.client().build().expect("build");
    let meta = client.database().metadata("asn_v1").await.expect("metadata");
    let sample = meta.sample.expect("the sample");
    assert_eq!(sample["csvgz"], [serde_json::json!({"asn": 1}), serde_json::json!({"asn": 2})]);
}

/// A 404 from a misspelled database ID is a CLIENT error. Letting it fall
/// through to the retryable `server_error` default is the mistake three of the
/// four VPNDetection SDKs shipped with.
#[tokio::test]
async fn an_unknown_database_is_not_retried() {
    let stub =
        Stub::start([(METADATA.to_owned(), Route::json(404, r#"{"rc":"UNKNOWN_DATASET"}"#))]).await;
    let client = stub.client().retries(3).build().expect("build");

    let err = client.database().metadata("no_such_database").await.expect_err("404");

    assert_eq!(err.kind(), ErrorKind::BadRequest);
    assert!(!err.retryable());
    assert_eq!(err.message(), "UNKNOWN_DATASET");
    assert_eq!(stub.count(), 1);
}

/// A 429 with no Retry-After is a spent allowance, and retrying it is hammering
/// a quota that will not recover until its window rolls over.
#[tokio::test]
async fn a_spent_quota_is_never_retried() {
    let stub =
        Stub::start([(LIST.to_owned(), Route::json(429, r#"{"rc":"QUOTA_EXCEEDED"}"#))]).await;
    let client = stub.client().retries(5).build().expect("build");

    let err = client.database().list().await.expect_err("a 429 should fail");

    assert_eq!(err.kind(), ErrorKind::QuotaExceeded);
    assert_eq!(stub.count(), 1);
}

#[tokio::test]
async fn a_rate_limit_is_retried_after_the_server_supplied_wait() {
    let stub = Stub::start([(
        LIST.to_owned(),
        Route::json(429, r#"{"rc":"RATE_LIMITED"}"#).header("Retry-After", "1"),
    )])
    .await;
    let client = stub.client().retries(1).build().expect("build");

    let start = Instant::now();
    client.database().list().await.expect_err("the call should still have failed");

    assert_eq!(stub.count(), 2);
    // The header, not the backoff schedule, decides the wait.
    assert!(start.elapsed() >= Duration::from_secs(1), "waited {:?}", start.elapsed());
}

/// Past 2^31 - 1 ms a `Retry-After` is waited out on the client's own backoff,
/// still a throttle: 2147484 held a call for 24.8 days, and 9223372036854775807
/// or a year-9999 date for good (2.2.1). Object storage's is bounded the same
/// way, in download.rs.
#[tokio::test]
async fn a_retry_after_past_its_bound_waits_the_backoff() {
    for value in ["2147484", "9223372036854775807", "Fri, 31 Dec 9999 23:59:59 GMT"] {
        let stub = Stub::start([]).await;
        stub.sequence(
            LIST,
            [
                Route::json(429, r#"{"rc":"RATE_LIMITED"}"#).header("Retry-After", value),
                Route::ok(r#"{"databases":[]}"#),
            ],
        );
        let client = stub.client().build().expect("build");

        let listed = tokio::time::timeout(Duration::from_secs(5), client.database().list())
            .await
            .unwrap_or_else(|_| panic!("Retry-After {value} held the call"));

        listed.unwrap_or_else(|e| panic!("Retry-After {value}: {e}"));
        assert_eq!(stub.count(), 2, "Retry-After {value}");
    }

    // One below the bound is still the server's to set.
    let stub = Stub::start([]).await;
    stub.sequence(
        LIST,
        [Route::json(429, r#"{"rc":"RATE_LIMITED"}"#).header("Retry-After", "2147483")],
    );
    let client = stub.client().build().expect("build");
    let held = tokio::time::timeout(Duration::from_secs(2), client.database().list()).await;
    assert!(held.is_err(), "Retry-After 2147483 was not waited out");

    // One past u64 never parses, so its 429 stays a spent quota.
    let stub = Stub::start([(
        LIST.to_owned(),
        Route::json(429, r#"{"rc":"RATE_LIMITED"}"#).header("Retry-After", "18446744073709551616"),
    )])
    .await;
    let client = stub.client().build().expect("build");
    let err = client.database().list().await.expect_err("a spent quota");
    assert_eq!(err.kind(), ErrorKind::QuotaExceeded, "{err}");
    assert_eq!(stub.count(), 1);
}

/// An HTTP date comes in three forms, and RFC 9110 has a recipient read all
/// three: RFC 850's and asctime's were read as no date at all, so a throttle
/// dated in either was a spent quota (2.4.2, measured 2026-10-08). What only a
/// general date parser would read stays a spent quota, and so does a signed
/// count: `+1` waited a second (2.5.0, measured 2026-10-09).
#[tokio::test]
async fn a_retry_after_is_seconds_or_an_http_date_and_nothing_else() {
    let throttled =
        |value: &str| Route::json(429, r#"{"rc":"RATE_LIMITED"}"#).header("Retry-After", value);
    // Past dates, so each wait is zero.
    for value in [
        "Sun, 06 Nov 1994 08:49:37 GMT",
        "Sunday, 06-Nov-94 08:49:37 GMT",
        "Sun Nov  6 08:49:37 1994",
    ] {
        let stub = Stub::start([(LIST.to_owned(), throttled(value))]).await;
        let client = stub.client().retries(1).build().expect("build");
        let err = client.database().list().await.expect_err("still throttled");
        assert_eq!(err.kind(), ErrorKind::RateLimited, "{value}: {err}");
        assert_eq!(stub.count(), 2, "{value}");
    }
    for value in ["+1", "-1", "x", "tomorrow", "+1 day", "1e400", "0x10", "1_0", "1e3", "1.5"] {
        let stub = Stub::start([(LIST.to_owned(), throttled(value))]).await;
        let client = stub.client().retries(1).build().expect("build");
        let err = client.database().list().await.expect_err("a spent quota");
        assert_eq!(err.kind(), ErrorKind::QuotaExceeded, "{value}: {err}");
        assert_eq!(stub.count(), 1, "{value}");
    }
}

#[tokio::test]
async fn a_server_fault_is_retried_up_to_the_configured_budget() {
    let stub = Stub::start([(LIST.to_owned(), Route::json(503, r#"{"rc":"UNAVAILABLE"}"#))]).await;
    let client = stub.client().retries(2).build().expect("build");

    let err = client.database().list().await.expect_err("a 503 should fail");

    assert!(err.retryable());
    // One initial attempt plus two retries.
    assert_eq!(stub.count(), 3);
}

/// The key travels as a bearer token and nowhere else. The generated client
/// sends a configured key as `?apikey=` too, which the v2 endpoints do not
/// accept and a proxy would log.
#[tokio::test]
async fn the_key_travels_as_a_bearer_token_and_not_in_the_query_string() {
    let stub = Stub::start([(LIST.to_owned(), Route::ok(r#"{"databases":[]}"#))]).await;
    let client = stub.client().build().expect("build");

    client.database().list().await.expect("list");

    let call = &stub.requests()[0];
    assert_eq!(call.header("authorization"), Some(format!("Bearer {KEY}").as_str()));
    let target = stub.target(LIST).expect("the list endpoint was never asked");
    assert!(!target.contains(KEY), "the key reached the query string: {target}");
}

/// A key of blanks sent `Bearer` and the blank, which reads as a wrong key rather
/// than none; the blanks around a key, a file's newline among them, are no part
/// of it.
#[tokio::test]
async fn a_key_is_trimmed_and_a_blank_one_is_no_key() {
    let stub = Stub::start([(LIST.to_owned(), Route::ok(r#"{"databases":[]}"#))]).await;

    for key in ["   ", "\t", " \r\n "] {
        let client = stub.anonymous().api_key(key).build().expect("build");
        client.database().list().await.expect("list");
    }
    let client = stub.anonymous().api_key(format!(" {KEY}\r\n")).build().expect("build");
    client.database().list().await.expect("list");

    let calls = stub.requests();
    assert_eq!(calls.len(), 4);
    for call in &calls[..3] {
        assert_eq!(call.header("authorization"), None);
    }
    assert_eq!(calls[3].header("authorization"), Some(format!("Bearer {KEY}").as_str()));
}

/// A key holding a character past ASCII goes out as its UTF-8 bytes. Built as a
/// `String` header value it failed every call as a retried `network` error with
/// nothing sent, through 4.1.0.
#[tokio::test]
async fn a_key_holding_characters_past_ascii_is_sent_as_utf8() {
    let stub = Stub::start([(LIST.to_owned(), Route::ok(r#"{"databases":[]}"#))]).await;
    let keys = ["sk-t\u{e9}st", "sk-\u{4e2d}\u{6587}", "sk\u{2028}test"];

    for key in keys {
        let client = stub.anonymous().api_key(key).retries(0).build().expect(key);
        client.database().list().await.expect(key);
    }

    let calls = stub.requests();
    assert_eq!(calls.len(), keys.len());
    for (call, key) in calls.iter().zip(keys) {
        assert_eq!(call.header("authorization"), Some(format!("Bearer {key}").as_str()));
    }
}

/// A builder printed into a log shows no key: through 4.7.0 it printed it whole.
#[test]
fn a_printed_builder_or_client_never_shows_the_key() {
    let builder = internetdata::Client::builder().api_key("secret-key-never-printed");
    let printed = format!("{builder:?} {builder:#?}");
    assert!(printed.contains(r#"api_key: Some("[redacted]")"#), "{printed}");
    let client = builder.build().expect("build");
    let printed =
        format!("{printed} {client:?} {client:#?} {:?} {:?}", client.database(), client.oauth());
    assert!(!printed.contains("secret-key-never-printed"), "{printed}");

    let keyless = internetdata::Client::builder();
    assert!(format!("{keyless:?}").contains("api_key: None"), "{keyless:?}");
}

/// Through 4.7.0 it printed every cached answer, so a server logging its client
/// wrote its visitors' addresses into the line.
#[tokio::test]
async fn a_printed_client_lists_no_looked_up_address() {
    let stub = Stub::start(Stub::ok_routes(&["45.83.91.1"])).await;
    let client = stub.client().build().expect("build");
    client.lookup("45.83.91.1").await.expect("lookup");

    let printed = format!("{client:?} {client:#?} {:?} {:?}", client.database(), client.oauth());
    assert!(!printed.contains("45.83.91.1"), "{printed}");
}

/// reqwest failed every call with such a key as a retried `network` error with
/// nothing sent, and a tab went out on the wire.
#[test]
fn a_key_holding_a_control_character_is_refused_at_build() {
    for key in
        ["sk\u{1}test", "sk-test\u{7f}", "sk\ttest", "sk-test\r\nX-Injected: 1", "sk\u{85}test"]
    {
        let err = internetdata::Client::builder().api_key(key).build().expect_err(key);
        assert_eq!(err.kind(), ErrorKind::BadRequest, "{key:?}");
        assert!(err.to_string().contains("control character"), "{err}");
        assert!(!err.to_string().contains("sk"), "the key reached the message: {err}");
    }
}

/// Every database endpoint is licensed, so a keyless client gets a 401 from each.
/// It still has to BUILD and to send no credential at all, because a database
/// offered without a license would need exactly this client. The empty arm is
/// what an unset `${{ secrets.X }}` interpolates to, where `Bearer ` with
/// nothing behind it is a worse answer than no header.
#[tokio::test]
async fn a_client_without_a_key_sends_no_authorization_header() {
    let stub = Stub::start([(LIST.to_owned(), Route::json(401, r#"{"rc":"UNAUTHORIZED"}"#))]).await;

    for builder in [stub.anonymous(), stub.anonymous().api_key("")] {
        let client = builder.retries(0).build().expect("build");

        let err = client
            .database()
            .list()
            .await
            .expect_err("an anonymous caller cannot enumerate the catalog");

        assert_eq!(err.kind(), ErrorKind::Unauthorized);
    }

    assert_eq!(stub.count(), 2);
    for call in stub.requests() {
        assert_eq!(call.header("authorization"), None);
    }
}

#[test]
fn the_builder_rejects_an_unusable_base_url() {
    assert!(Client::builder().base_url("not a url").build().is_err());
    assert!(Client::builder().base_url("/relative").build().is_err());
    assert!(Client::builder().base_url("https://internetdata.io").build().is_ok());
}

/// A raw `/`, `?` or `#` in a password ends the host there, so
/// `https://alice:123/456@api.internetdata.io` names the host `alice`, and the
/// key went to it.
#[test]
fn corpus_a_base_url_whose_password_ends_the_host_early_is_refused() {
    let section = support::corpus::load().base_url_login;
    // The same mistake in the other spellings a URL parser reads.
    let also = [
        r"https://alice:123\456@api.internetdata.io",
        "https:alice:123/456@api.internetdata.io",
        "https:////alice:123/456@api.internetdata.io",
        " https:\t//alice:123/456@api.internetdata.io",
        "https://alice:123/456@api.internetdata.io/v1/..",
        "https://alice:123/x/@localhost:8080",
        "https://alice:12/3/@gateway/v1",
        "https://alice:12//@localhost",
        "https://proxy.example.test/v1/@edge",
    ];
    for url in section.refused.iter().map(String::as_str).chain(also) {
        let err = Client::builder().base_url(url).api_key(KEY).build().expect_err(url);

        assert_eq!(err.kind(), ErrorKind::BadRequest, "{url}: {}", section.why);
        let said = format!("{err} {err:?}");
        for part in ["alice", "123", "456", "internetdata.io", "localhost", "gateway", "/v1"] {
            assert!(!said.contains(part), "{url} is quoted back: {said}");
        }
        let options = internetdata::middleware::Options::new().base_url(url).api_key(KEY);
        assert!(internetdata::middleware::Core::new(options).is_err(), "{url}");
    }
    // A login that is percent-encoded leaves the host where it was written, and
    // the last `@` before the path ends it.
    let kept = [
        "https://alice:123%2F456@api.internetdata.io",
        "https://alice@example.com:pw@proxy.example.test/v1",
    ];
    for url in section.accepted.iter().map(String::as_str).chain(kept) {
        Client::builder().base_url(url).api_key(KEY).build().expect(url);
    }
}

/// A trailing slash on the base URL must not produce `//api/v2/...`, which some
/// proxies answer with a redirect and others with a 404.
#[tokio::test]
async fn a_trailing_slash_on_the_base_url_is_not_doubled() {
    const METADATA_PATH: &str = "/.well-known/oauth-authorization-server";
    for slashes in 1..=3 {
        let stub = Stub::start([
            (LIST.to_owned(), Route::ok(r#"{"databases":[]}"#)),
            (
                METADATA_PATH.to_owned(),
                Route::ok(
                    r#"{"issuer":"https://api.example.test",
                    "authorization_endpoint":"https://api.example.test/oauth/authorize",
                    "token_endpoint":"https://api.example.test/oauth/token"}"#,
                ),
            ),
            (DOWNLOAD.to_owned(), Route::json(302, "").header("Location", "https://s3.test/x")),
        ])
        .await;
        let client = Client::builder()
            .base_url(format!("{}{}", stub.base_url, "/".repeat(slashes)))
            .api_key(KEY)
            .build()
            .expect("build");

        client.database().list().await.expect("list");
        client.oauth().metadata().await.expect("metadata");
        client.database().download_url("x_v1", DatabaseFormat::Csvgz).await.expect("link");

        assert_eq!(stub.calls(), vec![LIST, METADATA_PATH, DOWNLOAD], "{slashes} slash(es)");
    }
}

/// Far below the client's 30 second read timeout, so the only bound that can
/// end a stalled call this quickly is the whole-attempt one.
const TIMEOUT: Duration = Duration::from_millis(300);

/// A deadline that stopped at the response head would never end a body stalled
/// after it, nor one trickled a byte at a time so that no single read stalls:
/// the read timeout ends the first only after 30 seconds and never fires on the
/// second.
#[tokio::test]
async fn the_timeout_covers_a_body_that_stalls_or_trickles() {
    let answer = format!(r#"{{"databases":[],"pad":"{}"}}"#, "x".repeat(100));
    for (shape, route) in [
        ("stalled", Route::ok(answer.clone()).stalling_after(8)),
        ("trickled", Route::ok(answer.clone()).trickling(Duration::from_millis(20))),
    ] {
        let stub = Stub::start([(LIST.to_owned(), route)]).await;
        let client = stub.client().retries(0).timeout(TIMEOUT).build().expect("build");

        let (err, took) = failing(client.database().list()).await;

        assert_timed_out(shape, &err);
        assert!(took >= TIMEOUT && took < TIMEOUT * 3, "{shape}: the timeout fired after {took:?}");
    }
}

/// Every call reads the client's timeout separately, and one that forgot would
/// still compile. The origin answers nothing for two seconds, so a call left
/// unbounded answers late rather than failing.
#[tokio::test]
async fn the_timeout_bounds_every_database_call() {
    let late = Duration::from_secs(2);
    let stub = Stub::start([
        (LIST.to_owned(), Route::ok(r#"{"databases":[]}"#).waiting(late)),
        (METADATA.to_owned(), Route::ok("{}").waiting(late)),
        (CHECKSUM.to_owned(), Route::ok("{}").waiting(late)),
        (DOWNLOADS.to_owned(), Route::ok(r#"{"downloads":[]}"#).waiting(late)),
        (
            DOWNLOAD.to_owned(),
            Route::json(302, "").header("Location", "https://s3.example/x").waiting(late),
        ),
    ])
    .await;
    let client = stub.client().retries(0).timeout(TIMEOUT).build().expect("build");
    let database = client.database();

    for (call, (err, took)) in [
        ("list", failing(database.list()).await),
        ("metadata", failing(database.metadata("bogon_ip_v1")).await),
        ("checksums", failing(database.checksums("bogon_ip_v1", DatabaseFormat::Csvgz)).await),
        ("downloads", failing(database.downloads(None)).await),
        (
            "download_url",
            failing(database.download_url("bogon_ip_v1", DatabaseFormat::Csvgz)).await,
        ),
    ] {
        assert_timed_out(call, &err);
        assert!(took < late, "{call} waited {took:?}: the client's timeout never fired");
    }
}

/// Retried like any transport failure, and each attempt gets the whole bound.
#[tokio::test]
async fn each_attempt_gets_the_whole_timeout() {
    let stub =
        Stub::start([(LIST.to_owned(), Route::ok(r#"{"databases":[]}"#).stalling_after(4))]).await;
    let client = stub.client().retries(1).timeout(TIMEOUT).build().expect("build");

    let (err, took) = failing(client.database().list()).await;

    assert_eq!(stub.count(), 2, "a timed-out attempt was not retried");
    assert_timed_out("list", &err);
    assert!(
        took >= TIMEOUT * 2 && took < Duration::from_secs(5),
        "two attempts ended after {took:?}"
    );
}

#[tokio::test]
async fn a_zero_timeout_is_refused_at_build() {
    let err = Client::builder().timeout(Duration::ZERO).build().expect_err("a zero timeout built");
    assert!(matches!(err, Error::Config(_)), "{err}");
}

/// Awaits a call that must fail, and how long it took to.
async fn failing<T: std::fmt::Debug>(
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

/// A user and password written into the base URL are sent, and reach nothing the
/// crate prints or a link for a visitor's browser.
#[tokio::test]
async fn a_login_in_the_base_url_is_never_printed() {
    let stub = Stub::start([("/8.8.8.8".to_owned(), Route::ok(support::answer("8.8.8.8")))]).await;
    let base = stub.base_url.replace("//", "//someone:hunter2@");
    let builder = Client::builder().base_url(&base);
    let mut printed = vec![format!("{builder:?}")];
    let client = builder.build().expect("build");

    client.lookup("8.8.8.8").await.expect("lookup");
    let sent = stub.requests();
    assert!(
        sent[0].headers.iter().any(|(_, value)| value == "Basic c29tZW9uZTpodW50ZXIy"),
        "the login is still sent: {:?}",
        sent[0].headers
    );

    let url = client
        .oauth()
        .authorization_url("id", "https://a.example/callback", "challenge")
        .expect("url");
    assert!(url.starts_with(&format!("{}/oauth/authorize?", stub.base_url)), "{url}");
    printed.extend([
        url,
        format!("{client:?}"),
        format!("{:?}", client.oauth()),
        format!("{:?}", client.database()),
    ]);
    // One the builder refuses is not quoted back, parsed or not.
    for bad in [
        "https://someone:hunter2@exa mple",
        "https://someone:hunter2@host:99999",
        "someone:hunter2@api.example.com",
    ] {
        let builder = Client::builder().base_url(bad);
        printed.push(format!("{builder:?}"));
        let err = builder.build().expect_err(bad);
        printed.extend([err.to_string(), format!("{err:?}")]);
    }
    for text in printed {
        assert!(!text.contains("hunter2") && !text.contains("someone"), "{text}");
    }

    // A page served as a 200 on the download link is still an outage, not a
    // redirect the client followed.
    stub.route(DOWNLOAD, Route::ok("<html>"));
    let plain = Client::builder().base_url(&base).retries(0).build().expect("build");
    let outcome = plain.database().download_url("bogon_ip_v1", DatabaseFormat::Csvgz).await;
    let err = outcome.expect_err("a page");
    assert_eq!(err.kind(), ErrorKind::ServerError, "{err}");
}

/// A request carries one `Authorization` header, and with a key it is the key's:
/// the login in the base URL is left off every API request, never sent in the
/// key's place or beside it. Without a key the login goes as Basic.
#[tokio::test]
async fn the_key_goes_rather_than_a_login_in_the_base_url() {
    let stub = Stub::start([
        ("/8.8.8.8".to_owned(), Route::ok(support::answer("8.8.8.8"))),
        (LIST.to_owned(), Route::ok(r#"{"databases":[]}"#)),
        (DOWNLOAD.to_owned(), Route::json(302, "").header("location", "https://a.example/file")),
    ])
    .await;

    let bearer = format!("Bearer {KEY}");
    for (login, keyed, header) in [
        ("someone:hunter2", true, bearer.as_str()),
        ("token", true, bearer.as_str()),
        ("%E9:pw", true, bearer.as_str()),
        ("someone:hunter2", false, "Basic c29tZW9uZTpodW50ZXIy"),
        ("token", false, "Basic dG9rZW46"),
    ] {
        let base = stub.base_url.replace("//", &format!("//{login}@"));
        let builder = if keyed { stub.client() } else { stub.anonymous() };
        let client = builder.base_url(base).build().expect("build");
        let before = stub.count();
        client.lookup("8.8.8.8").await.expect("lookup");
        client.lookup_batch(["8.8.4.4"], BatchOptions::new()).await;
        client.database().list().await.expect("list");
        client.database().download_url("bogon_ip_v1", DatabaseFormat::Csvgz).await.expect("link");

        let calls = stub.requests().split_off(before);
        assert_eq!(calls.len(), 4, "{login}");
        for call in calls {
            let sent: Vec<&str> = call
                .headers
                .iter()
                .filter(|(name, _)| name == "authorization")
                .map(|(_, value)| value.as_str())
                .collect();
            assert_eq!(sent, [header], "{login}: {} {}", call.method, call.path);
        }
    }
}

/// reqwest leaves a login it cannot decode in the URL, so a page on the download
/// link is compared without it either way.
#[tokio::test]
async fn a_page_on_the_download_link_is_an_outage_with_a_login_that_cannot_be_decoded() {
    let stub = Stub::start([(DOWNLOAD.to_owned(), Route::ok("<html>"))]).await;
    let base = stub.base_url.replace("//", "//%E9:pw@");
    for builder in [stub.anonymous(), stub.client()] {
        let client = builder.base_url(&base).retries(0).build().expect("build");

        let outcome = client.database().download_url("bogon_ip_v1", DatabaseFormat::Csvgz).await;

        let err = outcome.expect_err("a page");
        assert_eq!(err.kind(), ErrorKind::ServerError, "{err}");
        assert_eq!(err.status(), Some(200), "{err}");
    }
}

/// A redirect to another origin never carries the login, through a caller's own
/// client that follows one.
#[tokio::test]
async fn a_redirect_to_another_origin_carries_no_login() {
    let ip = "8.8.8.8";
    let other = Stub::start([(format!("/{ip}"), Route::ok(support::answer(ip)))]).await;
    let moved = Route::json(302, "").header("location", &format!("{}/{ip}", other.base_url));
    let stub = Stub::start([(format!("/{ip}"), moved)]).await;
    let client = stub
        .client()
        .base_url(stub.base_url.replace("//", "//someone:hunter2@"))
        .http_client(reqwest::Client::new())
        .build()
        .expect("build");

    client.lookup(ip).await.expect("lookup");

    assert!(stub.requests()[0].header("authorization").is_some(), "the origin is sent it");
    assert_eq!(other.requests()[0].header("authorization"), None);
}
