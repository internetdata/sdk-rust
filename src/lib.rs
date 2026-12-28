//! The official Rust client library for the [InternetData](https://internetdata.io)
//! API: what every InternetData database says about an IP address, an AS or a
//! domain, and the licensed databases themselves, their metadata and their
//! checksums.
//!
//! Start with a free API key, no card needed: create one in the
//! [console](https://app.internetdata.io) and pass it to [`Client::builder`].
//! A free key answers the basics on its organization's quota. Past the quota,
//! each lookup raises `quota_exceeded` until the quota resets. A paid plan
//! answers more, at the volume you need
//! ([pricing](https://internetdata.io/pricing)). A batch needs a paid plan, and
//! the databases a key carrying the `db.download` scope, reached through
//! [`Client::database`]. The OAuth sign-in, by device flow or by authorization
//! code, is [`Client::oauth`].
//!
//! ```no_run
//! # async fn run() -> Result<(), Box<dyn std::error::Error>> {
//! let client = internetdata::Client::builder()
//!     .api_key(std::env::var("INTERNETDATA_API_KEY")?)
//!     .build()?;
//!
//! let result = client.lookup("146.70.116.130").await?;
//! println!("{}", result.location.country);
//! # Ok(())
//! # }
//! ```
//!
//! # Absent is not false
//!
//! Every member an answer can leave out is an [`Option`], because your key decides
//! which of them the API sends. `None` means "not in this answer", which is a
//! different answer from `Some(false)`. Read the option itself wherever that
//! matters, or `unwrap_or(false)` when all you want to know is whether an
//! address is flagged. That includes the eight flags a paid plan may serve and
//! the basics do not (`is_bot`, `is_carrier`, `is_satellite`, `is_ssh`,
//! `is_smtp`, `is_web`, `is_dns_resolver` and `is_bittorrent`), the network's
//! `asn.type`, and the address's `company` and `abuse`.
//!
//! # A spent quota raises
//!
//! The API answers a spent quota with a `429`, raised as
//! [`ErrorKind::QuotaExceeded`] and never retried. An answer with a true
//! `cap_reached` (none does today) raises [`Error::Capped`], whose kind is also
//! [`ErrorKind::QuotaExceeded`], with the answer as `result`, so an integration
//! never runs on without the fields it was built on:
//!
//! ```no_run
//! # async fn run(client: internetdata::Client) {
//! match client.lookup("146.70.116.130").await {
//!     Ok(result) => println!("{}", result.location.country),
//!     Err(err) => match err.capped().and_then(|capped| capped.lookup()) {
//!         Some(result) => println!("{} (capped)", result.location.country),
//!         None => println!("{} {}", err.kind(), err.retryable()),
//!     },
//! }
//! # }
//! ```
//!
//! # Async only
//!
//! Everything here is `async` on tokio, and there is no blocking facade.
//! `reqwest::blocking` builds its own runtime and PANICS when constructed inside
//! one, so a facade would fail for exactly the callers most likely to reach for
//! it. A caller with no runtime writes the lines that make the cost
//! visible:
//!
//! ```no_run
//! # fn run() -> Result<(), Box<dyn std::error::Error>> {
//! let runtime = tokio::runtime::Runtime::new()?;
//! let client = internetdata::Client::builder()
//!     .api_key(std::env::var("INTERNETDATA_API_KEY")?)
//!     .build()?;
//! let result = runtime.block_on(client.lookup("146.70.116.130"))?;
//! # let _ = result;
//! # Ok(())
//! # }
//! ```

mod bogon;
mod bogons;
mod client;
mod database;
mod dates;
mod entitlement;
mod enums;
mod error;
mod flight;
mod generated;
mod lookup;
pub mod middleware;
mod oauth;
mod objects;
mod present;
mod transport;

// The unit tests reuse the integration suite's stub, loaded once for them all,
// which names this crate from outside.
#[cfg(test)]
extern crate self as internetdata;
#[cfg(test)]
#[path = "../tests/support/mod.rs"]
mod support;

pub use bogon::is_bogon;
pub use client::{BatchOptions, Client, ClientBuilder, DEFAULT_BASE_URL, LookupOptions};
pub use database::{DatabaseApi, DownloadOptions};
pub use entitlement::{Entitlement, EntitlementApikey, EntitlementPlan, EntitlementUsage};
pub use error::{CappedAnswer, Error, ErrorKind};
pub use lookup::Lookup;
pub use oauth::{
    AuthorizationUrlOptions, ClientRegistration, DeviceAuthorization, DeviceAuthorizationOptions,
    OauthApi, OauthError, OauthErrorResponse, OauthMetadata, OauthOptions, Pkce, RegisterOptions,
    TokenResponse,
};

use generated::models;

// The wire types, re-exported from the generated models so a consumer never
// names the module path.
pub use models::database::LicenseType;
pub use models::download::Outcome;
pub use models::ispproxy_detail::Confidence as IspproxyConfidence;
pub use models::proxy_detail::Match as ProxyMatch;
pub use models::user_agent_verdict::Verdict;
pub use models::{
    AbuseContact, Asn, BitTorrentDetail, BotDetail, CarrierDetail, ClassDetail, Company,
    DnsResolverDetail, HostedDomains, IspproxyDetail, Location, LookupResponse, PlaceDetail,
    ProxyDetail, PubproxyDetail, ReverseIp, Rwhois, SatelliteDetail, SmtpDetail, SshDetail,
    UserAgentVerdict, WebDetail, Whois,
};
pub use models::{AsnHostedDomains, AsnLookupResponse, AsnPrefix, ReverseAsn};
pub use models::{
    Checksums, ChecksumsResponse, Database, DatabaseMetadata, DatabaseMetadataColumn,
    DatabaseVersion, Download,
};
pub use models::{
    CohostedDomains, DisposableDetail, DnsAddressRecord, DnsCnameRecord, DnsMxRecord, DnsNsRecord,
    DomainBacklinks, DomainCompany, DomainDns, DomainHost, DomainIpRange, DomainIpRanges,
    DomainIpRangesDomain, DomainLookupResponse, DomainRedirects, DomainReverseIp, DomainReverseMx,
    DomainReverseNs, DomainWeb, DomainWebLinks,
};
pub use models::{DatabaseFormat, Standing};
