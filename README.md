# kavenegar

[![crates.io](https://img.shields.io/crates/v/kavenegar.svg)](https://crates.io/crates/kavenegar)
[![docs.rs](https://docs.rs/kavenegar/badge.svg)](https://docs.rs/kavenegar)
[![CI](https://github.com/Goudarz/kavenegar-rs/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Goudarz/kavenegar-rs/actions/workflows/ci.yml)
[![MSRV: Rust 1.88+](https://img.shields.io/badge/rust-1.88%2B-orange.svg)](Cargo.toml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![downloads](https://img.shields.io/crates/d/kavenegar.svg)](https://crates.io/crates/kavenegar)

An async Rust client for the [Kavenegar](https://iff.gg/4GQhL9) SMS, OTP and
voice-call API.

**[راهنمای فارسی →](README.fa.md)**

> [!NOTE]
> The API can change between `0.x` releases. See the [migration notes](CHANGELOG.md)
> before upgrading. For decoding problems, open an issue with synthetic data.
> Keep real responses, API keys, phone numbers and OTPs private.

- All 32 endpoints from the [REST docs](https://kavenegar.com/rest.html)
- Eight optional [customer management](https://kavenegar.com/customers.html) endpoints for eligible master accounts
- Typed status codes that never break when Kavenegar adds a new one
- Mistakes caught before you spend a request
- No date or TLS baggage — `rustls` by default, nothing from the system

## Contents

- [Install](#install)
- [Get an API key](#get-an-api-key)
- [Quick start](#quick-start)
- [Usage](#usage)
  - [Sending an SMS](#sending-an-sms)
  - [One-time passwords](#one-time-passwords)
  - [Checking delivery](#checking-delivery)
  - [Voice calls (TTS)](#voice-calls-tts)
  - [Account credit](#account-credit)
  - [Receiving messages](#receiving-messages)
  - [Blocked recipients](#blocked-recipients)
  - [Media files](#media-files)
  - [Templates](#templates)
  - [Customer accounts](#customer-accounts)
- [Handling errors](#handling-errors)
- [Pagination](#pagination)
- [All methods](#all-methods)
- [Cargo features](#cargo-features)
- [Testing](#testing)
- [Security](#security)
- [Things worth knowing](#things-worth-knowing)
- [License](#license)

## Install

```bash
cargo add kavenegar
cargo add tokio --features macros,rt-multi-thread
```

Or add it by hand:

```toml
[dependencies]
kavenegar = "0.2"
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

Needs Rust 1.88 or newer.

## Get an API key

Sign up at [kavenegar.com](https://iff.gg/4GQhL9). You can then find your
account's **API KEY** in the panel under **Settings › Security Settings**.

Keep it out of your source code. Read it from the environment instead:

```bash
export KAVENEGAR_API_KEY=your-key-here
```

## Quick start

```rust
use kavenegar::Kavenegar;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client = Kavenegar::builder(std::env::var("KAVENEGAR_API_KEY")?).build()?;

    let sent = client.sms().send(["09177788155"], "Hello!").await?;
    for msg in sent {
        println!("queued as {}", msg.message_id);
    }

    Ok(())
}
```

Build the client once and use it everywhere. Copy it wherever you like — the
copies share one connection pool, so keep it in your application state rather
than making a new one per request.

## Usage

Calls with optional parameters return a builder. Set what you need, then
`await` the builder itself — there is no separate `send()` step.

### Sending an SMS

```rust
// Simple.
let sent = client.sms().send(["09177788155"], "Hello!").await?;

// With options.
use kavenegar::MessageType;

let sent = client
    .sms()
    .send(["09177788155", "09111234567"], "Your code: 1234")
    .sender("30004346")          // a specific line
    .message_type(MessageType::Flash)
    .tag("signup")               // groups it in your reports
    .await?;

// Media on a messenger line, or a sending policy instead of one line.
let sent = client
    .sms()
    .send(["09177788155"], "Your invoice")
    .media_id(&media.id)         // from client.media().upload(..)
    .policy("night-flow")        // a sending policy defined in your panel
    .await?;

// A different message per recipient, in one call.
let sent = client
    .sms()
    .send_array(
        ["09177788155", "09131234567"],
        ["First message", "Second message"],
    )
    .sender("10004346")          // required here; or .senders([...]) per message
    .await?;
```

### One-time passwords

Use this rather than a plain SMS for sign-in codes. It sends a template you
registered in the panel, needs no dedicated line, and still reaches people who
have opted out of bulk messaging.

```rust
let sent = client
    .verify()
    .lookup("09177788155", "verify-login", "48391")
    .await?;
```

Your template holds the wording; you supply only the token:

```text
Your login code is %token
```

A template can take up to five substitutions:

```rust
let sent = client
    .verify()
    .lookup("09177788155", "order-shipped", "48391")
    .token2("Shiraz")
    .token10("Goudarz Jafari")     // token10 allows 5 spaces, token20 allows 8
    .await?;
```

To read it out over a phone call instead:

```rust
use kavenegar::VerifyChannel;

let sent = client
    .verify()
    .lookup("09177788155", "verify-login", "48391")
    .channel(VerifyChannel::Call)
    .await?;
```

### Checking delivery

Sending is asynchronous, so the status right after sending is "queued". Check
back with the message id:

```rust
let statuses = client.sms().status([sent.message_id]).await?;

for m in statuses {
    println!("{}: {}", m.message_id, m.status);

    if m.status.is_delivered() {
        println!("  arrived");
    } else if m.status.is_final_failure() {
        println!("  failed for good, stop polling");
    } else if m.status.is_pending() {
        println!("  still on its way");
    }
}
```

### Voice calls (TTS)

```rust
let calls = client
    .call()
    .text_to_speech(["09177788155"], "Your order has shipped")
    .await?;
```

### Account credit

```rust
let info = client.account().info().await?;
println!("{} Rials remaining", info.remaining_credit);
```

### Receiving messages

```rust
// Reads up to 100 unread messages and marks them read, so each comes back once.
let received = client.sms().receive("3000202030").await?;

// The same, 200 per page, with a date window and page counters.
// The default is unread. Reading marks the returned records read.
// total_count excludes this batch. Request page 1 again after a full batch.
let page = client.sms().inbox_paged("3000202030").unread().await?;
```

### Blocked recipients

People who reply with a stop keyword are blocked on the line they replied to,
so every method here takes the line number first.

```rust
let page = client.line().blocked("10004346").await?;

let results = client.line().block("10004346", ["09177788155"]).await?;   // up to 200
let done = client.line().unblock("10004346", ["09177788155"]).await?;    // up to 50
println!("{}", done.message);

let results = client.line().is_blocked("10004346", ["09177788155"]).await?;
if !matches!(results.as_slice(), [entry]
    if entry.receptor == "09177788155" && entry.status.is_confirmed_clear())
{
    println!("do not send to this number");
}
```

### Media files

Use a bare file name and a matching MIME type. JPEG and GIF images can be up to
10 MiB. MP4 videos can be up to 20 MiB and 60 seconds. The server checks duration. An upload without a usable GUID returns
`Error::UnconfirmedUpload`. Check the media list before uploading again.

```rust
let bytes = tokio::fs::read("photo.jpg").await?;
let media = client.media().upload("photo.jpg", bytes).await?;
println!("uploaded as {}", media.id);

let page = client.media().list().await?;
let one = client.media().get(&media.id).await?;
client.media().delete(&media.id).await?;
```

### Templates

Manage verification templates from code instead of the panel.

```rust
use kavenegar::{SendMethod, SourceType};

let template = client
    .verify()
    .add_template("LoginOtp", SourceType::Website, SendMethod::Sms)
    .source_url("https://example.com")
    .source_name("Example")
    .text_message("Your login code is %token")
    .await?;

let page = client.verify().templates().await?;
let one = client.verify().template(template.id).await?;
let copy = client.verify().clone_template("LoginOtpV2").from_id(template.id).await?;
client.verify().delete_template(template.id).await?;
```

Resellers can act on a customer's templates by naming the sub-account:

```rust
let page = client
    .verify()
    .templates()
    .sub_account_api_key(std::env::var("KAVENEGAR_CHILD_KEY")?)
    .await?;
```

### Customer accounts

Enable `customers` only for a service that administers child accounts.
The standard `full` feature leaves it off. Use the master key on a trusted server.

```toml
kavenegar = { version = "0.2", features = ["customers"] }
```

```rust
let customer = client.customers().fetch_by_local_id("order-42").await?;
let child = kavenegar::Kavenegar::builder(customer.api_key()).build()?;
```

Customer records contain credentials. Keep them private. The SDK ignores the
password hash, hides the record in `Debug` and omits diagnostic bodies and
server messages for these operations. Check `ApiError::status()` for details.

`charge_credit` uses signed rials. Positive transfers fund the child account
and negative ones withdraw funds. Check account history after a timeout.
A second call can transfer money again or replace a newly rotated key.
The request formats are tested against a local stub. Confirm account-specific
behavior with the provider before enabling writes.

Customer expiry is zero for accounts with no expiry, including `9999/12/31`
with or without a midnight time. If other fields are unreadable, a successful
response with a valid key can return `Error::IncompleteCustomer { method, key }`.
Use `key.api_key()` to store the credential securely. Verify the account before
repeating a creation, transfer or key rotation. Unknown credit is never zeroed.

A partial list returns `Error::IncompleteCustomerList { customers, invalid_indices,
recovered_keys }`. Each recovered key is paired with its original zero-based
row index. Verify the account identity separately. Keep keys out of logs.

## Handling errors

Kavenegar reports most problems with HTTP 200 and a status code in the body, so
match on `Error::Api` rather than the HTTP status.

```rust
use kavenegar::{ApiStatus, Error};

match client.sms().send(["09177788155"], "Hello").await {
    Ok(sent) => println!("{} message(s) queued", sent.len()),

    Err(Error::Api(e)) if e.status() == ApiStatus::InsufficientCredit => {
        eprintln!("out of credit");
    }
    Err(Error::Api(e)) if e.status() == ApiStatus::InvalidReceptor => {
        eprintln!("bad phone number");
    }
    Err(e) if e.is_retryable() => {
        eprintln!("check delivery before retrying: {e}");
    }
    Err(e) => return Err(e),
}
```

Every documented code has a named variant. Codes Kavenegar adds later arrive as
`ApiStatus::Other(i32)` instead of failing to parse, so your build keeps
working.

`is_retryable()` identifies potentially transient failures. Check the outcome
before repeating an operation with side effects. An API error with code 503
means a duplicate customer ID. An HTTP 503 without an API error may be transient.

`Error::UnconfirmedSend` means that the service reported success without
a complete set of usable receipts. Match
`Error::UnconfirmedSend { method, message_ids }` to recover positive IDs
and check their status. The IDs are in response order and may have gaps.
Do not infer which recipient was skipped or automatically resend the batch.

`Error::IncompleteBlockResults { results }` retains unverified records when
the line or recipients do not match. Check the original line before retrying.
The client recognizes common Iranian mobile prefixes and keeps short codes
distinct.

`MessageStatus::Invalid` (100)
can mean that the lookup window expired. Check status within 48 hours for
message IDs and 12 hours for local IDs. Use `CancellationReason::from(code)`
for the separate reason codes in table 4 of the REST guide.

Some mistakes are caught before a request goes out at all, so they cost you
nothing:

```rust
// Two recipients but one message.
let err = client
    .sms()
    .send_array(["09121234567", "09131234567"], ["only one"])
    .sender("10004346")
    .await;
// -> InvalidParameter { parameter: "messages", .. }

// A "phone number" that is really two, typed into your sign-up form.
let err = client.verify().lookup("09121234567,09131234567", "verify-login", "4839").await;
// -> InvalidParameter { parameter: "receptor", .. }
```

## Pagination

Listing calls return a `Page<T>`. It behaves like a slice and carries the
counters you need to walk the rest:

```rust
let mut page = client.verify().templates().await?;

loop {
    for template in &page {
        println!("{}", template.name);
    }

    let Some(next) = page.next_page() else { break };
    page = client.verify().templates().page(next).await?;
}
```

## All methods

| Service | Methods |
| --- | --- |
| `sms()` | `send`, `send_array`, `status`, `status_by_local_id`, `status_by_receptor`, `select`, `select_outbox`, `latest_outbox`, `count_outbox`, `cancel`, `receive`, `inbox_paged`, `count_inbox` |
| `verify()` | `lookup`, `templates`, `template`, `add_template`, `update_template`, `clone_template`, `delete_template` |
| `call()` | `text_to_speech` |
| `account()` | `info`, `config`, `update_config` |
| `line()` | `blocked`, `block`, `unblock`, `is_blocked` |
| `media()` | `upload`, `list`, `get`, `delete` |
| `utils()` | `server_time` |
| `customers()` (opt-in) | `add`, `update`, `fetch`, `fetch_by_local_id`, `list`, `charge_credit`, `set_status`, `renew_key` |

## Cargo features

The default features include the standard messaging API and `rustls-tls`.

To compile only what you use, turn the defaults off and name the services you
want. Built-in HTTPS clients require a TLS feature. Without one, `build()`
returns `Error::MissingTlsBackend`. HTTP on loopback still works for tests.

```toml
kavenegar = { version = "0.2", default-features = false, features = ["sms", "verify", "rustls-tls"] }
```

| Feature | Default | Enables |
| --- | --- | --- |
| `full` | ✅ | All standard services, excluding `customers` |
| `sms` | ✅ | `client.sms()` |
| `verify` | ✅ | `client.verify()` |
| `call` | ✅ | `client.call()` |
| `account` | ✅ | `client.account()` |
| `customers` | ❌ | `client.customers()` |
| `line` | ✅ | `client.line()` |
| `media` | ✅ | `client.media()` — adds `multipart` |
| `utils` | ✅ | `client.utils()` |
| `rustls-tls` | ✅ | TLS through `rustls`, no system OpenSSL |
| `native-tls` | ❌ | TLS through the platform's own stack |

Some ready-made combinations:

```toml
# OTP only — the smallest useful build.
kavenegar = { version = "0.2", default-features = false, features = ["verify", "rustls-tls"] }

# Standard services without media and its multipart dependency.
kavenegar = { version = "0.2", default-features = false, features = [
    "sms", "verify", "call", "account", "line", "utils", "rustls-tls",
] }

# Full, on the platform TLS stack instead of rustls.
kavenegar = { version = "0.2", default-features = false, features = ["full", "native-tls"] }
```

### Response format and send limits

The client requests JSON for every service. Set a local limit on attempted recipients when constructing a shared client.

```rust
let client = kavenegar::Kavenegar::builder(std::env::var("KAVENEGAR_API_KEY")?)
    .send_limit(30, std::time::Duration::from_secs(60))
    .build()?;
```

This example caps attempts at 30 recipients per fixed 60-second window across
SMS, verification and voice calls. Clones share a counter. Each recipient
counts once per attempt, even if the outcome is uncertain. New clients start
with a fresh counter. The limit is off by default. Track message parts,
fallback delivery and charges separately.

## Testing

**Check your account** before anything else. This is read-only and free:

```bash
export KAVENEGAR_API_KEY=your-key
cargo run --example diagnose
```

It probes the clock, credit, templates, outbox and media library, then tells
you in plain terms what works and what to fix:

```text
server clock          ... ok — unix 1788500537
account info          ... ok — 250000 Rials, expires 1798500537
verify templates      ... ok — 2 registered
recent outbox         ... skipped — needs an IP allowlist entry (407)
media library         ... ok — 0 file(s)
```

**Offline tests** need no key and no network. They run a stub HTTP server
in-process:

```bash
cargo test
```

**Live tests** talk to the real API and are `#[ignore]`d so they never run by
accident. The read-only ones cost nothing — start there:

```bash
export KAVENEGAR_API_KEY=your-key
cargo test --test live -- --ignored readonly --nocapture
```

That checks the server clock, your credit, your templates, and that a bad key
is reported properly.

The sending tests deliver real messages and **spend credit**:

```bash
export KAVENEGAR_TEST_RECEPTOR=09177788155
export KAVENEGAR_TEST_SENDER=10004346        # optional
export KAVENEGAR_TEST_TEMPLATE=verify-login  # optional
cargo test --test live -- --ignored sending --nocapture --test-threads=1
```

A test whose variable is missing skips itself with a note rather than failing.

**The examples** are the quickest manual check:

```bash
cargo run --example send_sms -- 09177788155 "Hello"
cargo run --example send_otp -- 09177788155 verify-login
```

**Everything CI runs**, if you want it locally:

```bash
cargo fmt --all --check
cargo clippy --locked --all-features --all-targets -- -D warnings
cargo test --locked --all-features
cargo doc --locked --all-features --no-deps
cargo audit --deny warnings
cargo deny --all-features --locked check
```

## Security

Kavenegar places your API key in the URL path. Use the default HTTPS endpoint
or a trusted server. The built-in client requires TLS 1.2+, disables redirects,
and permits HTTP only on loopback with automatic proxies disabled. If you supply
a custom `reqwest::Client`, configure its TLS, redirects, retries, proxy and timeouts
yourself. Keep HTTP tracing and proxy logs free of credentials.

`Display` and `Debug` on errors omit response bodies and server messages.
`ApiError::message()` is available explicitly and may contain personal data.
To inspect a bounded excerpt of a decoding or HTTP error in a private environment,
use `Kavenegar::builder(key).diagnostic_bodies(true).build()?`. Excerpts are
disabled for all verification and customer administration requests.
Verification errors return `[REDACTED]` as their message and customer errors
return an empty string. Never post raw responses publicly.

Responses are limited to 8 MiB and 50,000 records per list. Recipient lists
and line numbers are checked locally. Apply rate limits and OTP expiry in your
application. See [SECURITY.md](SECURITY.md) for reporting and security details.

## Things worth knowing

- For compatibility, `lookup` and clone source references accept existing
  template names with underscores. New names and OTP token values still
  reject underscores.
- TTS input has a local ceiling of 1,800 Unicode scalar values. The provider
  does not specify a separate TTS maximum in the REST guide.

- Each message is limited to 1,800 characters. Domestic messenger lines allow
  4,000 with a media attachment or `.domestic_messenger()`. Use the latter only
  when every possible line is a domestic messenger. It does not change routing.
  For `message_type` with an explicit sender and no policy, use a 3000 line.
- Reconcile missing receipts before resending. Check the returned number and
  use `is_confirmed_clear()` for an explicit negative block result. An unknown
  status does not establish permission to send.

- **Timestamps** are Unix seconds, exactly as the API sends them. Convert with
  `chrono`, `jiff`, or anything else if you want calendar types; this crate
  adds no date dependency. `client.utils().server_time()` reads Kavenegar's own clock.
- **Costs** are in Rials.
- **Reading the inbox marks messages read.** Both `sms().receive()` and
  `sms().inbox_paged()` mark what they return as read, so asking for unread
  messages twice will not return the same ones. Store them before you process
  them.
- Explicit time windows are limited to 24 hours for `status_by_receptor`,
  `select_outbox`, `count_inbox` and `count_outbox` and 48 hours for `inbox_paged`.
  Use ASCII digits for the primary token with `VerifyChannel::Call`.
- **`select`, `select_outbox` and `latest_outbox`** need an IP allowlist entry
  in your panel, or they fail with `ApiStatus::AccessDenied`.
- **Trial accounts** can only send to their own owner's number.
- **A new account must finish identity verification** (احراز هویت) in the
  panel. Until it does, every endpoint returns `ApiStatus::AccountNotVerified`,
  including free ones like `server_time`.
- **Lookup tokens have rules.** Each is at most 100 characters and may not
  contain a newline or an underscore. `token`, `token2` and `token3` may not
  contain spaces; `token10` allows 5 and `token20` allows 8. Kavenegar answers
  a broken rule with error 431, so this crate rejects it before sending.
- **Every phone and line number is checked.** Only ASCII digits with an
  optional leading `+` are accepted (`09121234567`, `+989121234567`,
  `00989121234567`). Kavenegar takes lists as comma-separated text, so without
  this a number typed by an end user, like `"0912…,0913…"`, would quietly
  become several recipients billed to you. Convert Persian digits (`۰۹۱۲`)
  before passing them in.
- **Retrying a send can send twice.** After a timeout the message may already
  be on its way; `is_retryable()` cannot know. Attach `local_ids` before
  retrying a `send`, so Kavenegar drops the duplicate, and issue a fresh code
  rather than resending an OTP.
- **SMS local IDs** use `i64`. Voice calls accept string identifiers without
  commas or control characters.

## License

This project is released under the [MIT License](LICENSE).

This is an unofficial, open-source client and has no official affiliation with
Kavenegar.

Maintained by **Goudarz Jafari** — [hi@goudarzjafari.com](mailto:hi@goudarzjafari.com).
Source and issues: <https://github.com/goudarz/kavenegar-rs>.
