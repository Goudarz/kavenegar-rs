# Security policy

## Reporting a vulnerability

Please report security issues privately to **hi@goudarzjafari.com**, or through
GitHub's [private vulnerability reporting][gh] on this repository. Do not open
a public issue for a vulnerability.

Include the crate version, a description of the problem, and a reproduction if
you have one. You can expect an initial response within a week.

[gh]: https://github.com/goudarz/kavenegar-rs/security/advisories/new

## Supported versions

While the crate is below `1.0.0`, only the latest published version receives
security fixes.

## Threat model

This crate is an HTTP client. It holds a credential, talks to one remote
service over TLS, and parses that service's replies. The client limits what it
sends, what it accepts and what it includes in error reports. See the
[security tests](tests/security.rs) and [API tests](tests/api.rs).

## Transport and credentials

Kavenegar places the API key in the URL path. Use only a trusted API root.
The built-in HTTP client requires TLS 1.2 or newer for HTTPS and never follows
redirects. Without a TLS feature, building a built-in HTTPS client fails. Plain HTTP is limited to loopback IPs and `localhost` for local
tests. Automatic proxies are disabled on that path. Only run local tests on
a trusted machine with working localhost resolution and synthetic keys.
The built-in client disables automatic decompression and referrer generation.
It omits the library version from its user agent. Requests include
`Cache-Control: no-store`. This directive cannot prevent URL logging.

The builder validates the API key as a path segment. It rejects URL credentials,
queries, fragments and ambiguous whitespace. It uses the parsed URL's scheme
to set HTTPS-only mode. Debug output omits the key and the supplied base URL.

A custom `reqwest::Client` supplied through `ClientBuilder::http_client` keeps
its own settings. Disable redirects with `reqwest::redirect::Policy::none()`
and request retries with `reqwest::retry::never()`,
require TLS 1.2 or later, configure timeouts and check your proxy settings.
The client cannot protect a URL logged by HTTP tracing, an application,
a TLS-terminating proxy or the remote service. Restrict access to those logs.

## Logs and personal data

- Transport errors expose a category without the original URL or lower-level
  error text. JSON decoder errors retain the position without rejected values.
- Formatting `Error` or `ApiError` omits the server message and response body.
  `ApiError::message()` returns `[REDACTED]` for all verification requests and
  an empty string for customer operations. Other messages are screened for
  literal API key echoes, capped at 512 characters and stripped of control,
  line separator and bidirectional formatting characters.
- Error body fields are empty by default. `ClientBuilder::diagnostic_bodies(true)`
  opts in to a UTF-8 excerpt of at most 2,048 bytes plus a length marker.
  The client checks for a literal key before truncation and never keeps
  excerpts for verification or customer operations. Encoded secrets,
  numbers and message contents may still appear in other diagnostics.
  Keep them private and remove them when the investigation ends.
- Debug formatting hides sensitive fields in messages, templates, account
  records, media and blocked numbers. Public fields and serialized data may
  still contain personal information. Avoid logging complete responses.
  Use fabricated examples in public reports.

## Customer administration

Only enable `customers` on trusted backends that need master access. Cargo
features can be unified across dependencies. Enforce authorization in the
application for each operation and ensure the child belongs to the caller.
Keep the master credential separate from ordinary messaging credentials.

Customer requests put passwords and child keys in the POST form. HTTPS
protects them in transit. Disable body capture in request tracing. Customer
records hide their contents in `Debug`, skip the password hash during decoding
and expose the key only through `Customer::api_key()`. These are logging
protections. Credentials still exist in process memory. API error messages
and diagnostic excerpts are omitted even for `client/list`.

After HTTP and API success, an unreadable customer record can still hold
a valid credential. `Error::IncompleteCustomer` exposes it through
`key.api_key()`. Save it securely and verify the customer identity before use.
The client rejects ambiguous single-record responses and duplicate key fields.

`Error::IncompleteCustomerList` carries complete accounts, zero-based
`invalid_indices` and `recovered_keys` paired with their source row indices.
Never trust row order alone to establish account ownership. The SDK redacts
the recovered keys in debug output and clears their buffers on drop. Avoid
logging the values returned by explicit accessors.

Reconcile credit transfers against account history before retrying. Repeated
transfers can double-charge. If key rotation times out, check the current key
by local ID before requesting another rotation. Test with an authorized,
isolated account before enabling write operations.

## Sending and retries

Phone and line numbers must contain ASCII digits with an optional leading `+`.
One input therefore cannot add comma-separated recipients. Voice-call local
IDs must each be a single nonempty value. Enforce per-account, per-number and
per-IP rate limits in the application. Bind OTPs to one session, limit attempts,
expire them promptly and invalidate them after use.

`ClientBuilder::send_limit(n, period)` optionally limits attempted recipients
per fixed window across SMS, verification and calls. Clones share a counter.
Uncertain outcomes consume allowance. New clients and other processes have
independent counters. This guard cannot cap account charges or count message
segments and fallback routes. Enforce shared quotas at the application layer.

A timeout can occur after acceptance. `Error::is_retryable()` signals a
potentially temporary failure. Before retrying, check delivery and use stable
`local_ids` where supported. The built-in client disables reqwest's retry
policy. Missing send receipts are ambiguous. A status of 100 may result from
an expired lookup window. Neither case establishes that the recipient never
received the message. A receipt count mismatch or an unusable message ID
raises `Error::UnconfirmedSend`. Its `message_ids` field retains positive
IDs for reconciliation. The original recipient positions may be unknown.
Check delivery before retrying. Keep the IDs out of logs.

Block and existence checks match the line and every recipient, including
repetitions. Complete Iranian mobile numbers accept local, bare and international
prefixes. All other identifiers require an exact match. Successful results
are in request order. `Error::IncompleteBlockResults` retains unverified
records for investigation. Never use these records to authorize a send.
Check `is_confirmed_clear()` on success and enforce consent separately.

If you configure inbound or delivery callbacks in the panel, handle them in
your server application. Treat incoming requests as untrusted and reconcile
important status changes via the authenticated API. A parsed reason code
does not authenticate a callback.

## Response and upload limits

- An HTTP success and a successful `return.status` are both required. Typed
  API failures are preserved even on HTTP errors. Invalid UTF-8 is rejected.
- The client enforces an 8 MiB limit while streaming and a separate limit of
  50,000 records per list during decoding. Single-entry endpoints accept one
  object or a one-element array. The default total timeout is 30 seconds and
  the connect timeout is 10 seconds.
- Batches are collected up to one excess item before validation. Sends and
  calls accept 200 recipients, unblocks accept 50, message-ID queries accept
  500 and local-ID queries accept 3,000. Combined parameter values are limited
  to 8 MiB before form or query encoding. SMS text is limited to 1,800
  characters, or 4,000 with a media ID or explicit `domestic_messenger()`.
  Only declare this when all eligible routes are domestic messenger lines.
- The client requests and decodes JSON only. There is no XML fallback.
  Records must be objects. Voice calls have a local text limit of 1,800
  Unicode scalar values, separate from the encoded request size.
- Uploads require a bare file name of at most 255 bytes, a matching JPEG,
  GIF or MP4 MIME type and a matching header. MP4 requires an initial `ftyp`
  box. Images are limited to 10 MiB and videos to 20 MiB. Limit input sizes
  before buffering files. Validate and scan untrusted uploads separately.
  The SDK does not inspect full containers, video duration or aspect ratio.
  A missing or invalid upload GUID returns `Error::UnconfirmedUpload`.
  Check the media list before retrying.

## Memory and dependencies

The crate forbids unsafe code. It zeroizes its stored API key, decoded customer
keys and the common response buffer on drop. It clears parameter values after
encoding. Request URLs, transport buffers, decoded records
and caller-owned strings can still contain copies. Protect memory dumps and
use narrowly scoped keys. The crate uses the platform trust configuration and does not pin certificates.

The committed lockfile is checked with `cargo audit --deny warnings` and
`cargo deny --all-features --locked check`. The manifest requires `url` 2.5.9
and `serde_json` 1.0.157 or newer within their compatible release series.
Applications should audit their own lockfiles as well.

GitHub Actions are pinned to commit SHAs. CI uses read-only repository access.
Pushes to main, pull requests and the weekly schedule report security failures
in Actions. Subscribe to workflow notifications for scheduled failures.
