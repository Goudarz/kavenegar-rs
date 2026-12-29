//! An async Rust client for the [Kavenegar](https://kavenegar.com) SMS, OTP
//! and voice-call API.
//!
//! Every endpoint documented at <https://kavenegar.com/rest.html> is covered.
//!
//! # Getting started
//!
//! Build one [`Kavenegar`] client and share it — clones are cheap and reuse the
//! same connection pool.
//!
//! ```no_run
//! # #[cfg(feature = "sms")]
//! # async fn run() -> Result<(), Box<dyn std::error::Error>> {
//! use kavenegar::Kavenegar;
//! let client = Kavenegar::builder(std::env::var("KAVENEGAR_API_KEY")?).build()?;
//!
//! let sent = client.sms().send(["09177788155"], "سلام دنیا").await?;
//! for msg in sent { println!("queued as {}", msg.message_id); }
//! # Ok(())
//! # }
//! ```
//!
//! # Request builders
//!
//! Calls that take optional parameters return a builder. Set what you need and
//! `await` the builder itself — there is no separate `send()` step.
//!
//! ```no_run
//! # #[cfg(feature = "sms")]
//! # async fn run(client: kavenegar::Kavenegar) -> Result<(), kavenegar::Error> {
//! # use kavenegar::MessageType;
//! let sent = client
//!     .sms()
//!     .send(["09177788155"], "کد شما: ۱۲۳۴")
//!     .sender("30004346")
//!     .message_type(MessageType::Flash)
//!     .tag("signup")
//!     .await?;
//! # Ok(())
//! # }
//! ```
//!
//! # One-time passwords
//!
//! Prefer `verify().lookup()` over a plain SMS for sign-in codes: it uses a
//! template approved in your panel, needs no dedicated line, and still reaches
//! recipients who have opted out of bulk messaging.
//!
//! ```no_run
//! # #[cfg(feature = "verify")]
//! # async fn run(client: kavenegar::Kavenegar) -> Result<(), kavenegar::Error> {
//! let sent = client.verify().lookup("09177788155", "verify-login", "48391").await?;
//! # Ok(())
//! # }
//! ```
//!
//! # Handling failures
//!
//! Kavenegar reports most problems with HTTP 200 and a status code in the body,
//! so match on [`Error::Api`] rather than on the HTTP status.
//!
//! ```no_run
//! # #[cfg(feature = "sms")]
//! # use kavenegar::{ApiStatus, Error};
//! # #[cfg(feature = "sms")]
//! # async fn run(client: kavenegar::Kavenegar) -> Result<(), Error> {
//! match client.sms().send(["09177788155"], "سلام").await {
//!     Ok(sent) => println!("{} message(s) queued", sent.len()),
//!     Err(Error::Api(e)) if e.status() == ApiStatus::InsufficientCredit => {
//!         eprintln!("top up the account");
//!     }
//!     Err(e) if e.is_retryable() => eprintln!("check delivery before retrying: {e}"),
//!     Err(e) => return Err(e),
//! }
//! # Ok(())
//! # }
//! ```
//!
//! # Cargo features
//!
//! Customer administration is opt-in. To compile only what you call, opt out of the
//! defaults and name the services you want — remembering to keep a TLS backend:
//!
//! ```toml
//! kavenegar = { version = "0.2", default-features = false, features = ["sms", "verify", "rustls-tls"] }
//! ```
//!
//! | Feature | Default | What it enables |
//! | --- | --- | --- |
//! | `full` | yes | All standard services. Excludes `customers`. |
//! | `sms` | yes | `Kavenegar::sms` — sending, status, history, inbox. |
//! | `verify` | yes | `Kavenegar::verify` — one-time passwords and templates. |
//! | `call` | yes | `Kavenegar::call` — text-to-speech voice calls. |
//! | `account` | yes | `Kavenegar::account` — credit, expiry, settings. |
//! | `customers` | no | `Kavenegar::customers` — [master account administration](https://kavenegar.com/customers.html). |
//! | `line` | yes | `Kavenegar::line` — the blocked-recipient list. |
//! | `media` | yes | `Kavenegar::media` — file upload. Adds `multipart`. |
//! | `utils` | yes | `Kavenegar::utils` — server time. |
//! | `rustls-tls` | yes | TLS through `rustls`; no system OpenSSL needed. |
//! | `native-tls` | no | TLS through the platform's own stack. |
//!
//! `media` enables multipart support.

#![doc(html_root_url = "https://docs.rs/kavenegar/0.2.0")]
#![warn(missing_debug_implementations, rust_2018_idioms)]
// `doc_auto_cfg` was folded into `doc_cfg` in Rust 1.92 and naming it is now a
// hard error on the nightly docs.rs builds with.
#![cfg_attr(docsrs, feature(doc_cfg))]
// Test code may assert loudly; library code may not.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

// Many request builders and API records hold personal data. Opt in to
// field-level debugging only for types whose fields are safe to log.
#[cfg(any(
    feature = "account",
    feature = "customers",
    feature = "line",
    feature = "media",
    feature = "sms",
    feature = "utils",
    feature = "verify"
))]
macro_rules! private_debug {
    ($($t:ty),+) => {$(
        impl std::fmt::Debug for $t {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(concat!(stringify!($t), " { <redacted> }"))
            }
        }
    )+};
}

mod check;
pub mod client;
mod de;
pub mod error;
pub mod models;
pub mod page;

#[cfg(feature = "account")]
pub mod account;
#[cfg(feature = "call")]
pub mod call;
#[cfg(feature = "customers")]
pub mod customers;
#[cfg(feature = "line")]
pub mod line;
#[cfg(feature = "media")]
pub mod media;
#[cfg(feature = "sms")]
pub mod sms;
#[cfg(feature = "utils")]
pub mod utils;
#[cfg(feature = "verify")]
pub mod verify;

#[doc(inline)]
pub use crate::client::{ClientBuilder, DEFAULT_BASE_URL, Kavenegar};
#[doc(inline)]
pub use crate::error::{ApiError, ApiStatus, Error, Result};
#[doc(inline)]
pub use crate::page::{Page, PageMeta};

#[cfg(any(feature = "sms", feature = "verify", feature = "call"))]
#[doc(inline)]
pub use crate::models::{CancellationReason, Message, MessageStatus};

#[cfg(feature = "account")]
#[doc(inline)]
pub use crate::account::{AccountConfig, AccountInfo, AccountService, Toggle};

#[cfg(feature = "call")]
#[doc(inline)]
pub use crate::call::CallService;

#[cfg(feature = "customers")]
#[doc(inline)]
pub use crate::customers::{
    Customer, CustomerId, CustomerService, CustomerStatus, CustomerUpdate, NewCustomer,
    RecoveredCustomerKey,
};

#[cfg(feature = "line")]
#[doc(inline)]
pub use crate::line::{
    BlockReason, BlockedNumber, BlockedResult, BlockedState, LineService, Unblocked,
};

#[cfg(feature = "media")]
#[doc(inline)]
pub use crate::media::{Media, MediaDeletion, MediaReview, MediaService, MediaStatus};

#[cfg(feature = "sms")]
#[doc(inline)]
pub use crate::sms::{InboxCount, MessageType, OutboxCount, SmsService};

#[cfg(feature = "utils")]
#[doc(inline)]
pub use crate::utils::{ServerTime, UtilsService};

#[cfg(feature = "verify")]
#[doc(inline)]
pub use crate::verify::{
    FallbackMethod, SendMethod, SourceType, Template, VerifyChannel, VerifyService,
};
