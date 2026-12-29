//! The HTTP client and the request plumbing shared by every service.

#![cfg_attr(
    not(any(
        feature = "sms",
        feature = "verify",
        feature = "call",
        feature = "account",
        feature = "customers",
        feature = "line",
        feature = "media",
        feature = "utils"
    )),
    allow(dead_code)
)]

use std::sync::Arc;
use std::time::Duration;
use zeroize::{Zeroize, Zeroizing};

use serde::Deserialize;
use serde_json::value::RawValue;

#[cfg(any(
    feature = "sms",
    feature = "verify",
    feature = "account",
    feature = "customers",
    feature = "line",
    feature = "media",
    feature = "utils"
))]
use serde::de::DeserializeOwned;

use crate::de::Object;
use crate::error::{ApiError, ApiStatus, Error, Result, redact};
#[cfg(any(feature = "sms", feature = "verify", feature = "line"))]
use crate::page::{Page, PageMeta};

#[cfg(feature = "account")]
use crate::account::AccountService;
#[cfg(feature = "call")]
use crate::call::CallService;
#[cfg(feature = "customers")]
use crate::customers::CustomerService;
#[cfg(feature = "line")]
use crate::line::LineService;
#[cfg(feature = "media")]
use crate::media::MediaService;
#[cfg(feature = "sms")]
use crate::sms::SmsService;
#[cfg(feature = "utils")]
use crate::utils::UtilsService;
#[cfg(feature = "verify")]
use crate::verify::VerifyService;

/// The public Kavenegar API root.
pub const DEFAULT_BASE_URL: &str = "https://api.kavenegar.com/v1";

/// The largest response body this client will buffer, in bytes.
///
/// Kavenegar's own responses are a few kilobytes at most; the ceiling exists
/// so a hostile or broken endpoint cannot exhaust memory.
pub const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;

/// Ceiling on combined form values before percent encoding. Multipart
/// files have their own limits.
pub const MAX_FORM_INPUT_BYTES: usize = 8 * 1024 * 1024;

/// Maximum records per list or page, independent of the wire size limit.
pub const MAX_RESPONSE_ITEMS: usize = 50_000;

/// A boxed future, returned when awaiting a request builder.
pub type BoxFuture<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;

/// An asynchronous Kavenegar API client.
///
/// The client is cheap to clone — clones share one connection pool — so store
/// a single instance in your application state rather than building one per
/// request.
///
/// # Examples
///
/// ```no_run
/// # #[cfg(feature = "sms")]
/// # async fn run() -> Result<(), kavenegar::Error> {
/// let client = kavenegar::Kavenegar::new("your-api-key");
/// let sent = client.sms().send(["09177788155"], "سلام").await?;
/// for msg in sent { println!("message id: {}", msg.message_id); }
/// # Ok(())
/// # }
/// ```
#[derive(Clone)]
pub struct Kavenegar {
    inner: Arc<Inner>,
}

// All clones share the same fixed window. Never hold the lock over I/O.
#[cfg(any(feature = "sms", feature = "verify", feature = "call"))]
struct SendLimit {
    max: usize,
    period: Duration,
    window: std::sync::Mutex<(std::time::Instant, usize)>,
}

#[cfg(any(feature = "sms", feature = "verify", feature = "call"))]
impl SendLimit {
    fn new((max, period): (usize, Duration)) -> Result<Self> {
        if max == 0 || period.is_zero() {
            return Err(Error::invalid(
                "send_limit",
                "both the limit and duration must be positive",
            ));
        }
        Ok(Self {
            max,
            period,
            window: std::sync::Mutex::new((std::time::Instant::now(), 0)),
        })
    }

    fn reserve(&self, recipients: usize) -> Result<()> {
        let mut window = self.window.lock().map_err(|_| Error::SendLimitExceeded)?;
        if window.0.elapsed() >= self.period {
            *window = (std::time::Instant::now(), 0);
        }
        if recipients > self.max - window.1 {
            return Err(Error::SendLimitExceeded);
        }
        window.1 += recipients;
        Ok(())
    }
}

struct Inner {
    #[cfg(any(feature = "sms", feature = "verify", feature = "call"))]
    send_limit: Option<SendLimit>,
    api_key: Zeroizing<String>,
    base_url: String,
    http: reqwest::Client,
    diagnostic_bodies: bool,
}

impl Kavenegar {
    /// Creates a client with the default configuration.
    ///
    /// # Panics
    ///
    /// Panics if the API key is empty or malformed (see
    /// [`ClientBuilder::build`]), or if the TLS backend cannot be
    /// initialised. Use [`Kavenegar::builder`] to handle those as a `Result`.
    #[expect(
        clippy::expect_used,
        reason = "documented panic; Kavenegar::builder returns a Result for callers who need one"
    )]
    pub fn new(api_key: impl Into<String>) -> Self {
        Self::builder(api_key)
            .build()
            .expect("could not build the Kavenegar client")
    }

    /// Starts building a client with custom timeouts, a custom base URL, or
    /// a pre-configured [`reqwest::Client`].
    pub fn builder(api_key: impl Into<String>) -> ClientBuilder {
        ClientBuilder {
            #[cfg(any(feature = "sms", feature = "verify", feature = "call"))]
            send_limit: None,
            api_key: Zeroizing::new(api_key.into()),
            base_url: DEFAULT_BASE_URL.to_owned(),
            timeout: Some(Duration::from_secs(30)),
            http: None,
            diagnostic_bodies: false,
        }
    }

    /// Sending messages, and querying their status and history.
    #[cfg(feature = "sms")]
    #[must_use]
    pub fn sms(&self) -> SmsService<'_> {
        SmsService::new(self)
    }

    /// One-time passwords and notification templates.
    #[cfg(feature = "verify")]
    #[must_use]
    pub fn verify(&self) -> VerifyService<'_> {
        VerifyService::new(self)
    }

    /// Text-to-speech voice calls.
    #[cfg(feature = "call")]
    #[must_use]
    pub fn call(&self) -> CallService<'_> {
        CallService::new(self)
    }

    /// Media files usable by messenger lines.
    #[cfg(feature = "media")]
    #[must_use]
    pub fn media(&self) -> MediaService<'_> {
        MediaService::new(self)
    }

    /// Server time, and other utilities.
    #[cfg(feature = "utils")]
    #[must_use]
    pub fn utils(&self) -> UtilsService<'_> {
        UtilsService::new(self)
    }

    /// Credit, expiry and account settings.
    #[cfg(feature = "account")]
    #[must_use]
    pub fn account(&self) -> AccountService<'_> {
        AccountService::new(self)
    }

    /// Customer administration for an eligible master account.
    #[cfg(feature = "customers")]
    #[must_use]
    pub fn customers(&self) -> CustomerService<'_> {
        CustomerService::new(self)
    }

    /// The blocked-recipient list.
    #[cfg(feature = "line")]
    #[must_use]
    pub fn line(&self) -> LineService<'_> {
        LineService::new(self)
    }

    /// The API key this client authenticates with. Treat the result as a
    /// secret: do not log it.
    #[must_use]
    pub fn api_key(&self) -> &str {
        &self.inner.api_key
    }

    /// The API root this client targets.
    #[must_use]
    pub fn base_url(&self) -> &str {
        &self.inner.base_url
    }

    /// Runs a request whose `entries` is a list, mapping a missing or null
    /// `entries` to an empty vector.
    #[cfg(any(feature = "sms", feature = "line"))]
    pub(crate) async fn call_list<T: DeserializeOwned>(
        &self,
        verb: Verb,
        module: &str,
        method: &str,
        params: Vec<(&'static str, String)>,
    ) -> Result<Vec<T>> {
        let response = self.fetch(verb, module, method, params).await?;
        let envelope = response.envelope()?;
        match envelope.entries {
            None => Ok(Vec::new()),
            Some(raw) => response.decode_list(raw),
        }
    }

    #[cfg(any(feature = "sms", feature = "verify", feature = "call"))]
    pub(crate) fn reserve_sends(&self, recipients: usize) -> Result<()> {
        if let Some(limit) = &self.inner.send_limit {
            limit.reserve(recipients)?;
        }
        Ok(())
    }

    /// Borrow each record from the bounded response. This lets operations
    /// with side effects recover valid data if another entry is malformed.
    #[cfg(any(
        feature = "sms",
        feature = "call",
        feature = "verify",
        feature = "customers"
    ))]
    pub(crate) async fn call_batch<T>(
        &self,
        module: &str,
        method: &'static str,
        params: Vec<(&'static str, String)>,
        decode: impl FnOnce(Vec<&RawValue>) -> Result<T>,
    ) -> Result<T> {
        let response = self.fetch(Verb::Post, module, method, params).await?;
        let rows = match response.envelope()?.entries {
            None => Vec::new(),
            Some(raw) if is_json_array(raw.get()) => {
                serde_json::from_str::<crate::de::BoundedList<&RawValue>>(raw.get())
                    .map_err(|source| response.decode_error(source))?
                    .0
            }
            Some(raw) => vec![raw],
        };
        decode(rows)
    }

    /// A list query can legitimately be empty. A send requires a receipt.
    #[cfg(any(feature = "sms", feature = "call", feature = "verify"))]
    pub(crate) async fn call_send(
        &self,
        module: &str,
        method: &'static str,
        params: Vec<(&'static str, String)>,
        expected: usize,
    ) -> Result<Vec<crate::Message>> {
        self.reserve_sends(expected)?;
        self.call_batch(module, method, params, |rows| {
            let mut messages = Vec::with_capacity(expected);
            if rows.len() == expected {
                for raw in &rows {
                    let Ok(Object(message)) =
                        serde_json::from_str::<Object<crate::Message>>(raw.get())
                    else {
                        break;
                    };
                    if message.message_id <= 0 {
                        break;
                    }
                    messages.push(message);
                }
                if messages.len() == expected {
                    return Ok(messages);
                }
            }

            // Recover only IDs on the error path, even if an unrelated field
            // in a receipt is invalid. Never include these IDs in log output.
            #[derive(Deserialize)]
            struct Receipt {
                #[serde(deserialize_with = "crate::de::lenient_i64")]
                messageid: i64,
            }
            let message_ids = rows
                .into_iter()
                .filter_map(|row| serde_json::from_str::<Object<Receipt>>(row.get()).ok())
                .map(|record| record.0.messageid)
                .filter(|&id| id > 0)
                .collect();
            Err(Error::UnconfirmedSend {
                method,
                message_ids,
            })
        })
        .await
    }

    /// Runs a request whose `entries` is a single object.
    #[cfg(any(
        feature = "sms",
        feature = "verify",
        feature = "account",
        feature = "customers",
        feature = "line",
        feature = "media",
        feature = "utils"
    ))]
    pub(crate) async fn call_one<T: DeserializeOwned>(
        &self,
        verb: Verb,
        module: &str,
        method: &'static str,
        params: Vec<(&'static str, String)>,
    ) -> Result<T> {
        let response = self.fetch(verb, module, method, params).await?;
        let envelope = response.envelope()?;
        let result = response.decode_single(method, envelope.entries);
        // Only a successful HTTP and API response can yield a recoverable key.
        // Reuse the same single-record checks to reject ambiguous arrays.
        #[cfg(feature = "customers")]
        if module == "client"
            && matches!(result, Err(Error::Decode { .. }))
            && let Ok(key) = response
                .decode_single::<crate::customers::RecoveredCustomerKey>(method, envelope.entries)
        {
            return Err(Error::IncompleteCustomer { method, key });
        }
        result
    }

    /// Runs a request whose payload is not needed, only its success.
    #[cfg(feature = "verify")]
    pub(crate) async fn call_discard(
        &self,
        verb: Verb,
        module: &str,
        method: &str,
        params: Vec<(&'static str, String)>,
    ) -> Result<()> {
        let response = self.fetch(verb, module, method, params).await?;
        response.envelope().map(|_| ())
    }

    /// Runs a paginated request, pairing the records with the `metadata`
    /// counters needed to fetch the next page.
    #[cfg(any(feature = "sms", feature = "verify", feature = "line"))]
    pub(crate) async fn call_page<T: DeserializeOwned>(
        &self,
        verb: Verb,
        module: &str,
        method: &str,
        params: Vec<(&'static str, String)>,
    ) -> Result<Page<T>> {
        let response = self.fetch(verb, module, method, params).await?;
        let envelope = response.envelope()?;

        let items: Vec<T> = match envelope.entries {
            None => Vec::new(),
            Some(raw) => response.decode_list(raw)?,
        };

        let meta: PageMeta = match envelope.metadata {
            Some(raw) => {
                serde_json::from_str::<Object<PageMeta>>(raw.get())
                    .map_err(|source| response.decode_error(source))?
                    .0
            }
            // Absent metadata is not an error: it just means one page.
            None => {
                let counted = i64::try_from(items.len()).unwrap_or(i64::MAX);
                PageMeta {
                    total_count: counted,
                    current_page: 1,
                    total_pages: 1,
                    page_size: counted,
                }
            }
        };

        Ok(meta.into_page(items))
    }

    /// Uploads a file as `multipart/form-data`, returning the decoded entry.
    #[cfg(feature = "media")]
    pub(crate) async fn call_upload<T: DeserializeOwned>(
        &self,
        module: &str,
        method: &str,
        part_name: &'static str,
        part: reqwest::multipart::Part,
    ) -> Result<T> {
        let url = self.endpoint(module, method);
        let form = reqwest::multipart::Form::new().part(part_name, part);

        let response = self
            .inner
            .http
            .post(&url)
            .header(reqwest::header::CACHE_CONTROL, "no-store")
            .multipart(form)
            .send()
            .await
            .map_err(Error::transport)?;
        let response = self.read_response(response, Diagnostics::Standard).await?;
        let envelope = response.envelope()?;
        response.decode_single(method, envelope.entries)
    }

    /// Builds the URL for one endpoint.
    fn endpoint(&self, module: &str, method: &str) -> String {
        format!(
            "{}/{}/{module}/{method}.json",
            self.inner.base_url,
            self.api_key()
        )
    }

    /// Sends one request and reads its body.
    async fn fetch(
        &self,
        verb: Verb,
        module: &str,
        method: &str,
        params: Vec<(&'static str, String)>,
    ) -> Result<Response<'_>> {
        let url = self.endpoint(module, method);
        let http = &self.inner.http;
        let mut params = params;
        let mut budget = MAX_FORM_INPUT_BYTES;
        for (_, value) in &params {
            budget = budget
                .checked_sub(value.len())
                .ok_or_else(|| Error::invalid("parameters", "combined form input exceeds 8 MiB"))?;
        }

        // POST carries a form body, which is where message text belongs:
        // Persian text and long messages do not survive a query string
        // reliably. GET and DELETE are used only where Kavenegar documents
        // that verb, and their parameters are short identifiers.
        let request = match verb {
            Verb::Post => http.post(&url).form(&params),
            Verb::Get => http.get(&url).query(&params),
            Verb::Delete => http.delete(&url).query(&params),
        };
        // Treat all verification responses as sensitive, even if a provider
        // changes how it echoes a token (encoding, normalization, partial text).
        let diagnostics = match module {
            "client" => Diagnostics::Customer,
            "verify" => Diagnostics::Verification,
            _ => Diagnostics::Standard,
        };
        for (_, value) in &mut params {
            value.zeroize();
        }
        drop(params);
        let response = request
            .header(reqwest::header::CACHE_CONTROL, "no-store")
            .send()
            .await
            .map_err(Error::transport)?;
        self.read_response(response, diagnostics).await
    }

    /// Reads a response body, refusing to buffer more than [`MAX_RESPONSE_BYTES`].
    ///
    /// A compromised or misbehaving endpoint should not be able to exhaust the
    /// caller's memory, so the length is enforced while streaming rather than
    /// trusting `Content-Length`.
    async fn read_response(
        &self,
        mut response: reqwest::Response,
        diagnostics: Diagnostics,
    ) -> Result<Response<'_>> {
        let too_large = || Error::ResponseTooLarge {
            limit: MAX_RESPONSE_BYTES,
        };

        let status = response.status();
        let declared = response.content_length();
        if declared.is_some_and(|n| n > MAX_RESPONSE_BYTES as u64) {
            return Err(too_large());
        }

        // Kavenegar declares the length, so this is usually one allocation.
        let capacity = declared.and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
        let mut buf: Vec<u8> = Vec::with_capacity(capacity);
        while let Some(chunk) = response.chunk().await.map_err(Error::transport)? {
            if chunk.len() > MAX_RESPONSE_BYTES - buf.len() {
                return Err(too_large());
            }
            buf.extend_from_slice(&chunk);
        }

        let body = String::from_utf8(buf).map_err(|_| {
            if status.is_success() {
                Error::InvalidUtf8
            } else {
                Error::UnexpectedStatus {
                    status: status.as_u16(),
                    body: String::new(),
                }
            }
        })?;
        Ok(Response {
            client: self,
            status,
            body: Zeroizing::new(body),
            diagnostics,
        })
    }
}

/// Never retain a list of credentials for response redaction.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Diagnostics {
    Standard,
    Verification,
    Customer,
}

/// Each response carries its own diagnostic policy.
struct Response<'a> {
    client: &'a Kavenegar,
    status: reqwest::StatusCode,
    body: Zeroizing<String>,
    diagnostics: Diagnostics,
}

impl Response<'_> {
    fn diagnostic_body(&self) -> String {
        if self.diagnostics == Diagnostics::Standard && self.client.inner.diagnostic_bodies {
            truncate(redact(&self.body, self.client.api_key()))
        } else {
            String::new()
        }
    }

    fn unexpected_status(&self) -> Error {
        Error::UnexpectedStatus {
            status: self.status.as_u16(),
            body: self.diagnostic_body(),
        }
    }

    /// Require both HTTP and API success. Preserve real API failures even
    /// when the server also reports a non-2xx HTTP status.
    fn envelope(&self) -> Result<Envelope<'_>> {
        let Object(envelope): Object<Envelope<'_>> = match serde_json::from_str(&self.body) {
            Ok(envelope) => envelope,
            Err(_) if !self.status.is_success() => return Err(self.unexpected_status()),
            Err(source) => return Err(self.decode_error(source)),
        };

        let api_status = ApiStatus::from(envelope.ret.0.status);
        if !api_status.is_success() {
            let message = match self.diagnostics {
                Diagnostics::Customer => "",
                Diagnostics::Verification => "[REDACTED]",
                Diagnostics::Standard => redact(
                    envelope.ret.0.message.as_deref().unwrap_or_default(),
                    self.client.api_key(),
                ),
            };
            return Err(ApiError::new(api_status, message).into());
        }
        if !self.status.is_success() {
            return Err(self.unexpected_status());
        }
        Ok(envelope)
    }

    /// Decodes an `entries` value holding a list. A bare object, which some
    /// endpoints send for a single result, becomes a one-element list.
    #[cfg(any(feature = "sms", feature = "verify", feature = "line"))]
    fn decode_list<T: DeserializeOwned>(&self, raw: &RawValue) -> Result<Vec<T>> {
        let json = raw.get();
        if is_json_array(json) {
            serde_json::from_str::<crate::de::BoundedList<Object<T>>>(json)
                .map(|records| records.0.into_iter().map(|record| record.0).collect())
                .map_err(|source| self.decode_error(source))
        } else {
            serde_json::from_str(json)
                .map(|one| vec![one])
                .map_err(|source| self.decode_error(source))
        }
    }

    /// Decodes an `entries` value that should hold exactly one record.
    ///
    /// Some endpoints send that record as a bare object and others wrap it in
    /// a one-element array, so both are accepted.
    #[cfg(any(
        feature = "sms",
        feature = "verify",
        feature = "account",
        feature = "customers",
        feature = "line",
        feature = "media",
        feature = "utils"
    ))]
    fn decode_single<T: DeserializeOwned>(
        &self,
        method: &str,
        entries: Option<&RawValue>,
    ) -> Result<T> {
        let Some(raw) = entries else {
            return Err(Error::MissingEntries {
                method: method.to_owned(),
                body: self.diagnostic_body(),
            });
        };
        let json = raw.get();
        if is_json_array(json) {
            // A fixed-size array rejects additional records without allocating
            // an unbounded Vec or falling back to tuple deserialization.
            let [Object(item)]: [Object<T>; 1] =
                serde_json::from_str(json).map_err(|source| self.decode_error(source))?;
            return Ok(item);
        }
        serde_json::from_str(json).map_err(|source| self.decode_error(source))
    }

    fn decode_error(&self, source: serde_json::Error) -> Error {
        // serde's type errors can embed the rejected value, including in
        // source() chains. Keep the line and column for diagnostics.
        let source = if source.is_data() {
            serde::de::Error::custom(format_args!(
                "invalid response value at line {} column {}",
                source.line(),
                source.column()
            ))
        } else {
            source
        };
        Error::Decode {
            source,
            body: self.diagnostic_body(),
        }
    }
}

impl std::fmt::Debug for Kavenegar {
    /// Redacts the API key, so a client in a log or a panic message never
    /// leaks the credential.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Kavenegar")
            .field("custom_base_url", &(self.base_url() != DEFAULT_BASE_URL))
            .field("api_key", &"<redacted>")
            .finish()
    }
}

/// The HTTP verb an endpoint is called with.
///
/// Kavenegar's older endpoints accept GET or POST interchangeably; the newer
/// ones (`line/blocked/*`, `media/*`, reading `account/config`) document one
/// specific verb, and that verb is used for them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verb {
    #[cfg_attr(
        not(any(feature = "account", feature = "line", feature = "media")),
        allow(dead_code)
    )]
    Get,
    // `media` alone posts only through the multipart upload path.
    #[cfg_attr(
        not(any(
            feature = "sms",
            feature = "verify",
            feature = "call",
            feature = "account",
            feature = "customers",
            feature = "line",
            feature = "utils"
        )),
        allow(dead_code)
    )]
    Post,
    #[cfg_attr(not(any(feature = "line", feature = "media")), allow(dead_code))]
    Delete,
}

/// Whether a raw JSON value is an array. `RawValue` holds no surrounding
/// whitespace, so the first byte decides.
#[cfg(any(
    feature = "sms",
    feature = "verify",
    feature = "call",
    feature = "account",
    feature = "customers",
    feature = "line",
    feature = "media",
    feature = "utils"
))]
fn is_json_array(json: &str) -> bool {
    json.trim_start().starts_with('[')
}

/// The response envelope every Kavenegar endpoint wraps its payload in.
///
/// `entries` and `metadata` stay as unparsed slices of the body until the
/// caller knows what type they hold. A JSON `null` reads as `None`.
#[derive(Deserialize)]
struct Envelope<'a> {
    #[serde(rename = "return")]
    ret: Object<ReturnBlock>,
    #[serde(default, borrow)]
    #[cfg_attr(
        not(any(
            feature = "sms",
            feature = "verify",
            feature = "call",
            feature = "account",
            feature = "customers",
            feature = "line",
            feature = "media",
            feature = "utils"
        )),
        allow(dead_code)
    )]
    entries: Option<&'a RawValue>,
    #[serde(default, borrow)]
    #[cfg_attr(
        not(any(feature = "sms", feature = "verify", feature = "line")),
        allow(dead_code)
    )]
    metadata: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct ReturnBlock {
    #[serde(deserialize_with = "return_status")]
    status: i32,
    #[serde(default)]
    message: Option<String>,
}

fn return_status<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<i32, D::Error> {
    crate::de::optional_i64(d)?
        .and_then(|code| i32::try_from(code).ok())
        .ok_or_else(|| serde::de::Error::custom("expected an API status code"))
}

/// Caps a body kept for diagnostics, so an unexpected megabyte of HTML does
/// not end up in an error message.
fn truncate(body: &str) -> String {
    const LIMIT: usize = 2048;
    if body.len() <= LIMIT {
        return body.to_owned();
    }
    let mut end = LIMIT;
    while !body.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}… ({} bytes total)", &body[..end], body.len())
}

/// Builds a [`Kavenegar`] client with non-default settings.
#[must_use = "a builder does nothing until `build` is called"]
pub struct ClientBuilder {
    #[cfg(any(feature = "sms", feature = "verify", feature = "call"))]
    send_limit: Option<(usize, Duration)>,
    api_key: Zeroizing<String>,
    base_url: String,
    timeout: Option<Duration>,
    http: Option<reqwest::Client>,
    diagnostic_bodies: bool,
}

impl std::fmt::Debug for ClientBuilder {
    /// Redacts the API key, matching [`Kavenegar`]'s own `Debug`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClientBuilder")
            .field("custom_base_url", &(self.base_url != DEFAULT_BASE_URL))
            .field("timeout", &self.timeout)
            .field("custom_http_client", &self.http.is_some())
            .field("api_key", &"<redacted>")
            .finish()
    }
}

impl ClientBuilder {
    /// Caps attempted SMS, OTP and voice recipients per fixed time window.
    /// No limit by default. The counter is shared by clones of this client.
    /// A request counts even if the outcome is uncertain. This is a local
    /// guard, independent of message parts, fallback calls and account charges.
    /// Rebuilding the client resets the window. Enforce distributed limits
    /// and per-user authorization in the application.
    #[cfg(any(feature = "sms", feature = "verify", feature = "call"))]
    pub fn send_limit(mut self, recipients: usize, period: Duration) -> Self {
        self.send_limit = Some((recipients, period));
        self
    }

    /// Sets the total request timeout. Defaults to 30 seconds.
    ///
    /// Ignored when [`ClientBuilder::http_client`] supplies a client, since
    /// that client carries its own configuration.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    /// Removes the request timeout entirely.
    pub fn no_timeout(mut self) -> Self {
        self.timeout = None;
        self
    }

    /// Points the client at a different API root, without the trailing slash.
    ///
    /// Useful for a mock server in tests, or a corporate proxy.
    pub fn base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into();
        self
    }

    /// Enables bounded response excerpts on errors. Off by default.
    ///
    /// Excerpts can contain personal data, including message contents.
    /// Keep them out of logs and public reports. Verification and customer
    /// administration requests always omit excerpts.
    pub fn diagnostic_bodies(mut self, enabled: bool) -> Self {
        self.diagnostic_bodies = enabled;
        self
    }

    /// Supplies a pre-configured [`reqwest::Client`], so the connection pool,
    /// proxy and TLS settings can be shared with the rest of your application.
    ///
    /// # Security
    ///
    /// That client is used as-is, so the protections this crate sets on its
    /// own client do not apply to it. In particular, `reqwest` follows
    /// redirects by default, and a redirect hands the request path — which
    /// contains the API key — to whatever host it names. Build yours with
    /// `.redirect(reqwest::redirect::Policy::none())` and
    /// `.retry(reqwest::retry::never())`.
    pub fn http_client(mut self, http: reqwest::Client) -> Self {
        self.http = Some(http);
        self
    }

    /// Builds the client.
    ///
    /// Surrounding whitespace on the API key, such as the trailing newline of
    /// a secrets file, is removed first.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidParameter`] if the API key is empty or holds a
    /// character that would change the request URL — inner whitespace, `/`,
    /// `?`, `#` or `%` — or if the base URL is not HTTPS. Returns
    /// [`Error::MissingTlsBackend`] for built-in HTTPS without TLS support, or
    /// [`Error::Http`] if the TLS backend fails to initialise.
    pub fn build(self) -> Result<Kavenegar> {
        let api_key = Zeroizing::new(self.api_key.trim().to_owned());
        crate::check::api_key("api_key", &api_key)?;

        let base_url = check_base_url(&self.base_url)?;
        let https = base_url.scheme() == "https";
        if https
            && self.http.is_none()
            && !cfg!(any(feature = "rustls-tls", feature = "native-tls"))
        {
            return Err(Error::MissingTlsBackend);
        }
        let base_url = base_url.as_str().trim_end_matches('/').to_owned();

        let http = match self.http {
            Some(http) => http,
            None => {
                let mut builder = reqwest::Client::builder()
                    .user_agent("kavenegar-rs")
                    .referer(false)
                    // Cargo features can enable decompression indirectly. Keep the
                    // byte ceiling independent of the application's feature set.
                    .no_gzip()
                    .no_brotli()
                    .no_deflate()
                    .no_zstd()
                    // The API key travels in the URL path, so a redirect would
                    // hand it to whatever host the `Location` header names.
                    .redirect(reqwest::redirect::Policy::none())
                    // Sending messages and transferring credit have side effects.
                    .retry(reqwest::retry::never())
                    // Bound the handshake separately: without this, an
                    // unreachable host holds the request for the full timeout.
                    .connect_timeout(Duration::from_secs(10))
                    // Defence in depth behind `check_base_url`: once the root
                    // is HTTPS, no request from this client can go out in
                    // clear text.
                    .https_only(https);
                // Even a loopback request can leave the machine via HTTP_PROXY.
                if !https {
                    builder = builder.no_proxy();
                }
                // rustls already refuses anything older, but a platform TLS
                // stack may still offer TLS 1.0 and 1.1.
                #[cfg(any(feature = "rustls-tls", feature = "native-tls"))]
                {
                    builder = builder.tls_version_min(reqwest::tls::Version::TLS_1_2);
                }
                if let Some(timeout) = self.timeout {
                    builder = builder.timeout(timeout);
                }
                builder.build().map_err(Error::transport)?
            }
        };

        Ok(Kavenegar {
            inner: Arc::new(Inner {
                #[cfg(any(feature = "sms", feature = "verify", feature = "call"))]
                send_limit: self.send_limit.map(SendLimit::new).transpose()?,
                api_key,
                base_url,
                http,
                diagnostic_bodies: self.diagnostic_bodies,
            }),
        })
    }
}

/// Rejects a base URL that would put the API key on the wire in clear text.
///
/// Plain HTTP is allowed only for loopback, so the stub servers used in tests
/// keep working while a real deployment cannot silently downgrade.
fn check_base_url(base_url: &str) -> Result<url::Url> {
    if base_url.contains(['\\', ' ']) || base_url.contains(char::is_control) {
        return Err(Error::invalid(
            "base_url",
            "must not contain spaces, controls or backslashes",
        ));
    }
    let Some((scheme, rest)) = base_url.split_once("://") else {
        return Err(Error::invalid("base_url", "expected an absolute HTTPS URL"));
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if !(scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
        || authority.is_empty()
        || authority.contains(['@', '%'])
    {
        return Err(Error::invalid(
            "base_url",
            "expected an unambiguous HTTP(S) origin",
        ));
    }
    let url = url::Url::parse(base_url)
        .map_err(|e| Error::invalid("base_url", format!("not a valid URL: {e}")))?;

    if !url.username().is_empty() || url.password().is_some() {
        return Err(Error::invalid("base_url", "must not contain credentials"));
    }
    // Endpoint paths are appended to the base URL as text, so a query or
    // fragment would swallow them.
    if url.query().is_some() || url.fragment().is_some() {
        return Err(Error::invalid(
            "base_url",
            "must not contain a query string or fragment",
        ));
    }

    let loopback = match url.host() {
        Some(url::Host::Domain("localhost")) => true,
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        _ => false,
    };

    match url.scheme() {
        "https" => Ok(url),
        "http" if loopback => Ok(url),
        "http" => Err(Error::invalid(
            "base_url",
            "refusing plain HTTP to a non-loopback host: the API key travels \
             in the URL path and would be sent in clear text",
        )),
        _ => Err(Error::invalid("base_url", "expected an HTTPS URL")),
    }
}

#[cfg(all(
    test,
    any(
        feature = "sms",
        feature = "verify",
        feature = "call",
        feature = "account"
    )
))]
pub(crate) fn local_test_client() -> Kavenegar {
    Kavenegar::builder("test-key")
        .base_url("http://127.0.0.1")
        .build()
        .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(any(feature = "sms", feature = "verify", feature = "call"))]
    #[test]
    fn send_limit_resets_at_a_window_boundary() {
        let limit = SendLimit::new((1, Duration::from_secs(60))).unwrap();
        limit.reserve(1).unwrap();
        assert!(limit.reserve(1).is_err());
        limit.window.lock().unwrap().0 -= limit.period;
        limit.reserve(1).unwrap();
    }

    #[cfg(not(any(feature = "rustls-tls", feature = "native-tls")))]
    #[test]
    fn https_without_a_backend_has_a_configuration_error() {
        let error = Kavenegar::builder("key").build().unwrap_err();
        assert!(matches!(error, Error::MissingTlsBackend));
        assert!(!error.is_retryable());
        assert!(error.to_string().contains("rustls-tls"));
        assert!(
            Kavenegar::builder("key")
                .base_url("http://localhost")
                .build()
                .is_ok()
        );
    }

    #[test]
    fn empty_api_key_is_rejected() {
        let err = Kavenegar::builder("   ").build().unwrap_err();
        assert!(matches!(
            err,
            Error::InvalidParameter {
                parameter: "api_key",
                ..
            }
        ));
    }

    #[test]
    fn surrounding_whitespace_on_the_key_is_trimmed() {
        let client = Kavenegar::builder("  abc123\n")
            .base_url("http://127.0.0.1")
            .build()
            .unwrap();
        assert_eq!(client.api_key(), "abc123");
        assert!(Kavenegar::builder("abc 123").build().is_err());
    }

    #[test]
    fn a_base_url_with_a_query_is_refused() {
        assert!(
            Kavenegar::builder("k")
                .base_url("https://api.kavenegar.com/v1?x=1")
                .build()
                .is_err()
        );
    }

    #[test]
    fn base_url_loses_its_trailing_slash() {
        let client = Kavenegar::builder("k")
            .base_url("http://localhost:1234/")
            .build()
            .unwrap();
        assert_eq!(client.base_url(), "http://localhost:1234");
    }

    #[test]
    fn debug_never_prints_the_api_key() {
        let client = Kavenegar::builder("super-secret-key")
            .base_url("http://127.0.0.1")
            .build()
            .unwrap();
        let rendered = format!("{client:?}");
        assert!(!rendered.contains("super-secret-key"));
        assert!(rendered.contains("redacted"));
    }

    #[test]
    fn truncate_keeps_short_bodies_and_caps_long_ones() {
        assert_eq!(truncate("hello"), "hello");
        let long = "ب".repeat(4000);
        let capped = truncate(&long);
        assert!(capped.len() < long.len());
        assert!(capped.contains("bytes total"));
    }
}
