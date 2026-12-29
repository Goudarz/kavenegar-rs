//! Error types returned by this crate.

use std::fmt;

/// Convenient alias for fallible operations in this crate.
pub type Result<T> = std::result::Result<T, Error>;

/// Anything that can go wrong while talking to the Kavenegar API.
///
/// # Logging
///
/// Formatting an error omits response bodies and server-provided messages.
/// Access those fields explicitly only in a protected diagnostic context.
#[derive(thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The API answered, but its `return` envelope carried a failure status.
    #[error(transparent)]
    Api(#[from] ApiError),

    /// The request never produced a usable HTTP response.
    ///
    /// The underlying `reqwest` error is deliberately not exposed: Kavenegar
    /// puts the API key in the URL path, and `reqwest` prints the URL in its
    /// error messages, so passing it through would write the key into any log
    /// that formats this error.
    #[error("http request failed: {0}")]
    Http(TransportError),

    /// The body arrived but could not be decoded into the expected shape.
    ///
    /// The diagnostic body is empty unless explicitly enabled with
    /// [`ClientBuilder::diagnostic_bodies`](crate::ClientBuilder::diagnostic_bodies).
    /// Data errors retain their category and location without rejected values.
    #[error(
        "could not decode the response ({} error at line {}, column {})",
        decode_kind(source),
        source.line(),
        source.column()
    )]
    Decode {
        /// The serde failure, with data values removed.
        #[source]
        source: serde_json::Error,
        /// A bounded diagnostic excerpt, empty by default. May include personal data.
        body: String,
    },

    /// HTTP did not indicate success and no API failure explained it.
    #[error("server returned HTTP {status} without a matching API failure")]
    UnexpectedStatus {
        /// The HTTP status code.
        status: u16,
        /// A bounded diagnostic excerpt, empty by default. May include personal data.
        body: String,
    },

    /// The call succeeded but carried no `entries`, where one was required.
    #[error("`{method}` reported success but returned no entries")]
    MissingEntries {
        /// The endpoint that was called.
        method: String,
        /// A bounded diagnostic excerpt, empty by default. May include personal data.
        body: String,
    },

    /// A block response could not be matched to the requested line and numbers.
    /// Check the line again before acting on any of the unverified results.
    #[cfg(feature = "line")]
    #[error("incomplete or mismatched block list response")]
    IncompleteBlockResults {
        /// Unverified records for reconciliation. Never use these to authorize a send.
        results: Vec<crate::line::BlockedResult>,
    },

    /// The API reported success and returned a valid customer key, but the
    /// full account could not be decoded. Secure the key before reconciling.
    #[cfg(feature = "customers")]
    #[error("incomplete customer response from {method}")]
    IncompleteCustomer {
        /// Customer operation that returned the partial record.
        method: &'static str,
        /// Sensitive key. Access only through its explicit accessor.
        key: crate::customers::RecoveredCustomerKey,
    },

    /// Some accounts could not be decoded. Never treat a partial list as a complete inventory.
    #[cfg(feature = "customers")]
    #[error("incomplete customer list")]
    IncompleteCustomerList {
        /// Valid accounts, in response order. Contains sensitive child keys.
        customers: Vec<crate::customers::Customer>,
        /// Zero-based positions of rejected records in the original response.
        invalid_indices: Vec<usize>,
        /// Valid child keys from rejected rows, paired with their original zero-based indices.
        recovered_keys: Vec<(usize, crate::customers::RecoveredCustomerKey)>,
    },

    /// Upload succeeded according to the provider, but no usable media GUID
    /// was returned. Check the media list before uploading the file again.
    #[cfg(feature = "media")]
    #[error("upload returned no usable media ID")]
    UnconfirmedUpload,

    /// The built-in client was configured for HTTPS without a TLS backend.
    #[error("HTTPS requires the rustls-tls or native-tls feature, or a custom TLS client")]
    MissingTlsBackend,

    /// The local attempt limit for this client has been reached.
    /// No HTTP request was sent for this attempt.
    #[error("local send limit reached")]
    SendLimitExceeded,

    /// The API claimed success without a complete set of usable receipts. The send may
    /// already have taken place. Check delivery before considering a retry.
    #[error("`{method}` returned incomplete or invalid message confirmation")]
    UnconfirmedSend {
        /// Sending operation.
        method: &'static str,
        /// Positive IDs returned by the provider, in response order. There
        /// may be gaps, so do not pair these with recipients by position.
        message_ids: Vec<i64>,
    },

    /// A successful HTTP response contained invalid UTF-8.
    #[error("response is not valid UTF-8")]
    InvalidUtf8,

    /// The response body exceeded the size this client will buffer.
    #[error("response body exceeded the {limit} byte limit")]
    ResponseTooLarge {
        /// The ceiling that was hit, in bytes.
        limit: usize,
    },

    /// A parameter was rejected locally, before any request was sent.
    #[error("invalid parameter `{parameter}`: {reason}")]
    InvalidParameter {
        /// Name of the offending parameter.
        parameter: &'static str,
        /// Why it was rejected.
        reason: String,
    },
}

impl fmt::Debug for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// Names a serde failure without quoting any of the data it was looking at.
fn decode_kind(source: &serde_json::Error) -> &'static str {
    match source.classify() {
        serde_json::error::Category::Io => "I/O",
        serde_json::error::Category::Syntax => "syntax",
        serde_json::error::Category::Data => "type",
        serde_json::error::Category::Eof => "unexpected end of input",
    }
}

impl Error {
    /// Wraps a transport failure, scrubbing the API key from its message.
    pub(crate) fn transport(source: reqwest::Error) -> Self {
        Error::Http(TransportError::new(&source.without_url()))
    }

    pub(crate) fn invalid(parameter: &'static str, reason: impl Into<String>) -> Self {
        Error::InvalidParameter {
            parameter,
            reason: reason.into(),
        }
    }

    /// The API status code, when this error came from the API envelope.
    #[must_use]
    pub fn api_status(&self) -> Option<ApiStatus> {
        match self {
            Error::Api(e) => Some(e.status()),
            _ => None,
        }
    }

    /// Whether retrying the identical request could plausibly succeed.
    ///
    /// Covers transport hiccups and the API's own "busy" and "rate limited"
    /// statuses. Never true for a bad API key, malformed recipients, or any
    /// other problem a retry would reproduce exactly.
    ///
    /// # Retrying a send can send twice
    ///
    /// A timeout means no answer arrived, not that nothing happened:
    /// Kavenegar may already have accepted the message. Retrying `send`,
    /// `send_array`, `lookup` or `text_to_speech` after a timeout can deliver
    /// it twice and charge for both. For `send`, `send_array` and
    /// `text_to_speech`, attach `local_ids` — Kavenegar does not send a
    /// repeated local id again — before retrying; for a one-time password,
    /// prefer issuing a fresh code over resending the old one.
    ///
    /// A retry hint never guarantees idempotence. Reconcile customer changes,
    /// especially credit transfers and key rotations, before any retry.
    #[must_use]
    pub fn is_retryable(&self) -> bool {
        match self {
            Error::Api(e) => e.status().is_retryable(),
            Error::Http(e) => e.is_timeout() || e.is_connect(),
            Error::UnexpectedStatus { status, .. } => matches!(status, 408 | 429 | 500..=599),
            _ => false,
        }
    }
}

/// A transport-level failure, with the request URL stripped out.
///
/// Kavenegar authenticates by putting the API key in the URL path, so any
/// error carrying that URL carries the credential with it. This type keeps the
/// diagnosis — whether the failure was a timeout, a refused connection, a TLS
/// problem — while guaranteeing the key never reaches a log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransportError {
    kind: TransportKind,
    detail: String,
}

/// What went wrong at the transport level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TransportKind {
    /// The connection could not be established.
    Connect,
    /// The request or response exceeded the timeout.
    Timeout,
    /// The connection failed partway through the body.
    Body,
    /// Too many redirects, or a redirect that could not be followed.
    Redirect,
    /// Anything else.
    Other,
}

impl TransportError {
    fn new(source: &reqwest::Error) -> Self {
        let kind = if source.is_timeout() {
            TransportKind::Timeout
        } else if source.is_connect() {
            TransportKind::Connect
        } else if source.is_body() {
            TransportKind::Body
        } else if source.is_redirect() {
            TransportKind::Redirect
        } else {
            TransportKind::Other
        };

        // Custom DNS, proxy and TLS implementations can include full URLs,
        // headers or arbitrary text in source errors. Keep only a fixed diagnosis.
        let detail = match kind {
            TransportKind::Timeout => "request deadline exceeded",
            TransportKind::Connect => "connection or TLS handshake failed",
            TransportKind::Redirect => "redirect rejected",
            TransportKind::Body => "response transfer interrupted",
            TransportKind::Other if source.is_builder() => "invalid HTTP client configuration",
            TransportKind::Other if source.is_decode() => "response decoding failed",
            TransportKind::Other => "HTTP request failed",
        };
        Self {
            kind,
            detail: detail.into(),
        }
    }

    /// What kind of transport failure this was.
    #[must_use]
    pub fn kind(&self) -> TransportKind {
        self.kind
    }

    /// A fixed diagnosis. External transport error strings are discarded.
    #[must_use]
    pub fn detail(&self) -> &str {
        &self.detail
    }

    /// Whether the request timed out.
    #[must_use]
    pub fn is_timeout(&self) -> bool {
        self.kind == TransportKind::Timeout
    }

    /// Whether the connection could not be established.
    #[must_use]
    pub fn is_connect(&self) -> bool {
        self.kind == TransportKind::Connect
    }
}

impl fmt::Display for TransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.detail)
    }
}

impl std::error::Error for TransportError {}

/// Withhold the text if it echoes a secret. Check before truncating, even for
/// short keys. This avoids partial disclosures and unbounded replacement growth.
pub(crate) fn redact<'a>(text: &'a str, secret: &str) -> &'a str {
    if !secret.is_empty() && text.contains(secret) {
        "[REDACTED]"
    } else {
        text
    }
}

const MAX_MESSAGE_CHARS: usize = 512;

/// Makes server-supplied text safe to put in a log line.
///
/// Control characters (newlines that would forge extra log entries, ANSI
/// escapes that would rewrite a terminal) and Unicode direction overrides
/// (which can make text display differently from what it says) become
/// spaces, and the result is capped at `max_chars`.
pub(crate) fn printable(text: &str, max_chars: usize) -> String {
    let mut out: String = text
        .chars()
        .take(max_chars)
        .map(|c| {
            let bidi = matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
            if c.is_control() || bidi { ' ' } else { c }
        })
        .collect();
    if text.chars().nth(max_chars).is_some() {
        out.push('…');
    }
    out
}

/// A failure reported by Kavenegar inside the `return` envelope.
///
/// Kavenegar answers with HTTP 200 more often than not, carrying the real
/// outcome in the body, so this is the error you will match on most.
#[derive(Clone, PartialEq, Eq)]
pub struct ApiError {
    status: ApiStatus,
    message: String,
}

impl ApiError {
    /// Builds an error from a status code and the API's own message.
    pub fn new(status: impl Into<ApiStatus>, message: impl Into<String>) -> Self {
        Self {
            status: status.into(),
            message: printable(&message.into(), MAX_MESSAGE_CHARS),
        }
    }

    /// The status Kavenegar reported.
    #[must_use]
    pub fn status(&self) -> ApiStatus {
        self.status
    }

    /// The numeric status code, including codes this crate does not name.
    #[must_use]
    pub fn code(&self) -> i32 {
        self.status.code()
    }

    /// The bounded, sanitised server message. It can contain personal data.
    /// Always empty for customer administration operations.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Debug for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ApiError")
            .field("status", &self.status)
            .finish_non_exhaustive()
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "kavenegar error {}: {}",
            self.status.code(),
            self.status.describe()
        )
    }
}

impl std::error::Error for ApiError {}

macro_rules! status_codes {
    ($(#[$meta:meta])* $name:ident($number:ty) { $( $variant:ident = $code:literal, $desc:literal; )* }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[non_exhaustive]
        pub enum $name {
            $(
                #[doc = $desc]
                $variant,
            )*
            /// A code this crate does not recognise.
            Other($number),
        }

        impl $name {
            /// The numeric code as sent by the API.
            pub fn code(self) -> $number {
                match self {
                    $( $name::$variant => $code, )*
                    $name::Other(c) => c,
                }
            }

            /// A short English explanation of the code.
            pub fn describe(self) -> &'static str {
                match self {
                    $( $name::$variant => $desc, )*
                    $name::Other(_) => "unrecognised status code",
                }
            }
        }

        impl From<$number> for $name {
            fn from(code: $number) -> Self {
                match code {
                    $( $code => $name::$variant, )*
                    other => $name::Other(other),
                }
            }
        }
    };
}

#[cfg(any(feature = "sms", feature = "verify", feature = "call"))]
pub(crate) use status_codes;

status_codes! {
    /// Status codes carried in the `return.status` field.
    ///
    /// Codes this crate does not name are preserved in [`ApiStatus::Other`],
    /// so a newly introduced server-side code never becomes a decode failure.
    ApiStatus(i32) {
        Ok = 200, "request completed successfully";
        MissingParameters = 400, "the request is missing required parameters";
        AccountInactive = 401, "the account is not active";
        OperationFailed = 402, "the operation could not be completed";
        InvalidApiKey = 403, "the API key is invalid or revoked";
        MethodNotFound = 404, "no such API method";
        MethodNotAllowed = 405, "the method was called with the wrong HTTP verb";
        EmptyParameters = 406, "one or more required parameters were empty";
        AccessDenied = 407, "access denied; the method requires an IP allowlist entry";
        ServerBusy = 409, "the Kavenegar server is temporarily unavailable";
        InvalidReceptor = 411, "the recipient number is invalid";
        InvalidSender = 412, "the sender line is invalid";
        InvalidMessage = 413, "the message is empty or longer than the allowed limit";
        BatchTooLarge = 414, "the batch exceeds the per-call limit";
        IndexOutOfRange = 415, "the start index is beyond the total record count";
        IpMismatch = 416, "the calling IP does not match the allowlist";
        InvalidDate = 417, "the date is malformed or outside the accepted window";
        InsufficientCredit = 418, "the account has insufficient credit";
        ArrayLengthMismatch = 419, "the supplied arrays have differing lengths";
        LinksNotPermitted = 420, "this account may not put links in a message body";
        InvalidCharacters = 422, "the data contains characters that cannot be processed";
        TemplateNotFound = 424, "no approved verification template has that name";
        ServicePlanRequired = 426, "this method requires the advanced service plan";
        LineAccessRequired = 427, "using this line requires an access level to be granted";
        TokenNotDialable = 428, "a voice call cannot read out a non-numeric token";
        IpRateLimited = 429, "too many requests from this IP";
        AccountNotVerified = 430, "the account has not completed identity verification";
        InvalidCodeStructure = 431, "a token contains a newline, space, underscore or separator";
        TokenNotInTemplate = 432, "the token parameter does not appear in the template";
        RecordNotFound = 449, "no matching record was found";
        IpThrottled = 451, "the IP is throttled for exceeding the request limit";
        TestSendOnly = 501, "a trial account may only send to its own owner";
        DuplicateUsername = 502, "the customer username is already in use";
        DuplicateLocalId = 503, "the customer local ID is already in use";
        PricingBelowParent = 504, "the customer tariff is below the parent tariff";
        ParentExpired = 505, "the parent service has expired";
        PricingChangeRestricted = 506, "changing plans requires a balance below 1000 rials";
        DuplicateMobile = 507, "the customer mobile number is already in use";
        DuplicateAutoReplyKey = 601, "the automatic message key is already in use";
        DuplicateTemplateName = 602, "the template name is already in use";
        AutoReplyUnavailable = 603, "automatic replies are unavailable for this line";
        TooManyNumbers = 604, "too many numbers in one call; the limit is 200";
        InvalidTag = 607, "the supplied tag name is invalid";
        InvalidSourceType = 703, "the template source type is invalid";
        InvalidSendMethod = 704, "the template send method is invalid";
        InvalidSendPriority = 705, "the template send priority is invalid";
        InvalidTemplateName = 706, "the template name is invalid";
        InvalidTemplateText = 707, "the template SMS text is invalid";
        InvalidTemplateVoice = 708, "the template voice message is invalid";
        InvalidSwitchTtl = 709, "the template fallback interval is invalid";
        InvalidTemplateToken = 710, "the template token is invalid";
        MediaRequired = 800, "a media file is required for this request";
        MediaInvalid = 801, "the media file is invalid or cannot be processed";
        MediaTooLarge = 802, "the media file exceeds the size limit";
        MediaBadAspectRatio = 803, "the media file's aspect ratio is not allowed";
        MediaTooLong = 804, "the media file's duration exceeds the limit";
        MediaUploadDenied = 805, "this account may not upload media";
        MediaQuotaExceeded = 806, "the media upload quota has been used up";
        MediaDuplicate = 807, "this media file has already been uploaded";
        MediaIdInvalid = 808, "the media identifier is invalid";
        MediaNotFound = 809, "no media file with that identifier exists";
        MediaPendingReview = 810, "the media file is still awaiting moderation";
        MediaRejected = 811, "the media file was rejected by moderation";
        MediaNotAllowedByPolicy = 812, "the selected policy does not permit media";
        MediaLineUnsupported = 813, "only domestic messenger lines can send media";
    }
}

impl ApiStatus {
    /// Whether this code represents success.
    #[must_use]
    pub fn is_success(self) -> bool {
        self == ApiStatus::Ok
    }

    /// Whether retrying the identical request could plausibly succeed.
    #[must_use]
    pub fn is_retryable(self) -> bool {
        matches!(
            self,
            ApiStatus::ServerBusy
                | ApiStatus::IpRateLimited
                | ApiStatus::IpThrottled
                | ApiStatus::OperationFailed
        )
    }
}

impl fmt::Display for ApiStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.code(), self.describe())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_codes_round_trip() {
        assert_eq!(ApiStatus::from(200), ApiStatus::Ok);
        assert_eq!(ApiStatus::from(418), ApiStatus::InsufficientCredit);
        assert_eq!(ApiStatus::InvalidApiKey.code(), 403);
    }

    #[test]
    fn administration_and_template_errors_are_not_http_retry_hints() {
        for code in [449]
            .into_iter()
            .chain(502..=507)
            .chain(601..=603)
            .chain(703..=710)
        {
            let status = ApiStatus::from(code);
            assert!(!matches!(status, ApiStatus::Other(_)));
            assert_eq!(status.code(), code);
            assert!(!status.is_retryable());
        }
    }

    #[test]
    fn the_media_and_account_codes_are_named() {
        // 430 is not in Kavenegar's published table; it turned up only when
        // calling the live API with an unverified account.
        assert_eq!(ApiStatus::from(430), ApiStatus::AccountNotVerified);
        assert_eq!(ApiStatus::from(420), ApiStatus::LinksNotPermitted);
        assert_eq!(ApiStatus::from(427), ApiStatus::LineAccessRequired);
        assert_eq!(ApiStatus::from(604), ApiStatus::TooManyNumbers);

        for code in 800..=813 {
            assert!(
                !matches!(ApiStatus::from(code), ApiStatus::Other(_)),
                "media code {code} should be named"
            );
        }

        // None of them are worth retrying unchanged.
        for code in [420, 427, 430, 604, 800, 809, 813] {
            assert!(!ApiStatus::from(code).is_retryable(), "{code}");
        }
    }

    #[test]
    fn server_text_cannot_forge_log_lines_or_flip_direction() {
        let hostile = "ok\n2026-01-01 ERROR forged\u{1b}[31m\u{202E}evil";
        let clean = printable(hostile, 512);
        assert!(!clean.chars().any(|c| c.is_control()), "{clean:?}");
        assert!(!clean.contains('\u{202E}'));
        assert!(clean.starts_with("ok "));

        let long = "ب".repeat(600);
        let capped = printable(&long, 512);
        assert_eq!(capped.chars().count(), 513);
        assert!(capped.ends_with('…'));
    }

    #[test]
    fn decode_display_does_not_quote_the_rejected_value() {
        #[derive(Debug, serde::Deserialize)]
        struct T {
            #[allow(dead_code)]
            n: i64,
        }
        let source = serde_json::from_str::<T>(r#"{"n":"09121234567 secret-otp"}"#).unwrap_err();
        // serde itself does quote it...
        assert!(source.to_string().contains("secret-otp"));
        let err = Error::Decode {
            source,
            body: String::new(),
        };
        // ...but this crate's Display does not.
        let shown = err.to_string();
        assert!(
            !shown.contains("secret-otp") && !shown.contains("0912"),
            "{shown}"
        );
        assert!(shown.contains("type error"), "{shown}");
    }

    #[test]
    fn unknown_codes_are_preserved() {
        let s = ApiStatus::from(9999);
        assert_eq!(s, ApiStatus::Other(9999));
        assert_eq!(s.code(), 9999);
        assert!(!s.is_success());
    }

    #[test]
    fn only_transient_codes_are_retryable() {
        assert!(ApiStatus::ServerBusy.is_retryable());
        assert!(ApiStatus::IpRateLimited.is_retryable());
        assert!(!ApiStatus::InvalidApiKey.is_retryable());
        assert!(!ApiStatus::InsufficientCredit.is_retryable());
    }
}
