# Changelog

What each release changed for you, newest first. Each line is a commit's summary, linked to its full description and diff. Releases before 2.2.2 are described by their release commits.

## 4.9.3 - 2027-01-01

### Fixes

- Reject an empty list of block conditions when building middleware ([`b112159`](https://github.com/internetdata/sdk-rust/commit/b1121596824a8b54e1a115273fe4f88bcb3eea51)). If you used `block_condition(vec![])` to look up visitors without blocking them, omit `block_condition`.
- Recognize eight more crawler signatures in middleware ([`f391ee5`](https://github.com/internetdata/sdk-rust/commit/f391ee5ca1d78fcb0acdd854946ffa3d60f2dc93))

## 4.9.2 - 2026-12-30

### Fixes

- Take the published spec of 2026-12-29: new words for a low ISP proxy confidence ([`db24bb5`](https://github.com/internetdata/sdk-rust/commit/db24bb5ddb51274f1eb9890710cf88bae8cee6cf))
- Middleware: recognize more crawlers ([`0691a5e`](https://github.com/internetdata/sdk-rust/commit/0691a5ead5a22587d250656ec801052e65bc2193))
- Refuse an array where an object belongs in an answer ([`827235e`](https://github.com/internetdata/sdk-rust/commit/827235eef455bbff4ef1368a80fe6a6d53e6c4aa))

## 4.9.1 - 2026-12-29

### Fixes

- Middleware: recognize three more crawlers ([`2c9f6cf`](https://github.com/internetdata/sdk-rust/commit/2c9f6cfe70253ec77bbe0a11cc025e443829d66a))
- Middleware: read an address a proxy wrote with its port ([`5af1deb`](https://github.com/internetdata/sdk-rust/commit/5af1deb17e7492ab6025499c035e0a2d7ae79ed9))
- Refuse a base URL whose password holds a raw /, ? or # ([`bc188b0`](https://github.com/internetdata/sdk-rust/commit/bc188b026bc196433b279bcf23d3b416f48361e2))
- Refuse every bare @ past the base URL's host, in a path too ([`20103dd`](https://github.com/internetdata/sdk-rust/commit/20103dd640a9e09069d09a3ad2582d7c00779a58))

## 4.9.0 - 2026-12-28

### Features

- Read how a residential or mobile proxy matched: address or block ([`3cfe431`](https://github.com/internetdata/sdk-rust/commit/3cfe431b2a2f90ac0df6855af1c0fa77b5be71e2))

### Fixes

- Keep over-long batch lines from failing the addresses sent with them ([`4ba3a10`](https://github.com/internetdata/sdk-rust/commit/4ba3a1097bc4973d005ad26ba90bf2825110f10f))
- Send the API key, not a login in the base URL, when both are set ([`7ebb107`](https://github.com/internetdata/sdk-rust/commit/7ebb1075d4a662df2ef11abf147d2295753071b7))
- Call a page on the download link an outage, whatever login the base URL holds ([`ed37013`](https://github.com/internetdata/sdk-rust/commit/ed3701373adc697604e19ff7df0ef65528441761))
- Never hand back a download link that is no whole http(s) URL ([`432a9c6`](https://github.com/internetdata/sdk-rust/commit/432a9c6254078a28015c31dadd488b1f6eea5e49))
- Middleware: recognize five more crawlers ([`a036bb3`](https://github.com/internetdata/sdk-rust/commit/a036bb32a218befa1a41dff651bec024ba0f9942))

## 4.8.1 - 2026-12-27

### Fixes

- Middleware: read four more crawlers' names ([`fe37528`](https://github.com/internetdata/sdk-rust/commit/fe375282eca57fc0f98e8f60925107977393531b))
- Middleware: ignore an any-of entry that names nothing ([`641b77b`](https://github.com/internetdata/sdk-rust/commit/641b77b3a5fc8000b63e46715841d7fe3caed8fa))
- Send a base URL's login in place of the API key, not beside it ([`4e7fa2d`](https://github.com/internetdata/sdk-rust/commit/4e7fa2d1c92b6539cbba3ddc7bb7df08eef4597a))
- Keep a base URL's login off the OAuth host when it is another one ([`9e576d0`](https://github.com/internetdata/sdk-rust/commit/9e576d06eb094e6c12713497104d515ac8ed4149))

## 4.8.0 - 2026-12-26

### Features

- Take API spec 2026.12.25: a place's region, and how exact its point is ([`70f99c4`](https://github.com/internetdata/sdk-rust/commit/70f99c43e44e9714f6abfc387a2a50e3326d72fb))

### Fixes

- Middleware: recognize 8 more crawlers ([`36c3c3f`](https://github.com/internetdata/sdk-rust/commit/36c3c3f0ee6672d5b0a743e8cc24f67dc1949ba7))
- Middleware: say when a lookup's 404 means the base URL is wrong ([`09644f8`](https://github.com/internetdata/sdk-rust/commit/09644f8b77c7dc458a1315ee2a7bce092ff9622e))
- Refuse text that is no IP address without repeating it ([`635a0ff`](https://github.com/internetdata/sdk-rust/commit/635a0ff19d4ce014bfcc02aeb1fe8a9cda608f86))
- Refuse a null in any member of an answer the API never sends as null ([`39ab7d8`](https://github.com/internetdata/sdk-rust/commit/39ab7d8e3537a6fdc3eda157d29ea37fa9da744c))
- Keep a login written into the base URL out of what the client prints ([`60c72db`](https://github.com/internetdata/sdk-rust/commit/60c72db0c29ced675d8be5d313aa13947e91575f))
- Keep a batch entry's error from repeating the address it was asked about ([`ea2a665`](https://github.com/internetdata/sdk-rust/commit/ea2a6658741349cf22e6267c82337be2a78182f6))

## 4.7.1 - 2026-12-24

### Fixes

- Keep the API key, tokens and device code out of printed values ([`36a92aa`](https://github.com/internetdata/sdk-rust/commit/36a92aa89562517d2537a1ed4a618b611f7e4f38))
- Keep a printed client from listing the addresses it looked up ([`42ae2b7`](https://github.com/internetdata/sdk-rust/commit/42ae2b777d9d76b9670ddc065b2b05c902818ba7))

## 4.7.0 - 2026-12-24

### Features

- Middleware: a refused API key and a failed lookup are logged, and a missing key is said ([`a12d14c`](https://github.com/internetdata/sdk-rust/commit/a12d14cc0556404bc95b2b4195fa7a47c466072d))

### Fixes

- Middleware: allow_bots sends at most the 1024 bytes of an agent the API reads ([`24caa8d`](https://github.com/internetdata/sdk-rust/commit/24caa8dd77b5079d8e14c9da66c80cf127fa245c))
- A build with no TLS feature says so when an https request fails ([`28bb969`](https://github.com/internetdata/sdk-rust/commit/28bb969d6ddf57a43f2586cce83a98687b9097c8))
- Downloads: an empty Location on the redirect is a retried server error, never a link ([`d0ad795`](https://github.com/internetdata/sdk-rust/commit/d0ad7950a3a67b2034b1a98e5f7364789ab9d774))
- OAuth: a device poll sends nothing after a wait that ran to the code's expiry ([`51d8ee4`](https://github.com/internetdata/sdk-rust/commit/51d8ee4f86c4a3763daf26010c76314382932701))
- Middleware: a refused block condition names the crate once ([`3ea1558`](https://github.com/internetdata/sdk-rust/commit/3ea15589000a6dd32fc3a34fbd49d1a494bef2f1))
- Middleware: the warning of a client address that is not public points at ip_selector ([`e715d3b`](https://github.com/internetdata/sdk-rust/commit/e715d3bbed7a60231d499563dbfa2d6c63085354))
- Require moka 0.12.16, past a double free in crossbeam-channel ([`7745f72`](https://github.com/internetdata/sdk-rust/commit/7745f725960de888581b8d3e0fe78bf67d451689))
- Require url 2.5.9 and bytes 1.11.1, past their advisories ([`babf5ad`](https://github.com/internetdata/sdk-rust/commit/babf5ad46894c7c6bd599e92b7eb9f180397d81b))
- Require rustls 0.23.46 and rustls-webpki 0.103.16, past their advisories ([`bd796fd`](https://github.com/internetdata/sdk-rust/commit/bd796fde954625d89d32489783d542c288eb6045))
- Middleware: allow_bots sends the User-Agent of 8 more named crawlers ([`9d6dd2e`](https://github.com/internetdata/sdk-rust/commit/9d6dd2ea4e35ba2c9e0be4c6e86ce95ea62feefe))

## 4.6.2 - 2026-12-23

### Fixes

- Spec 2026.12.22.2: a spent quota, and is_tor as any Tor node ([`26ee4b2`](https://github.com/internetdata/sdk-rust/commit/26ee4b292f79fe4ddb55d7f94adba90489e2c0b9))
- Middleware: refuse a bound written as a nested condition ([`b8357dd`](https://github.com/internetdata/sdk-rust/commit/b8357dde6cd25646463bcd081f5cc49735dfd2fa))
- Middleware: remember a crawler's agent for a public address only ([`56795ec`](https://github.com/internetdata/sdk-rust/commit/56795ecd13f81ffd57195f4938ee5d063f432231))
- Middleware: warn of a non-public client address once, whatever the address ([`8397985`](https://github.com/internetdata/sdk-rust/commit/839798538558ec5da00f68d07a013f3cdf34ab8f))
- Cache: one entry for every spelling of an IPv6 address ([`8b4080e`](https://github.com/internetdata/sdk-rust/commit/8b4080efdf3422f57526e8eb3b8ac456d5a0d1bc))
- Answer a zoned bogon such as fe80::1%eth0 locally ([`869bffc`](https://github.com/internetdata/sdk-rust/commit/869bffca0169ec728b641822ab75343b9f4c1d94))
- Middleware: allow_bots sends the User-Agent of 14 more named crawlers ([`fbcdf26`](https://github.com/internetdata/sdk-rust/commit/fbcdf261bbc2ba59b28e37c3de19e786d4726654))
- Spec 2026.12.22: the 429 for keyless lookups, and how sure a confidence is ([`8a45dfd`](https://github.com/internetdata/sdk-rust/commit/8a45dfd0f6eedc071f2ebdae813b697c751599f2))
- Middleware: allow_bots sends the User-Agent of Klaviyo's crawler ([`9caf2e3`](https://github.com/internetdata/sdk-rust/commit/9caf2e38f8e07a69f2fc6304bcdae4ea71ce9cc0))

## 4.6.1 - 2026-12-21

### Fixes

- Middleware: a NaN bound is refused when it is built ([`b8659b3`](https://github.com/internetdata/sdk-rust/commit/b8659b3ebba8086dac92fd64753ef37b1858f9c2))
- Test corpus: six more crawler terms ([`9cd3d67`](https://github.com/internetdata/sdk-rust/commit/9cd3d67c84cb262b2be4edbb3506146e92ea4a34))
- Middleware: allow_bots sends the User-Agent of 6 more named crawlers ([`c3fdd6d`](https://github.com/internetdata/sdk-rust/commit/c3fdd6da9f9a92ba9b582cd4fd1faa1f5aaa0966))
- Test corpus: six more crawler terms ([`926ee72`](https://github.com/internetdata/sdk-rust/commit/926ee72fd5a26db0ad3543a2e1ee44fe1206fc3e))
- Middleware: allow_bots sends the User-Agent of 6 more named crawlers ([`6164957`](https://github.com/internetdata/sdk-rust/commit/6164957235815db4b6d59e9ff6fabefb62a3486c))

## 4.6.0 - 2026-12-19

### Fixes

- Read an AS number above 2^31 in a prefix's other_origins (Vec<i64>) ([`93a3e8f`](https://github.com/internetdata/sdk-rust/commit/93a3e8fc2b58a16d4f03ac42651c458491a53a5e))
- Test corpus: seven more crawler terms ([`454be34`](https://github.com/internetdata/sdk-rust/commit/454be342d1ccc20a4889fd93a17b614a8f5e6524))
- Middleware: allow_bots sends the User-Agent of 7 more named crawlers ([`cca5e7a`](https://github.com/internetdata/sdk-rust/commit/cca5e7af39ca5f206484f0b9a47000766b970e0a))
- Test corpus: two more crawler terms, and seven agents that are no crawler ([`1c3b058`](https://github.com/internetdata/sdk-rust/commit/1c3b05848bfc7c552e4ae2f94d4d989bb4a68979))
- Middleware: allow_bots sends the User-Agent of 2 more named crawlers ([`af82340`](https://github.com/internetdata/sdk-rust/commit/af823404a8f93416a39474041a337350fbb1d169))
- Test corpus: a bogon's is_place and place, and four more crawler terms ([`5afb22b`](https://github.com/internetdata/sdk-rust/commit/5afb22b27954cf47bb0a085479331bb2cd999d67))
- Middleware: allow_bots sends the User-Agent of 4 more named crawlers ([`de851d8`](https://github.com/internetdata/sdk-rust/commit/de851d8f741bda8541baaa531fffb40944b2bcfd))

## 4.5.0 - 2026-12-16

### Features

- Read whether an address is in a place: is_place and place ([`aea5e47`](https://github.com/internetdata/sdk-rust/commit/aea5e477aec6b3e0df8fa82300ffb640f10d9a4e))
- Spec 2026.12.16: IP Place's is_place and place, and the point read as a plain Option<f64> ([`e4613bc`](https://github.com/internetdata/sdk-rust/commit/e4613bcdbdbf8ccd8f2cb1dabefe4e568f3437f6))

### Fixes

- A capped answer's message says the organization's quota is used up ([`f9d5ce0`](https://github.com/internetdata/sdk-rust/commit/f9d5ce034797a1750e50e371edf7f0c322e983d7))
- Spec 2026.12.14.2: what a paid plan answers, with no plan named ([`b24346c`](https://github.com/internetdata/sdk-rust/commit/b24346c792e55a20026b93c9ddebb090b34bf7a6))
- Spec 2026.12.14: an ISP proxy's medium confidence, reworded ([`d3432c5`](https://github.com/internetdata/sdk-rust/commit/d3432c5778aac5a072a97cb3eeb51d2434b5f913))
- Spec 2026.12.12.2: two response examples follow what the API answers ([`f5a6a4f`](https://github.com/internetdata/sdk-rust/commit/f5a6a4f0385a95d438af864aaeb2005c00f17586))
- Test corpus: IP Place, the capped wording and new crawler terms ([`ed67931`](https://github.com/internetdata/sdk-rust/commit/ed679315e1d8e0311c901c992572884c407e5af6))
- Middleware: allow_bots sends the User-Agent of 2 more named crawlers ([`eeb420f`](https://github.com/internetdata/sdk-rust/commit/eeb420f13186cad505168e3823e6741cdedefd3f))
- Middleware: allow_bots sends the User-Agent of 5 more named crawlers ([`1b27850`](https://github.com/internetdata/sdk-rust/commit/1b278502c3e5b150e34c4dd389da3332ae51cea1))
- Middleware: allow_bots sends the User-Agent of 4 more named crawlers ([`eb8a367`](https://github.com/internetdata/sdk-rust/commit/eb8a3672b50ab181f04d3ba3571ce3d68312e4e9))
- Middleware: allow_bots sends the User-Agent of 7 more named crawlers ([`438ef60`](https://github.com/internetdata/sdk-rust/commit/438ef604c6b2ca685d01cf2cde7350a194691968))

## 4.4.0 - 2026-12-11

### Features

- Read the domains an organization's IP ranges are listed under: ip_ranges.domains and a range's domain ([`93bce59`](https://github.com/internetdata/sdk-rust/commit/93bce590b8e4204ddaac18741f574aea28920966))
- Middleware: allow_bots sends the User-Agent of 9 more named crawlers ([`6a0b2b5`](https://github.com/internetdata/sdk-rust/commit/6a0b2b5f9e9d3424aff52d3180a7959db0bdd38b))
- Five more crawler terms, and five more OAuth host test vectors ([`06dbc00`](https://github.com/internetdata/sdk-rust/commit/06dbc008ed97220919eaeb90971bcd7251e86042))

## 4.3.2 - 2026-12-09

### Fixes

- Require serde_json 1.0.157, past three of its advisories ([`0dcca12`](https://github.com/internetdata/sdk-rust/commit/0dcca120b733ea6c2c6fa7d486b1dbacfaefe252))
- Middleware: allow_bots sends the User-Agent of 5 more named crawlers ([`1ad4b2a`](https://github.com/internetdata/sdk-rust/commit/1ad4b2ac647aa646ad42579d90e38f91e18616d0))

## 4.3.1 - 2026-12-08

### Fixes

- Middleware: allow_bots sends the User-Agent of 36 more named crawlers ([`529ee45`](https://github.com/internetdata/sdk-rust/commit/529ee45cfd4352e4920455812af9d6121acbd4cb))

## 4.3.0 - 2026-12-07

### Fixes

- Spec 2026.12.06: is_pubproxy names its 90-day window; list and downloads document a 503 ([`9c64884`](https://github.com/internetdata/sdk-rust/commit/9c64884191fe0ce1e088c81de60d5dd947abdad6))
- Middleware: log a spent quota (429 quota_exceeded) once a minute ([`14b1d78`](https://github.com/internetdata/sdk-rust/commit/14b1d781fc02e24dc48d270b1aeb4fb68eccfaa0))

## 4.2.0 - 2026-12-05

### Features

- Read whether an address is an ISP proxy: is_ispproxy and ispproxy ([`887d0b7`](https://github.com/internetdata/sdk-rust/commit/887d0b78907c92b5f683fef3572b67ae2fa3c2d0))

## 4.1.1 - 2026-12-04

### Fixes

- Send an API key holding characters past ASCII as UTF-8 ([`1679f06`](https://github.com/internetdata/sdk-rust/commit/1679f06255f5399741aa383ddf1090715cb51bc4))
- Keep a download link out of a network error's text ([`ae2821b`](https://github.com/internetdata/sdk-rust/commit/ae2821b6715d4a3fd179d5c9839a5bb830e6950b))

## 4.1.0 - 2026-12-03

### Features

- Add reverse_ip, reverse_asn, reverse_ns, reverse_mx and a domain's company; deprecate hosted_domains and cohosted_domains ([`a680102`](https://github.com/internetdata/sdk-rust/commit/a6801026a9a00756e52ece3dc74c03a718efeade))

## 4.0.0 - 2026-11-29

### Breaking changes

- A capped answer raises quota_exceeded, and a member an answer leaves out reads as None ([`e128229`](https://github.com/internetdata/sdk-rust/commit/e128229c47791ff6c4de51eb8cb748fbd43cb6b0))
- Drop trial_expired: spec 2026.11.29 serves cap_reached on every answer to a key, and only a true one raises ([`e128229`](https://github.com/internetdata/sdk-rust/commit/e128229c47791ff6c4de51eb8cb748fbd43cb6b0))
- The eight flags the basics leave out, asn.type, company and abuse are Options: None, never false, an empty string or an empty object ([`e128229`](https://github.com/internetdata/sdk-rust/commit/e128229c47791ff6c4de51eb8cb748fbd43cb6b0))
- An AS number is an i64, and the network's country and rpki_status are Strings ([`e128229`](https://github.com/internetdata/sdk-rust/commit/e128229c47791ff6c4de51eb8cb748fbd43cb6b0))
- Middleware: Options is #[non_exhaustive], built with Options::new and its setters ([`6a06061`](https://github.com/internetdata/sdk-rust/commit/6a06061301fd2bcbc0da5989036e11de0c2e1af7))

### Features

- Middleware: a capped lookup fails open and logs at error level, at most once a minute ([`6a06061`](https://github.com/internetdata/sdk-rust/commit/6a06061301fd2bcbc0da5989036e11de0c2e1af7))

## 3.9.0 - 2026-11-29

### Fixes

- Read an answer without its company and abuse contact ([`1061f5b`](https://github.com/internetdata/sdk-rust/commit/1061f5bc8dd0c9c42f8a9206b2bb79e33a12c2ee))
- README: what a lookup without a key answers ([`4cdb5a9`](https://github.com/internetdata/sdk-rust/commit/4cdb5a9703d2eb154b88134e7f36f7140d8953f2))

## 3.8.0 - 2026-11-28

### Features

- Middleware: allow_bots sends only a crawler's User-Agent, at most four an address ([`7ac82d6`](https://github.com/internetdata/sdk-rust/commit/7ac82d64c9b446de62a1d1afbc0ef1357c484ea0))

### Fixes

- Spec 2026.11.27: the free plan's trial is a window, not a month ([`5bf4bf0`](https://github.com/internetdata/sdk-rust/commit/5bf4bf08bff5cb885cfd41322dd1b72b34762dc6))
- Middleware: a condition on the verdict is no plan gap for a request that sent no agent ([`967ddea`](https://github.com/internetdata/sdk-rust/commit/967ddea67042821e6ec5da5def6f5a70103d45ec))
- Middleware: a bogon's answer reports no missing member ([`52964d6`](https://github.com/internetdata/sdk-rust/commit/52964d6f598b454708a0ec12ee7d3905a4675e3d))

## 3.7.0 - 2026-11-27

### Fixes

- Read a keyless answer without the network's type ([`8f75926`](https://github.com/internetdata/sdk-rust/commit/8f759269e8eb8d2d68cc30bbefc7d3b2099af73a))

## 3.6.0 - 2026-11-26

### Fixes

- Read a keyless answer without the bot, carrier, satellite and service flags ([`da37873`](https://github.com/internetdata/sdk-rust/commit/da3787382fe200999c81abbe615b1d99c7e78281))

## 3.5.0 - 2026-11-25

### Features

- Send a request's user agent with a lookup, a batch or my_ip, and read its verdict ([`90395c4`](https://github.com/internetdata/sdk-rust/commit/90395c44ad5f22189d7053aeff8a550b9bf53c07))
- Middleware: allow_bots lets a verified crawler through ([`3fa4d02`](https://github.com/internetdata/sdk-rust/commit/3fa4d02038bdb103f514884a3cc8f3c2b918f0ad))

### Fixes

- Re-pin the spec to 2026.11.25: one paid plan, Data ([`2a8be29`](https://github.com/internetdata/sdk-rust/commit/2a8be29eb2345464b9b29327240f8e562dfca877))

## 3.4.0 - 2026-11-24

### Features

- Match a condition on a list member when any element matches ([`8bc44fc`](https://github.com/internetdata/sdk-rust/commit/8bc44fcba7a57c561901cdd7382c0e94fc76ce63))

### Fixes

- Refuse a seen day that is no full-date, on spec 2026.11.23 ([`e9a3eb0`](https://github.com/internetdata/sdk-rust/commit/e9a3eb016c0ec75545aa0ac4fc95cd35fbacce3b))

## 3.3.2 - 2026-11-23

### Fixes

- Require futures-util 0.3.31, past RUSTSEC-2020-0062 ([`f6e46fc`](https://github.com/internetdata/sdk-rust/commit/f6e46fcb1d90f537c28f658ccc6902f4d6127f2a))

## 3.3.1 - 2026-11-23

### Fixes

- Comments: whose bot an unverified address claims, on spec 2026.11.22 ([`ae7b7d8`](https://github.com/internetdata/sdk-rust/commit/ae7b7d8adbdd21cab22ffec515f12efe97858291))

## 3.3.0 - 2026-11-22

### Features

- Read whether a bot uses an address, and whose: is_bot and bot ([`ad4c4ba`](https://github.com/internetdata/sdk-rust/commit/ad4c4ba73c76db5beccfacb6206fd1f02c166dda))

## 3.2.0 - 2026-11-20

### Features

- Read a paid domain answer's hosting, co-hosted domains, home page, redirects and backlinks ([`20e30c2`](https://github.com/internetdata/sdk-rust/commit/20e30c2e4d5adbf3aead66db725ebf327b55d23f))

## 3.1.2 - 2026-11-20

### Fixes

- Cache a spent trial's or a reached cap's answer for a minute at most ([`5b88e01`](https://github.com/internetdata/sdk-rust/commit/5b88e01d2151d4f00e5cabc4928a97b4d9fa8e8f))
- Re-pin the spec to 2026.11.20: reworded descriptions ([`7e68218`](https://github.com/internetdata/sdk-rust/commit/7e68218c131295a9610bc1ed1f7b0975f0463a29))

## 3.1.1 - 2026-11-18

### Fixes

- Re-pin the spec to 2026.11.17 as republished: KEY_OVER_HTTP on the account 403 ([`f31ef34`](https://github.com/internetdata/sdk-rust/commit/f31ef345775d3eb737c4488d214e5c8eabaf0fa3))

## 3.1.0 - 2026-11-17

### Features

- Read cap_reached on a paid answer past its overage cap ([`32e9939`](https://github.com/internetdata/sdk-rust/commit/32e993989eca7362bf5470d67a665902ecceb1e8))

## 3.0.0 - 2026-11-16

### Breaking changes

- Hand back a vocabulary value this release was not built with ([`1860087`](https://github.com/internetdata/sdk-rust/commit/1860087cdf73c3c27c0cd81ec1bc87cee92ff3c5))

## 2.12.0 - 2026-11-16

### Features

- Read an AS's rank, neighbors and hosted domains, and the plan's name ([`2d65a8a`](https://github.com/internetdata/sdk-rust/commit/2d65a8ae779884f2979049b8edc27d0ab249d4b6))

## 2.11.0 - 2026-11-15

### Features

- Read hosted_domains' 10 most popular domains ([`58a3835`](https://github.com/internetdata/sdk-rust/commit/58a3835a9713d83b12dce09f631994989cb2a370))

## 2.10.1 - 2026-11-14

### Fixes

- Re-pin the spec to 2026.11.13 as republished: the ip.lookup scope 403 ([`cb80c3d`](https://github.com/internetdata/sdk-rust/commit/cb80c3db7f5cd9428ac9e5fca2a9027dab850fac))

## 2.10.0 - 2026-11-14

### Features

- Add the framework middleware core ([`6bcb983`](https://github.com/internetdata/sdk-rust/commit/6bcb98343295bebd31183d2cf48e4e4b32be9901))

## 2.9.0 - 2026-11-13

### Features

- Look up addresses, AS numbers and domains, on api.internetdata.io ([`c83a0ca`](https://github.com/internetdata/sdk-rust/commit/c83a0ca40d1dd3642e147e26bd4ebad3c8af218e))

## 2.8.1 - 2026-11-09

### Fixes

- Re-pin the spec to 2026.11.08: the token and revoke descriptions ([`7eb6ddd`](https://github.com/internetdata/sdk-rust/commit/7eb6ddd66206715bd909bdf0a09fd4f7e47ead54))

## 2.8.0 - 2026-11-07

### Features

- Download a named build: download_url_with, download_with and download_bytes_with take DownloadOptions ([`d3dd8fa`](https://github.com/internetdata/sdk-rust/commit/d3dd8facc9a8242289da0b4e2adf9cf9391a6e3e))

## 2.7.7 - 2026-11-06

### Fixes

- Re-pin the spec to 2026.11.05: the download's build parameter ([`917e49c`](https://github.com/internetdata/sdk-rust/commit/917e49c0695fe13c95a2e5941594431af20060bc))

## 2.7.6 - 2026-11-03

### Fixes

- Re-pin the spec to 2026.11.02: ID and IDs in its descriptions ([`80fdd9a`](https://github.com/internetdata/sdk-rust/commit/80fdd9a14519f47012b123090ba321e1b83e1457))
- Write ID and IDs in prose, never id or ids ([`37a8df0`](https://github.com/internetdata/sdk-rust/commit/37a8df059fbd194e1ee87e4e00da44b76a28af51))

## 2.7.5 - 2026-11-02

### Fixes

- Refuse a sample row that is not a JSON object ([`8fa0e64`](https://github.com/internetdata/sdk-rust/commit/8fa0e6401cec60b1d154a2123aa11a5b03f7c911))

## 2.7.4 - 2026-10-29

### Fixes

- Read a lowercase t or z in a date-time ([`65addbd`](https://github.com/internetdata/sdk-rust/commit/65addbd8c6cac63141b99feffeffe32ccd54b66a))

## 2.7.3 - 2026-10-21

### Fixes

- Read a date only in RFC 3339's form, never chrono's relaxed one ([`0d7212d`](https://github.com/internetdata/sdk-rust/commit/0d7212d8a530afbcc7207b40887ef8ef8bc787cf))

## 2.7.2 - 2026-10-21

### Fixes

- Re-pin the spec to 2026.10.21: a 403 for a refused address ([`0211d9d`](https://github.com/internetdata/sdk-rust/commit/0211d9df3828599b122dd034357b7a91eb94f253))

## 2.7.1 - 2026-10-18

### Fixes

- Re-pin the spec to 2026.10.18: client_id_issued_at is int64 ([`031239e`](https://github.com/internetdata/sdk-rust/commit/031239eb8cd6a8af5e0af33ee60795e5690af838))

## 2.7.0 - 2026-10-18

### Features

- Add oauth().register, for RFC 7591 dynamic client registration ([`7455928`](https://github.com/internetdata/sdk-rust/commit/7455928c1809ab93330005f537b386f5aa64882c))

## 2.6.1 - 2026-10-18

### Fixes

- Resolve beside reqwest 0.13.2 and newer ([`b702db5`](https://github.com/internetdata/sdk-rust/commit/b702db515c7abfd7c66ce1aebb02b69e68365faf))

## 2.6.0 - 2026-10-17

### Features

- Re-pin the spec to 2026.10.16: dynamic client registration ([`694d2fc`](https://github.com/internetdata/sdk-rust/commit/694d2fc9e2dfe3115c9da756a4307b64f76107eb))

## 2.5.4 - 2026-10-16

### Fixes

- Re-pin the spec to 2026.10.15: three descriptions in US spelling ([`de7add2`](https://github.com/internetdata/sdk-rust/commit/de7add212145ff64f40d52762518955a5c89e969))

## 2.5.3 - 2026-10-13

### Fixes

- Re-pin the spec to 2026.10.13: Open databases come with a license ([`6c96f3c`](https://github.com/internetdata/sdk-rust/commit/6c96f3ca7cff6ad934b32b79437896738e7c49f6))

## 2.5.2 - 2026-10-11

### Fixes

- Read an HTTP date only in RFC 9110's three forms, in GMT ([`60178fa`](https://github.com/internetdata/sdk-rust/commit/60178fa9df67aa562fe499cba431591411c79148))
- Trim the API key, and refuse one holding a control character at build ([`1c3de78`](https://github.com/internetdata/sdk-rust/commit/1c3de78969b3556e3b6ebf1930cdba65b4c1f23b))

## 2.5.1 - 2026-10-10

### Fixes

- Re-pin the spec to 2026.10.09: rotating a key needs apikeys.reveal ([`5462c29`](https://github.com/internetdata/sdk-rust/commit/5462c29e908933ca3066d37dcce96b5dc757a407))
- Read a signed Retry-After as no delay, as RFC 9110 has it ([`41b5a44`](https://github.com/internetdata/sdk-rust/commit/41b5a44b9dac3a8943d704f420d501e4482d3bbf))

## 2.5.0 - 2026-10-09

### Features

- Re-pin the spec to 2026.10.08, adding the Open databases' open flag ([`df0df9f`](https://github.com/internetdata/sdk-rust/commit/df0df9f059d2b78fd102c52eb3f97b9e43b0732a))

## 2.4.3 - 2026-10-08

### Fixes

- Retry an unreadable download link answer, as a server_error ([`3cdaded`](https://github.com/internetdata/sdk-rust/commit/3cdaded39b01597c618c8f489aeb52df964bcca1))
- Read a Retry-After dated in RFC 850 or asctime form ([`cb76bc6`](https://github.com/internetdata/sdk-rust/commit/cb76bc6811a02c357fc526d4e605f4e724dbfc8c))

## 2.4.2 - 2026-10-04

### Fixes

- Re-pin the spec to 2026.10.03: metadata needs no license ([`848b3f4`](https://github.com/internetdata/sdk-rust/commit/848b3f42449c7665d7522895482e25ee8996fca1))

## 2.4.1 - 2026-10-02

### Fixes

- Require tokio 1.44.2 and chrono 0.4.20, past their advisories ([`b327d4e`](https://github.com/internetdata/sdk-rust/commit/b327d4e460df4fe51374551708d3187f658f0a04))

## 2.4.0 - 2026-09-30

### Features

- Add the authorization code sign-in, with PKCE ([`fdf97d6`](https://github.com/internetdata/sdk-rust/commit/fdf97d66844827b33775c4cc5fd489bb652208a2))

## 2.3.0 - 2026-09-27

### Features

- Re-pin the spec to 2026.09.26, adding its evaluation-sample fields ([`78396b5`](https://github.com/internetdata/sdk-rust/commit/78396b5e52adcf924ecbabd6ef21e1a2f07921ff))

## 2.2.2 - 2026-09-26

### Fixes

- Bound every server-set wait, and refuse a zero OAuth timeout ([`45b27f6`](https://github.com/internetdata/sdk-rust/commit/45b27f6059576c4ca07ad1af831981d8bccefd37))
