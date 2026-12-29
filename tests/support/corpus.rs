// The shared conformance corpus, generated into testdata/ and
// identical across every InternetData SDK. It is embedded rather than read at
// run time so a missing or malformed corpus is a build failure.
#![allow(dead_code)]

use std::collections::HashMap;

use serde::Deserialize;
use serde_json::Value;

pub fn load() -> Corpus {
    serde_json::from_str(include_str!("../../testdata/testdata.json")).expect("parsing the corpus")
}

#[derive(Deserialize)]
pub struct Corpus {
    pub errors: Vec<ErrorCase>,
    pub standings: Vec<String>,
    pub license_type: Vec<String>,
    pub formats: Vec<String>,
    #[serde(rename = "bogonResponse")]
    pub bogon_response: BogonResponse,
    #[serde(rename = "isBogon")]
    pub is_bogon: Vec<BogonCase>,
    #[serde(rename = "ipv4Mapped")]
    pub ipv4_mapped: Vec<MappedCase>,
    #[serde(rename = "ipv6Spellings")]
    pub ipv6_spellings: Vec<SpellingCase>,
    #[serde(rename = "notAddresses")]
    pub not_addresses: NotAddresses,
    #[serde(rename = "retryAfter")]
    pub retry_after: RetryAfter,
    pub unreadable: Unreadable,
    pub lookup: Vec<LookupCase>,
    pub batch: Vec<BatchCase>,
    pub bogons: Bogons,
    pub visibility: Visibility,
    pub oauth: Oauth,
    pub middleware: Middleware,
    #[serde(rename = "baseUrlLogin")]
    pub base_url_login: BaseUrlLogin,
    #[serde(rename = "crawlerAgents")]
    pub crawler_agents: CrawlerAgents,
    pub vocabulary: Vocabulary,
}

impl Corpus {
    pub fn batch_case(&self, name: &str) -> &BatchCase {
        self.batch
            .iter()
            .find(|c| c.name == name)
            .unwrap_or_else(|| panic!("the corpus has no batch case named {name:?}"))
    }
}

/// A closed vocabulary in an answer is the API's to extend: each case serves an
/// answer carrying a value no published list holds, and the call must hand it
/// back as served. `call` names the call that reads it (`myEntitlement`,
/// `listDatabases`, `listDownloads`, `lookup`) and each `expect` key is a path through the
/// answer's wire names, a number indexing a list.
#[derive(Deserialize)]
pub struct Vocabulary {
    pub why: String,
    pub cases: Vec<VocabularyCase>,
}

#[derive(Deserialize)]
pub struct VocabularyCase {
    pub name: String,
    pub why: String,
    pub call: String,
    /// What a `lookup` case asks about.
    #[serde(default)]
    pub target: Option<String>,
    pub answer: Value,
    pub expect: serde_json::Map<String, Value>,
}

/// The crawler terms an `allow_bots` middleware matches an agent against, and
/// the agents that must and must not match. A key this suite does not know fails
/// to parse.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CrawlerAgents {
    pub terms: Vec<String>,
    pub crawlers: Vec<String>,
    pub others: Vec<String>,
}

/// Text that is no IP address, which `lookup` refuses with nothing sent.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NotAddresses {
    pub why: String,
    pub expect: NotAddressExpect,
    pub texts: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NotAddressExpect {
    pub kind: String,
    pub retryable: bool,
    pub requests: usize,
    #[serde(rename = "messageStarts")]
    pub message_starts: String,
}

/// `Retry-After` values on a 429, and what each comes to.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RetryAfter {
    pub why: String,
    pub status: u16,
    pub body: Value,
    pub cases: Vec<RetryAfterCase>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RetryAfterCase {
    pub value: String,
    pub expect: String,
}

/// Bodies served with a 200 that are no answer, and ones that are.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Unreadable {
    pub why: String,
    pub status: u16,
    pub expect: UnreadableExpect,
    pub controls: Vec<ServedText>,
    pub cases: Vec<ServedText>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UnreadableExpect {
    pub kind: String,
    pub retryable: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServedText {
    pub name: String,
    pub text: String,
}

/// What a bogon is answered with, before its address is filled in.
#[derive(Deserialize)]
pub struct BogonResponse {
    pub why: String,
    pub answer: serde_json::Map<String, Value>,
    /// The flags a bogon carries, every one false.
    #[serde(rename = "flagsFalse")]
    pub flags_false: Vec<String>,
    /// The detail objects a bogon carries, every one empty.
    #[serde(rename = "emptyObjects")]
    pub empty_objects: Vec<String>,
}

/// One IPv6 address and the spellings it arrives in, `carries` being its
/// RFC 5952 text.
#[derive(Deserialize)]
pub struct SpellingCase {
    pub carries: String,
    pub ips: Vec<String>,
    pub why: String,
}

#[derive(Deserialize)]
pub struct BogonCase {
    pub ip: String,
    pub expect: bool,
    pub why: String,
}

#[derive(Deserialize)]
pub struct MappedCase {
    pub ip: String,
    pub carries: String,
    pub expect: bool,
    pub why: String,
}

/// One served answer and what must hold of it once decoded: `call` names the
/// lookup that asks (`lookup`, `lookupAsn`, `lookupDomain`) and `target` what it
/// asks about, an address, an AS number or a domain.
#[derive(Deserialize)]
pub struct LookupCase {
    pub name: String,
    pub why: String,
    pub call: String,
    pub target: Value,
    pub status: u16,
    pub body: Value,
    #[serde(default)]
    pub repeat: Option<u32>,
    pub expect: LookupExpect,
}

/// What must hold of a served answer: an answer read in full carries these
/// members at the top, a capped one's under `result`, which is checked against
/// the answer its error carries. `raises` is what the call fails with, and
/// `httpRequests` how many requests reached the stub across the `repeat` calls.
#[derive(Deserialize)]
pub struct LookupExpect {
    #[serde(flatten)]
    pub members: AnswerMembers,
    #[serde(default)]
    pub raises: Option<Raises>,
    #[serde(default)]
    pub result: Option<AnswerMembers>,
    #[serde(default, rename = "httpRequests")]
    pub http_requests: Option<usize>,
}

/// The members an answer must and must not carry, as the wire spells them.
#[derive(Deserialize)]
pub struct AnswerMembers {
    #[serde(default)]
    pub present: serde_json::Map<String, Value>,
    #[serde(default)]
    pub objects: Vec<String>,
    #[serde(default)]
    pub empty: Vec<String>,
    #[serde(default)]
    pub absent: Vec<String>,
    #[serde(default, rename = "absentIn")]
    pub absent_in: HashMap<String, Vec<String>>,
    #[serde(default, rename = "presentIn")]
    pub present_in: HashMap<String, serde_json::Map<String, Value>>,
}

/// The error a capped answer raises.
#[derive(Deserialize)]
pub struct Raises {
    pub kind: String,
    pub retryable: bool,
    pub status: u16,
    pub message: String,
}

#[derive(Deserialize)]
pub struct BatchCase {
    pub name: String,
    pub input: Vec<String>,
    #[serde(default)]
    pub repeat: Option<u32>,
    /// The entry body the stub serves for a key, in place of the usual answer.
    #[serde(default)]
    pub serve: HashMap<String, Value>,
    pub expect: BatchExpect,
}

#[derive(Deserialize)]
pub struct BatchExpect {
    #[serde(default)]
    pub keys: Vec<String>,
    #[serde(rename = "httpRequests")]
    pub http_requests: Option<usize>,
    #[serde(default, rename = "bogonKeys")]
    pub bogon_keys: Vec<String>,
    #[serde(default, rename = "errorKeys")]
    pub error_keys: Vec<String>,
    #[serde(default, rename = "keyCount")]
    pub key_count: Option<usize>,
    #[serde(default, rename = "errorKinds")]
    pub error_kinds: HashMap<String, String>,
    /// What an entry's error is, and what its `result` carries.
    #[serde(default, rename = "errorRaises")]
    pub error_raises: HashMap<String, Raises>,
    #[serde(default, rename = "errorResults")]
    pub error_results: HashMap<String, AnswerMembers>,
}

#[derive(Deserialize)]
pub struct Bogons {
    pub v4: Vec<String>,
    pub v6: Vec<String>,
}

#[derive(Deserialize)]
pub struct ErrorCase {
    pub name: String,
    pub status: u16,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    pub body: Value,
    pub expect: ErrorExpect,
}

#[derive(Deserialize)]
pub struct ErrorExpect {
    pub kind: String,
    pub retryable: bool,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default, rename = "retryAfterSeconds")]
    pub retry_after_seconds: Option<u64>,
}

/// The contract a listing has to keep: a private family is ABSENT for an
/// organization that does not license it, never present with an `unlicensed`
/// standing. The private IDs are deliberately not in the corpus, since it is
/// committed into public repositories, so what is pinned is the rules a client
/// must follow rather than the data they protect.
#[derive(Deserialize)]
pub struct Visibility {
    pub why: String,
    #[serde(rename = "clientRules")]
    pub client_rules: Vec<String>,
}

/// The `oauth` section. `deferred` holds the authorization code flow's
/// vectors, whose form and retry cases join the main ones' loops.
#[derive(Deserialize)]
pub struct Oauth {
    pub apex: Apex,
    pub endpoints: HashMap<String, OauthEndpoint>,
    #[serde(rename = "noCredential")]
    pub no_credential: NoCredential,
    pub forms: Forms,
    pub responses: OauthResponses,
    pub errors: OauthErrors,
    pub retries: OauthRetries,
    pub poll: Poll,
    pub deferred: Deferred,
    pub register: Register,
}

/// The OAuth host each base URL maps to.
#[derive(Deserialize)]
pub struct Apex {
    pub cases: Vec<ApexCase>,
}

#[derive(Deserialize)]
pub struct ApexCase {
    #[serde(rename = "baseUrl")]
    pub base_url: String,
    pub apex: String,
}

/// `register`'s vectors, which only a runner that ships it reads.
#[derive(Deserialize)]
pub struct Register {
    pub endpoint: OauthEndpoint,
    #[serde(rename = "contentType")]
    pub content_type: String,
    pub bodies: RegisterCases<RegisterBody>,
    pub refusals: RegisterCases<RegisterCase>,
    pub responses: RegisterCases<ResponseCase>,
    pub unreadable: RegisterCases<Served>,
    pub retries: Vec<RegisterRetry>,
    pub errors: Vec<OauthErrorCase>,
}

#[derive(Deserialize)]
pub struct RegisterCases<T> {
    pub cases: Vec<T>,
}

#[derive(Deserialize)]
pub struct RegisterArgs {
    #[serde(rename = "redirectUris")]
    pub redirect_uris: Vec<String>,
    #[serde(default, rename = "clientName")]
    pub client_name: Option<String>,
}

#[derive(Deserialize)]
pub struct RegisterBody {
    pub name: String,
    pub args: RegisterArgs,
    pub body: Value,
}

#[derive(Deserialize)]
pub struct RegisterCase {
    pub name: String,
    pub args: RegisterArgs,
}

#[derive(Deserialize)]
pub struct RegisterRetry {
    pub name: String,
    pub args: RegisterArgs,
    pub responses: Vec<Served>,
    pub expect: OauthExpect,
}

#[derive(Deserialize)]
pub struct Deferred {
    pub pkce: PkceVector,
    #[serde(rename = "authorizationUrl")]
    pub authorization_url: Vec<AuthorizationUrlCase>,
    pub forms: Vec<FormCase>,
    pub retries: Vec<RetryCase>,
}

#[derive(Deserialize)]
pub struct PkceVector {
    pub verifier: String,
    pub challenge: String,
    pub method: String,
    #[serde(rename = "generatedVerifierPattern")]
    pub generated_verifier_pattern: String,
}

#[derive(Deserialize)]
pub struct AuthorizationUrlCase {
    pub name: String,
    #[serde(rename = "baseUrl")]
    pub base_url: String,
    #[serde(rename = "clientId")]
    pub client_id: String,
    #[serde(rename = "redirectUri")]
    pub redirect_uri: String,
    #[serde(rename = "codeChallenge")]
    pub code_challenge: String,
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub resource: Option<String>,
    pub expect: String,
}

#[derive(Deserialize)]
pub struct OauthEndpoint {
    pub method: String,
    pub path: String,
}

#[derive(Deserialize)]
pub struct NoCredential {
    #[serde(rename = "apiKey")]
    pub api_key: String,
    #[serde(rename = "forbiddenHeaders")]
    pub forbidden_headers: Vec<String>,
    #[serde(rename = "forbiddenQuery")]
    pub forbidden_query: Vec<String>,
}

#[derive(Deserialize)]
pub struct Forms {
    #[serde(rename = "contentType")]
    pub content_type: String,
    pub cases: Vec<FormCase>,
}

#[derive(Deserialize)]
pub struct FormCase {
    pub name: String,
    pub operation: String,
    pub endpoint: String,
    pub args: OauthArgs,
    pub fields: HashMap<String, String>,
}

#[derive(Deserialize, Default, Clone)]
pub struct OauthArgs {
    #[serde(default, rename = "clientId")]
    pub client_id: Option<String>,
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub resource: Option<String>,
    #[serde(default, rename = "deviceCode")]
    pub device_code: Option<String>,
    #[serde(default, rename = "refreshToken")]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub token: Option<String>,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default, rename = "codeVerifier")]
    pub code_verifier: Option<String>,
    #[serde(default, rename = "redirectUri")]
    pub redirect_uri: Option<String>,
}

#[derive(Deserialize)]
pub struct OauthResponses {
    pub metadata: Vec<ResponseCase>,
    #[serde(rename = "deviceAuthorization")]
    pub device_authorization: Vec<ResponseCase>,
    pub token: Vec<ResponseCase>,
    pub revoke: Vec<Served>,
}

#[derive(Deserialize)]
pub struct ResponseCase {
    pub name: String,
    #[serde(flatten)]
    pub served: Served,
    pub expect: Members,
}

#[derive(Deserialize)]
pub struct Members {
    pub present: serde_json::Map<String, Value>,
    pub absent: Vec<String>,
}

/// One canned response: `body` is sent as JSON, `rawBody` verbatim.
#[derive(Deserialize, Clone)]
pub struct Served {
    #[serde(default)]
    pub name: String,
    pub status: u16,
    #[serde(default)]
    pub body: Option<Value>,
    #[serde(default, rename = "rawBody")]
    pub raw_body: Option<String>,
}

impl Served {
    pub fn text(&self) -> String {
        match (&self.raw_body, &self.body) {
            (Some(raw), _) => raw.clone(),
            (None, Some(body)) => body.to_string(),
            (None, None) => String::new(),
        }
    }
}

#[derive(Deserialize)]
pub struct OauthErrors {
    pub cases: Vec<OauthErrorCase>,
}

#[derive(Deserialize)]
pub struct OauthErrorCase {
    pub name: String,
    #[serde(flatten)]
    pub served: Served,
    pub expect: OauthExpect,
}

/// What an OAuth failure must look like. A member the corpus leaves out is not
/// asserted; one it sets to null must be absent.
#[derive(Deserialize, Default)]
pub struct OauthExpect {
    #[serde(default, rename = "type", alias = "outcome")]
    pub outcome: String,
    #[serde(default, rename = "errorCode")]
    pub error_code: Option<String>,
    #[serde(default, rename = "errorDescription", deserialize_with = "stated")]
    pub error_description: Option<Option<String>>,
    #[serde(default, deserialize_with = "stated")]
    pub status: Option<Option<u16>>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub retryable: Option<bool>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub requests: Option<usize>,
    #[serde(default)]
    pub waits: Vec<u64>,
    #[serde(default)]
    pub token: Option<serde_json::Map<String, Value>>,
}

#[derive(Deserialize)]
pub struct OauthRetries {
    pub cases: Vec<RetryCase>,
}

#[derive(Deserialize)]
pub struct RetryCase {
    pub name: String,
    pub operation: String,
    pub args: OauthArgs,
    pub responses: Vec<Served>,
    pub expect: OauthExpect,
}

#[derive(Deserialize)]
pub struct Poll {
    pub cases: Vec<PollCase>,
}

#[derive(Deserialize)]
pub struct PollCase {
    pub name: String,
    #[serde(rename = "clientId")]
    pub client_id: String,
    pub device: Value,
    pub responses: Vec<Served>,
    pub expect: OauthExpect,
}

/// Tells a member set to null (`Some(None)`) from one left out (`None`).
fn stated<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

/// The framework middleware's half of the corpus: how a block condition is
/// evaluated, and which conditions must be refused outright.
#[derive(Deserialize)]
pub struct Middleware {
    pub capped: CappedCase,
    #[serde(rename = "quotaSpent")]
    pub quota_spent: QuotaSpentCase,
    pub conditions: Vec<ConditionCase>,
    #[serde(rename = "invalidConditions")]
    pub invalid_conditions: Vec<InvalidConditionCase>,
    #[serde(rename = "bogonWarning")]
    pub bogon_warning: BogonWarningCase,
    #[serde(rename = "failedLookups")]
    pub failed_lookups: FailedLookups,
    #[serde(rename = "noKey")]
    pub no_key: NoKeyCase,
    #[serde(rename = "longAgent")]
    pub long_agent: LongAgentCase,
    #[serde(rename = "forwardedPort")]
    pub forwarded_port: ForwardedPort,
}

/// Addresses a proxy wrote with their port or brackets, and what a middleware
/// looks up for each.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ForwardedPort {
    pub why: String,
    pub condition: Value,
    pub cases: Vec<ForwardedPortCase>,
    pub expect: ForwardedPortExpect,
    pub private: ForwardedPrivate,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ForwardedPortCase {
    pub name: String,
    pub address: String,
    pub asked: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ForwardedPortExpect {
    pub blocked: bool,
    pub requests: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ForwardedPrivate {
    pub address: String,
    pub names: String,
    pub requests: usize,
    pub warnings: usize,
}

/// Base URLs whose password ends the host early, and ones that only look it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BaseUrlLogin {
    pub why: String,
    pub refused: Vec<String>,
    pub accepted: Vec<String>,
}

/// Lookups that fail for each reason, and what a middleware says of each.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FailedLookups {
    pub why: String,
    pub condition: Value,
    pub cases: Vec<FailedLookupCase>,
    pub expect: QuotaSpentOutcomes,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FailedLookupCase {
    pub name: String,
    pub status: u16,
    pub headers: HashMap<String, String>,
    pub body: Value,
    pub log: Option<CappedLog>,
}

#[derive(Deserialize)]
pub struct QuotaSpentOutcomes {
    #[serde(rename = "failOpen")]
    pub fail_open: QuotaSpentOutcome,
    #[serde(rename = "failClosed")]
    pub fail_closed: QuotaSpentOutcome,
}

/// The keys a middleware warns of when it is built with one of them.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NoKeyCase {
    pub why: String,
    pub keys: Vec<Option<String>>,
    pub warnings: usize,
    pub names: String,
}

/// Crawler agents longer than a lookup's URL can carry.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LongAgentCase {
    pub why: String,
    pub ip: String,
    pub condition: Value,
    pub agents: Vec<LongAgent>,
    pub expect: LongAgentExpect,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LongAgent {
    pub prefix: String,
    pub repeat: String,
    pub times: usize,
    #[serde(rename = "sentBytes")]
    pub sent_bytes: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LongAgentExpect {
    pub blocked: bool,
    pub requests: usize,
}

/// Client addresses that are not public, all served to one middleware, and how
/// many warnings come of them; then a zoned one, and what its warning names.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BogonWarningCase {
    pub why: String,
    pub ips: Vec<String>,
    pub warnings: usize,
    pub zoned: ZonedCase,
}

#[derive(Deserialize)]
pub struct ZonedCase {
    pub ip: String,
    pub names: String,
}

/// A lookup answered `cap_reached: true`, which a middleware treats as a failed one.
#[derive(Deserialize)]
pub struct CappedCase {
    pub why: String,
    pub body: Value,
    pub expect: CappedExpect,
}

/// A key past its quota, refused with a `429` that carries no `Retry-After` and
/// no answer, which a middleware treats as it does a capped one.
#[derive(Deserialize)]
pub struct QuotaSpentCase {
    pub why: String,
    pub status: u16,
    pub headers: HashMap<String, String>,
    pub body: Value,
    pub condition: Value,
    pub expect: QuotaSpentExpect,
}

#[derive(Deserialize)]
pub struct QuotaSpentExpect {
    #[serde(rename = "failOpen")]
    pub fail_open: QuotaSpentOutcome,
    #[serde(rename = "failClosed")]
    pub fail_closed: QuotaSpentOutcome,
    pub log: CappedLog,
}

#[derive(Deserialize)]
pub struct QuotaSpentOutcome {
    pub passes: bool,
    #[serde(default)]
    pub attached: Option<bool>,
}

#[derive(Deserialize)]
pub struct CappedExpect {
    pub attached: bool,
    #[serde(rename = "failOpen")]
    pub fail_open: String,
    #[serde(rename = "failClosed")]
    pub fail_closed: String,
    pub log: CappedLog,
}

#[derive(Deserialize)]
pub struct CappedLog {
    pub level: String,
    pub names: String,
    #[serde(rename = "atMostPerSeconds")]
    pub at_most_per_seconds: u64,
}

#[derive(Deserialize)]
pub struct ConditionCase {
    pub name: String,
    pub why: String,
    #[serde(default)]
    pub bogon: Option<String>,
    #[serde(default)]
    pub body: Option<Value>,
    pub condition: Value,
    pub expect: ConditionExpect,
}

#[derive(Deserialize)]
pub struct ConditionExpect {
    pub blocked: bool,
    #[serde(default)]
    pub missing: Vec<String>,
}

#[derive(Deserialize)]
pub struct InvalidConditionCase {
    pub name: String,
    pub why: String,
    pub condition: Value,
}
