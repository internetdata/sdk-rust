# [<img src="https://s3.internetdata.io/internetdata-public/brand/mark.svg" alt="InternetData" height="28"/>](https://internetdata.io/?utm_source=readme&utm_medium=referral&utm_campaign=sdk-rust) InternetData Rust Client Library

[![crates.io](https://img.shields.io/crates/v/internetdata.svg)](https://crates.io/crates/internetdata)
[![docs.rs](https://img.shields.io/docsrs/internetdata)](https://docs.rs/internetdata)
[![license](https://img.shields.io/crates/l/internetdata.svg)](LICENSE)

The official Rust client library for the [InternetData](https://internetdata.io/?utm_source=readme&utm_medium=referral&utm_campaign=sdk-rust) API.

It tells you what every InternetData database says about an IP address, an AS or a domain, and downloads the licensed databases themselves.

## Getting Started

```bash
cargo add internetdata
```

Requires Rust 1.85 or newer. Everything is `async` and runs on tokio.

## Usage

**Start with a free API key**, no card needed: create one in the [console](https://app.internetdata.io/?utm_source=readme&utm_medium=referral&utm_campaign=sdk-rust) and pass it in. A free key answers the basics on its organization's quota: the Tor, relay and anycast flags, the hostname, `location` to the country and `asn` without its `type`, an AS's registry row, and a domain's registration and record-type flags. Past the quota, each lookup raises `quota_exceeded` until the quota resets ([Errors](#errors)). A paid plan answers more, the company and its abuse contact, the VPN and proxy flags, the city, WHOIS, the services and a domain's records among them, at the volume you need ([pricing](https://internetdata.io/pricing?utm_source=readme&utm_medium=referral&utm_campaign=sdk-rust)).

```rust
use internetdata::Client;

let client = Client::builder()
    .api_key(std::env::var("INTERNETDATA_API_KEY")?)
    .build()?;

let result = client.lookup("146.70.116.130").await?;
println!("{}", result.location.country);    // AT
println!("{}", result.asn.name);            // M247 Europe SRL
println!("{}", result.is_tor);              // false
println!("{}", result.is_anycast);          // false
```

### A paid plan's fields

A paid plan answers more: `is_vpn`, `is_hosting`, `is_cdn`, the five proxy flags, `is_bot`, `is_place` and the carrier, satellite and service flags (`is_carrier`, `is_satellite`, `is_ssh`, `is_smtp`, `is_web`, `is_dns_resolver`, `is_bittorrent`) as well, the detail behind each flag, the city-level location, the network's `type` in `asn`, `whois` and `rwhois`, and `user_agent` when you send one ([below](#is-that-crawler-real)), each on a plan that includes it. A free key's answer leaves each of them out:

```rust
let result = client.lookup("146.70.116.130").await?;
println!("{:?}", result.is_vpn);            // Some(true), on a paid plan
println!("{:?}", result.location.city);     // Some("Vienna"), on a paid plan

if let Some(vpn) = result.vpn.as_deref() {
    println!("{:?}", vpn.provider);         // Some("mullvad"), on a paid plan
}
if let Some(bot) = result.bot.as_deref() {
    println!("{:?}", bot.agents);           // Some(["Googlebot"]) for a crawler's address, on a paid plan that includes it
}
```

On a paid plan that includes them, `resproxy` and `mobproxy` say how the address matched in `match`, written `r#match` since `match` is a Rust keyword: `address` (this address itself) or `block` (another address in its IPv6 /64).

`is_ispproxy` and `ispproxy` are on a paid plan that includes them too: an ISP proxy, a proxy server in a datacenter on address space an internet service provider registers or announces, so you can treat it apart from a datacenter proxy. `ispproxy` names the `provider` and the days it was first and last seen, and says how sure we are in `confidence`.

`is_place` is on a paid plan, and `place` on a paid plan that includes it: the address's range serves a place, such as an airport, a hotel or a campus. `place` names its `category`, `name`, `brand`, `city`, `region`, `country`, `iata` and `confidence`, and gives a point in `latitude` and `longitude`, as exact as `coord_precision` says (`place`, `address`, `postal_code` or `city`). Each of the two is an `Option<f64>`, `None` for a place that moves or where your plan does not include it.

Every setting has a default, and `Client::builder()` is where you change one:

```rust
let client = Client::builder().api_key(key).concurrency(32).retries(4).build()?;
```

Each attempt at a request gives up after 30 seconds, and `timeout` changes that. A database download isn't bound by it, since a large one runs for minutes:

```rust
use std::time::Duration;

let client = Client::builder().api_key(key).timeout(Duration::from_secs(5)).build()?;
```

### Is that crawler real?

Pass the `User-Agent` header of the request you are deciding on, and on a paid plan that includes it the answer carries `user_agent`: the agent it names and whether this address bears it out. A real Googlebot's address reads `verified`, and a scraper posing as Googlebot `spoofed`:

```rust
use internetdata::{BatchOptions, LookupOptions, Verdict};

let result = client
    .lookup_with("66.249.66.1", LookupOptions::new().user_agent(user_agent))
    .await?;
if let Some(ua) = result.user_agent.as_deref() {
    println!("{} {}", ua.agent, ua.verdict);     // Googlebot verified
    let real_crawler = ua.verdict == Verdict::Verified;
}
```

The verdict is `verified`, `spoofed`, `unverifiable` (a bot nothing can confirm) or `not_bot` (a browser, an app or a script). An answer is cached on the address and the agent together, so the same address with another agent is a request of its own. An empty agent is none, a long one is sent whole, the basics never answer a verdict, and a private or reserved address is answered locally without one. `my_ip_with` takes one too, and a batch takes each address's agent keyed by the address as you list it:

```rust
let results = client
    .lookup_batch(
        ["66.249.66.1", "8.8.8.8"],
        BatchOptions::new().user_agents([("66.249.66.1", user_agent)]),
    )
    .await;
```

### Your own address

```rust
let result = client.my_ip().await?;
println!("{}", result.ip);   // the address we saw this call come from
```

Same answer `lookup` would give for that address, and it counts against your organization's quota the same way. It is deliberately not cached: which address you are is the whole question, and a machine that moves between networks would otherwise be told where it used to be.

### Your plan and usage

```rust
let acct = client.my_entitlement().await?;
println!("{}", acct.plan.key);            // free
println!("{}", acct.plan.name);           // Free, the name to show
println!("{}", acct.usage.requests);      // 42
println!("{}", acct.usage.window_end);    // when the quota resets
```

Usage counts against your organization's quota, from `window_start` to `window_end`: the same number a lookup is gated on. `hard_limit` is where answers stop (on the free plan, the quota); `None` means never, the normal state of a paid plan with no overage cap, which is not the same as zero.

`my_ip_with` and `my_entitlement_with` take this call's own retry budget and timeout, the same as `lookup_with`.

### Batch lookup

Look up many addresses at once. Bogons and cached answers are handled locally, and everything else goes to the batch endpoint in chunks of up to 1000 addresses and 512 KB, in parallel. The batch endpoint needs a paid plan:

```rust
use internetdata::BatchOptions;

let results = client
    .lookup_batch(["146.70.116.130", "8.8.8.8", "1.1.1.1"], BatchOptions::new())
    .await;

for (ip, result) in &results {
    match result {
        Ok(result) => println!("{ip}: {}", result.location.country),
        Err(err) => eprintln!("{ip}: {err}"),
    }
}
```

Results are keyed by address and in the order you first listed each one, so duplicates in your list collapse into a single entry and one address failing never loses the rest: it carries its error as its value, with the status the API would have given that address on its own.

You can pass any number of addresses. How many chunks are in flight at once, how many times a failed chunk is retried, and how long each attempt may take are configurable per call:

```rust
let results = client
    .lookup_batch(
        many_ips,
        BatchOptions::new().concurrency(4).retries(4).timeout(Duration::from_secs(10)),
    )
    .await;
```

### AS and domain lookups

```rust
let asn = client.lookup_asn(9009).await?;
println!("{} {}", asn.name, asn.registry);   // M247 Europe SRL ripe

let domain = client.lookup_domain("example.com").await?;
println!("{}", domain.is_registered);        // true
```

`lookup` takes an address alone and refuses an AS or a domain before sending it. Neither of these is cached or batched, and `lookup_asn_with` and `lookup_domain_with` take the call's own retry budget and timeout, and refuse a user agent.

### Caching

Address lookups are cached by default, so repeat lookups of the same address are free:

```rust
let client = Client::builder().api_key(key).build()?;

let result = client.lookup("146.70.116.130").await?;
println!("{}", result.location.country);    // AT, API request

let result2 = client.lookup("146.70.116.130").await?;
println!("{}", result2.location.country);   // AT, no API request, result was cached
```

You can change the default cache variables (max size, TTL, etc) on initialization, or even disable it:

```rust
use std::time::Duration;

let client = Client::builder().api_key(key.clone()).cache(50_000, Duration::from_secs(6 * 60 * 60)).build()?;
let client_no_cache = Client::builder().api_key(key).no_cache().build()?;
```

### Private and reserved addresses

Private, loopback, link-local, documentation and multicast addresses (and their IPv6 equivalents, including the 6to4 and Teredo ranges) aren't on the public internet, so there's nothing to look up. The library answers them locally, so they cost no request and no quota:

```rust
let result = client.lookup("192.168.1.1").await?;
result.is_bogon;   // true, this answer was computed rather than served
result.is_tor;     // false
```

Because the answer is computed rather than served, it always carries every field, whatever plan you are on. Do not read your plan's shape off a private address.

The check is available on the client, which is handy when your inputs are addresses anyway:

```rust
client.is_bogon("10.0.0.1");   // true
client.is_bogon("8.8.8.8");    // false
```

It is also callable on its own, if you want it without a client:

```rust
internetdata::is_bogon("10.0.0.1");   // true
```

### Errors

Failures return an `internetdata::Error` carrying a `kind()` and a `retryable()` flag:

```rust
use internetdata::ErrorKind;

match client.lookup("146.70.116.130").await {
    Ok(result) => println!("{}", result.location.country),
    Err(err) => match err.capped().and_then(|capped| capped.lookup()) {
        // An answer that carries a true `cap_reached`, raised with the answer attached.
        Some(result) => println!("{} (capped)", result.location.country),
        None => println!("{} {}", err.kind(), err.retryable()),
    },
}
```

`kind()` is one of `BadRequest`, `Unauthorized`, `Forbidden`, `RateLimited`, `QuotaExceeded`, `ServerError`, `Network` or `Io`, the last of which is a database transfer that could not be written or that ended early. `message()` carries the API's own reason, such as `invalid API key` from a lookup or `NOT_LICENSED` from a database call.

A spent quota is a `429` without `Retry-After`: the organization's quota is spent (or a paid key's overage cap is reached), and an address using no key has its own quota too. It lasts until the quota resets, so it is `QuotaExceeded` and never retried. A batch holds it as the value of each address in the request it stopped, and the rest of the batch is answered.

An answer that carries a true `cap_reached` (none does today) fails the call as `Error::Capped`, so an integration never runs on without the fields it was built on: `kind()` is `QuotaExceeded`, `status()` is 200 and `retryable()` is false. `capped()` returns the answer as the call's own type, `lookup()` for an address (`lookup`, `my_ip` and each entry of a batch), `asn()` for `lookup_asn` and `domain()` for `lookup_domain`. No setting turns it off. A batch holds it as that address's value. A private address never raises it, and a capped answer is cached for a minute at most, raising each time.

Note that `RateLimited` and `QuotaExceeded` both arrive as HTTP 429 and are not the same thing. A rate limit carries `Retry-After`, and retrying after it works; a spent quota is a 429 without it, which is `QuotaExceeded`. The library retries rate limits for you, but never `QuotaExceeded`.

### Database downloads

The databases need an API key carrying the `db.download` scope. They hang off `client.database()`, which is where the sibling VPNDetection crate keeps the same seven calls:

```rust
for database in client.database().list().await? {
    println!("{} ({}): {}", database.name, database.standing, database.summary);
}
```

### The catalog

`list()` answers database FAMILIES. A license covers the family, while a download names one of its versions, so the ID you pass to `download`, `checksums` and `metadata` comes from `versions`:

```rust
for database in client.database().list().await? {
    println!("{} is {}", database.base, database.standing);   // "bogon_ip is licensed"

    for version in &database.versions {
        println!("  {} built in {:?}", version.id, version.formats);
    }
}
```

`standing` is `Licensed` for a live grant, `Expired` for one whose term has ended, and `Unlicensed` for a database published but never bought, so you can see what else exists without asking us. `license_type` says what your license lets you do with the data, and is `None` when there is no license.

`Standing`, `LicenseType`, `DatabaseFormat`, a download's `Outcome`, a proxy's `ProxyMatch` and an ISP proxy's `IspproxyConfidence` are `#[non_exhaustive]`: a value we add after your release comes back as `Other`, carrying it as we sent it, rather than failing the call, so give a `match` on one a `_` arm. `as_str()` and `{}` print the value as the API spells it.

### What is inside a database

`metadata` carries the column schema, a few real rows, the row count and the size of each artifact, without downloading anything. Poll it to decide whether today's build is worth fetching, and read `size` to know what a transfer will cost before you start it:

```rust
let meta = client.database().metadata("bogon_ip_v1").await?;

println!("{} rows, built {}", meta.entries, meta.updated);   // 1234 rows, built 2026-09-04
println!("{:?} bytes", meta.size.get("csvgz"));              // Some(760)

for column in &meta.schema["csvgz"] {
    println!("{}: {}", column.name, column.r#type);
}
```

### Downloading

```rust
use internetdata::DatabaseFormat;

let written = client.database().download("bogon_ip_v1", DatabaseFormat::Csvgz, "./bogon_ip.csv.gz").await?;
```

`download` streams to disk through a neighboring `.part` file, so nothing bigger than a chunk is ever held in memory and a transfer that dies half way neither leaves a truncated file nor replaces the copy already on disk.

```rust
let raw = client.database().download_bytes("bogon_asn_v1", DatabaseFormat::Csvgz).await?;
```

`download_bytes` holds the whole file in memory. The catalog spans seven orders of magnitude, from a few hundred bytes to several gigabytes, so check `metadata` first for anything you have not measured.

```rust
let url = client.database().download_url("bogon_ip_v1", DatabaseFormat::Csvgz).await?;
```

`download_url` hands back the time-limited link the API redirects to, so you can run the transfer yourself with whatever tool you like. It authorizes itself and carries none of your credentials, so it is safe to pass on. The link only has to be valid when a transfer starts, so one already running isn't cut off when it lapses.

Each of the three downloads the build that is live unless you name one. A `database.updated` webhook names the build it announces and carries its `sha256`, so a receiver that downloads after the next publish asks for that build, through the `_with` form of the call, to get the file the hash is of:

```rust
use internetdata::DownloadOptions;

let options = DownloadOptions::new().build(build_from_the_webhook);
let written = client.database().download_with("vpn_ip_v1", DatabaseFormat::Mmdb, "./vpn_ip_v1.mmdb", &options).await?;
```

A build is kept 7 days. Past that the call fails as a `BadRequest` with the message `BUILD_GONE`, and downloading without one fetches the live build.

Not every database is built in every format, which is why `versions` lists the ones it has. Asking for another is a `BadRequest`, not a gap.

### Verifying a download

```rust
let sums = client.database().checksums("bogon_ip_v1", DatabaseFormat::Csvgz).await?;
println!("{}", sums.sha256);
```

### Download history

`downloads` lists your organization's recent attempts, newest first, refusals included. A denial is what answers "it stopped working", and its absence answers nothing:

```rust
for attempt in client.database().downloads(Some(20)).await? {
    println!("{} {} {:?} {}", attempt.created, attempt.dataset_id, attempt.outcome, attempt.http_status.unwrap_or(0));
}
```

Pass `None` for the API's own default of 50. Anything above 200 is clamped.

### Sign in with OAuth (device flow)

A program running on the person's own machine can let them sign in with a browser and pick one of their API keys, instead of asking them to paste it:

```rust
use internetdata::{Client, DeviceAuthorizationOptions};

let client = Client::new()?;
let scope = DeviceAuthorizationOptions::new().scope("account.read apikeys.read apikeys.reveal");
let device = client.oauth().device_authorization_with("your-client-id", scope).await?;
println!("Open {} and enter {}", device.verification_uri, device.user_code);

let token = client.oauth().poll_device_token("your-client-id", &device).await?;
let Some(apikey) = token.apikey else {
    return Err("no API key came back: none was picked, or it cannot be shown again".into());
};
let keyed = Client::builder().api_key(apikey).build()?;
```

A denied sign-in fails with `OauthError::AccessDenied` and a code that ran out with `OauthError::ExpiredToken`. `client.oauth().revoke("your-client-id", &refresh_token)` signs the machine out again. Only a client we registered, such as our CLI, can use the device flow: an app of your own signs people in with the authorization code flow below.

### Sign in with OAuth (authorization code)

An app that can take a browser redirect signs the person in there instead, with a PKCE pair made for that one sign-in:

```rust
use internetdata::{AuthorizationUrlOptions, Client};

let client = Client::new()?;
let redirect_uri = "http://127.0.0.1:8765/callback";
let pkce = client.oauth().create_pkce()?;

let opts = AuthorizationUrlOptions::new().scope("apikeys.use").state("your-state");
let url =
    client.oauth().authorization_url_with("your-client-id", redirect_uri, &pkce.challenge, opts)?;
// Open url in the browser. Its redirect to redirect_uri carries code and state.
let token = client
    .oauth()
    .exchange_authorization_code("your-client-id", &code, &pkce.verifier, redirect_uri)
    .await?;
```

Check that `state` came back as you sent it before you exchange `code`, which works once. The client ID can also be the https URL of a client metadata document your app serves, and such an app is never handed a key, so `token.apikey` stays `None`.

### Register a client

An app with no client ID, and no client metadata document to use as one, registers itself, then signs in with the `client_id` it gets back as the client ID for `authorization_url` and `exchange_authorization_code`:

```rust
let client = Client::new()?;
let opts = RegisterOptions::new().client_name("Your App");
let registration =
    client.oauth().register_with(&["http://127.0.0.1:8765/callback"], opts).await?;
```

Each redirect URI must be https on a public host name, or http on a loopback address, which then matches any port. Nothing is kept until a person approves the client, so an app with no client ID saved can register again.

### TLS backends

Every request goes over `rustls`, so the crate builds with no system libraries at all. The `native-tls` feature does not link the platform's TLS today: it turns on `reqwest`'s own default backend, which since `reqwest` 0.13 is `rustls` as well. It is there to match a `reqwest` you already depend on with its default features:

```toml
internetdata = { version = "4", default-features = false, features = ["native-tls"] }
```

### Calling from synchronous code

There is no blocking facade, on purpose: `reqwest::blocking` builds its own runtime and panics when constructed inside one, so a facade would fail for exactly the callers most likely to reach for it. If you have no runtime, make the cost visible instead:

```rust
let runtime = tokio::runtime::Runtime::new()?;
let client = Client::builder().api_key(key).build()?;
let result = runtime.block_on(client.lookup("146.70.116.130"))?;
```

### Absent is not false

The basics leave out `is_vpn`, `is_hosting`, `is_cdn`, the five proxy flags, `is_bot`, `is_place` and the carrier, satellite and service flags, the detail behind every flag but Tor's and relay's, `company`, `abuse`, `user_agent`, and the paid members of the shared objects, `location.city` and `asn.type` among them. Every member an answer can leave out is an `Option`, because your key decides which of them the API sends: the eight flags `is_bot`, `is_carrier`, `is_satellite`, `is_ssh`, `is_smtp`, `is_web`, `is_dns_resolver` and `is_bittorrent`, `asn.type`, `company` and `abuse` included. `None` means "not in this answer", which is not the same answer as `Some(false)`, which means "checked, and no". A member the answer does serve is read as served. A `null` anywhere in a lookup's answer but a `place`'s two coordinates fails the call, and so does a `company` or `abuse` missing its own `name` and `domain`, or `email`.

```rust
result.is_hosting.unwrap_or(false);   // when you only want the flag
result.is_hosting.is_none();          // in the basics: not served
result.is_bot.is_none();              // in the basics: not served, nor are the flags beside it
result.bot.is_none();                 // in the basics: not served
result.asn.r#type.is_none();          // in the basics: not served
result.company.is_none();             // in the basics: no company
result.abuse.is_none();               // in the basics: no abuse contact
```

## Other Libraries

There are official InternetData client libraries available for many languages including PHP, Python, Go, Java, and Ruby. See our GitHub at https://github.com/internetdata for more.

## About InternetData

Geolocation, anonymity, ownership, network, service and domain data for any IP address, AS or domain, by API or as databases you download.

[<picture><source media="(prefers-color-scheme: dark)" srcset="https://s3.internetdata.io/internetdata-public/brand/logo-dark.svg"><img src="https://s3.internetdata.io/internetdata-public/brand/logo.svg" alt="InternetData" height="40"/></picture>](https://internetdata.io/?utm_source=readme&utm_medium=referral&utm_campaign=sdk-rust)

## License

This project is licensed under the [MIT License](LICENSE).
