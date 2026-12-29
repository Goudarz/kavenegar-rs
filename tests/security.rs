//! Security properties that must not regress.
//!
//! Kavenegar authenticates by putting the API key in the URL path. That single
//! design fact drives most of what is asserted here: anything that could carry
//! a URL off the happy path — an error message, a redirect, a downgraded
//! scheme — is a place the credential could escape.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use std::sync::{Arc, Mutex};

use kavenegar::{Error, Kavenegar};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const KEY: &str = "SECRETKEY0123456789abcdef";

/// A stub that replies with whatever raw HTTP the test hands it.
async fn raw_server(response: impl Into<Vec<u8>>) -> (String, Arc<Mutex<Vec<String>>>) {
    let response: Arc<Vec<u8>> = Arc::new(response.into());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&seen);

    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut buf = [0u8; 2048];
            let n = socket.read(&mut buf).await.unwrap_or(0);
            recorded
                .lock()
                .unwrap()
                .push(String::from_utf8_lossy(&buf[..n]).into_owned());
            let _ = socket.write_all(&response).await;
            let _ = socket.shutdown().await;
        }
    });

    (format!("http://{addr}"), seen)
}

/// Wraps a body in a well-formed HTTP/1.1 response.
fn http_response(status_line: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn client_for(base: &str) -> Kavenegar {
    Kavenegar::builder(KEY).base_url(base).build().unwrap()
}

/// Renders an error every way an application might, including its full source
/// chain, so nothing can hide a leak behind a formatting choice.
fn render_every_way(err: &Error) -> String {
    let mut out = format!("{err} {err:?}");
    let mut source: Option<&dyn std::error::Error> = std::error::Error::source(err);
    while let Some(e) = source {
        out.push_str(&format!(" {e} {e:?}"));
        source = e.source();
    }
    out
}

/// The key must not appear in a transport error, in any of its forms.
///
/// `reqwest` embeds the request URL in its own error messages, so passing that
/// error through would put the credential into every log line that formats it.
#[tokio::test]
async fn a_transport_error_never_carries_the_api_key() {
    // Port 9 (discard) refuses connections, giving a guaranteed transport error.
    let client = client_for("http://127.0.0.1:9");
    let err = client.sms().send(["09120000000"], "x").await.unwrap_err();

    let rendered = render_every_way(&err);
    assert!(!rendered.contains(KEY), "api key leaked: {rendered}");
}

/// The key must not survive into an error raised from a response body either.
#[tokio::test]
async fn a_decode_error_never_carries_the_api_key() {
    // A body that echoes the key back, which a hostile endpoint could do.
    let body = format!(r#"{{"nope":"{KEY}"}}"#);
    let (base, _) = raw_server(http_response("200 OK", &body)).await;

    let err = client_for(&base)
        .sms()
        .send(["09120000000"], "x")
        .await
        .unwrap_err();

    let rendered = render_every_way(&err);
    assert!(!rendered.contains(KEY), "api key leaked: {rendered}");
    assert!(matches!(err, Error::Decode { body, .. } if body.is_empty()));
}

/// A redirect must not be followed: the key is in the path, so the `Location`
/// host would receive it.
#[tokio::test]
async fn redirects_are_not_followed() {
    let (base, seen) = raw_server(
        "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:9/stolen\r\n\
         Content-Length: 0\r\nConnection: close\r\n\r\n",
    )
    .await;

    let err = client_for(&base)
        .sms()
        .send(["09120000000"], "x")
        .await
        .unwrap_err();

    // One request only — the redirect was not chased.
    assert_eq!(seen.lock().unwrap().len(), 1);
    assert!(
        matches!(err, Error::UnexpectedStatus { status: 302, .. }),
        "expected the redirect to surface as a status, got {err:?}"
    );
}

/// Plain HTTP to a remote host would put the key on the wire in clear text.
#[test]
fn plain_http_to_a_remote_host_is_refused() {
    let err = Kavenegar::builder(KEY)
        .base_url("http://api.kavenegar.com/v1")
        .build()
        .unwrap_err();

    assert!(
        matches!(
            err,
            Error::InvalidParameter {
                parameter: "base_url",
                ..
            }
        ),
        "got {err:?}"
    );
}

#[test]
fn https_needs_a_backend_and_loopback_remains_available() {
    #[cfg(any(feature = "native-tls", feature = "rustls-tls"))]
    assert!(
        Kavenegar::builder(KEY)
            .base_url("https://api.kavenegar.com/v1")
            .build()
            .is_ok()
    );
    #[cfg(not(any(feature = "native-tls", feature = "rustls-tls")))]
    assert!(matches!(
        Kavenegar::builder(KEY).build(),
        Err(Error::MissingTlsBackend)
    ));
    // Loopback stays usable so tests and local mocks work.
    for local in [
        "http://127.0.0.1:8080",
        "http://localhost:3000",
        "http://[::1]:9000",
    ] {
        assert!(
            Kavenegar::builder(KEY).base_url(local).build().is_ok(),
            "{local} should be allowed"
        );
    }
}

#[test]
fn a_non_http_scheme_is_refused() {
    for bad in ["ftp://example.com", "file:///etc/passwd", "not a url"] {
        assert!(
            Kavenegar::builder(KEY).base_url(bad).build().is_err(),
            "{bad} should be refused"
        );
    }
}

/// An oversized body must be refused rather than buffered into memory.
#[tokio::test]
async fn an_oversized_response_body_is_refused() {
    // Claims a gigabyte, so the length check trips before anything is read.
    let (base, _) =
        raw_server("HTTP/1.1 200 OK\r\nContent-Length: 1073741824\r\nConnection: close\r\n\r\n")
            .await;

    let err = client_for(&base)
        .sms()
        .send(["09120000000"], "x")
        .await
        .unwrap_err();

    assert!(
        matches!(err, Error::ResponseTooLarge { .. }),
        "expected a size refusal, got {err:?}"
    );
}

/// A chunked body has no declared length, so only the streaming cap can stop
/// it. This is the case that could actually exhaust memory.
#[tokio::test]
async fn an_unbounded_chunked_body_is_capped_while_streaming() {
    const CHUNK: usize = 64 * 1024;

    let mut response =
        String::from("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n");
    let payload = "x".repeat(CHUNK);
    // Comfortably past the 8 MiB ceiling.
    for _ in 0..160 {
        response.push_str(&format!("{CHUNK:x}\r\n{payload}\r\n"));
    }
    response.push_str("0\r\n\r\n");

    let (base, _) = raw_server(response).await;
    let err = client_for(&base)
        .sms()
        .send(["09120000000"], "x")
        .await
        .unwrap_err();

    assert!(
        matches!(err, Error::ResponseTooLarge { .. }),
        "expected the stream to be capped, got {err:?}"
    );
}

/// `Debug` on the client must not print the credential.
#[test]
fn debug_output_redacts_the_key() {
    let client = client_for("http://127.0.0.1");
    let rendered = format!("{client:?}");
    assert!(!rendered.contains(KEY), "{rendered}");

    let builder = Kavenegar::builder(KEY);
    let rendered = format!("{builder:?}");
    assert!(!rendered.contains(KEY), "{rendered}");
}

#[test]
fn base_urls_never_expose_credentials_or_ambiguous_origins() {
    for base in [
        "https://alice:privatepass@example.com/v1",
        "https://privatepass@example.com/",
        "https://example.com/v1?key=privatepass",
        "https://example.com/#privatepass",
        "https://example.com/\nprivatepass",
        "https://example.com\\privatepass",
    ] {
        let builder = Kavenegar::builder(KEY).base_url(base);
        assert!(!format!("{builder:?}").contains("privatepass"));
        let err = builder.build().unwrap_err();
        assert!(!render_every_way(&err).contains("privatepass"));
    }
    #[cfg(any(feature = "native-tls", feature = "rustls-tls"))]
    {
        let c = client_for("HTTPS://EXAMPLE.COM:443/v1/");
        assert_eq!(c.base_url(), "https://example.com/v1");
    }
}

#[tokio::test]
async fn api_messages_are_bounded_and_do_not_reach_logs() {
    let (base, _) = raw_server(http_response(
        "200 OK",
        r#"{"return":{"status":411,"message":"private\ntext\u2028\u2029\u202e\u001b"}}"#,
    ))
    .await;
    let err = client_for(&base).sms().status([1]).await.unwrap_err();
    assert!(!render_every_way(&err).contains("private"));
    let Error::Api(api) = err else {
        panic!("expected API failure")
    };
    assert_eq!(api.message(), "private text    ");
    assert!(!format!("{api:?} {api}").contains("private"));
}

#[tokio::test]
async fn both_short_and_long_keys_are_scrubbed_before_truncation() {
    for key in ["tiny", KEY] {
        let message = format!("{}{key}", "x".repeat(510));
        let body = format!(r#"{{"return":{{"status":403,"message":"{message}"}}}}"#);
        let (base, _) = raw_server(http_response("200 OK", &body)).await;
        let client = Kavenegar::builder(key).base_url(base).build().unwrap();
        let err = client.sms().status([1]).await.unwrap_err();
        let Error::Api(api) = err else {
            panic!("expected API failure")
        };
        assert_eq!(api.message(), "[REDACTED]");

        let body = format!("{}{key}", "x".repeat(2046));
        let (base, _) = raw_server(http_response("503 Unavailable", &body)).await;
        let client = Kavenegar::builder(key)
            .base_url(base)
            .diagnostic_bodies(true)
            .build()
            .unwrap();
        let err = client.sms().status([1]).await.unwrap_err();
        assert!(matches!(err, Error::UnexpectedStatus { body, .. } if body == "[REDACTED]"));
    }
}

#[tokio::test]
async fn serde_source_does_not_quote_any_rejected_value() {
    let body =
        format!(r#"{{"return":{{"status":200}},"entries":[{{"messageid":"{KEY} private"}}]}}"#);
    let (base, _) = raw_server(http_response("200 OK", &body)).await;
    let err = client_for(&base).sms().status([1]).await.unwrap_err();
    let rendered = render_every_way(&err);
    assert!(!rendered.contains(KEY) && !rendered.contains("private"));
    let Error::Decode { source, body } = err else {
        panic!("expected decode failure")
    };
    assert!(source.is_data() && source.line() == 1 && source.column() > 0);
    assert!(body.is_empty());
}

#[tokio::test]
async fn invalid_numbers_are_never_quoted_in_logs() {
    let err = client_for("http://127.0.0.1:9")
        .sms()
        .send(["09123456789\nforged"], "private")
        .await
        .unwrap_err();
    assert!(matches!(err, Error::InvalidParameter { .. }));
    let rendered = render_every_way(&err);
    assert!(!rendered.contains("09123456789") && !rendered.contains("forged"));
    assert!(!rendered.chars().any(char::is_control));
}

#[cfg(feature = "verify")]
#[tokio::test]
async fn otp_and_sub_account_secrets_stay_out_of_diagnostics() {
    for secret in ["456789", "second-token", "child-key"] {
        let body = format!(r#"{{"return":{{"status":431,"message":"bad {secret}"}}}}"#);
        let (base, _) = raw_server(http_response("200 OK", &body)).await;
        let c = client_for(&base);
        let err = if secret == "child-key" {
            c.verify()
                .templates()
                .sub_account_api_key(secret)
                .await
                .unwrap_err()
        } else {
            c.verify()
                .lookup("09123456789", "otp", "456789")
                .token10("second-token")
                .await
                .unwrap_err()
        };
        let Error::Api(api) = err else {
            panic!("expected API failure")
        };
        assert_eq!(api.message(), "[REDACTED]");
    }

    let (base, _) = raw_server(http_response("502 Bad Gateway", "private")).await;
    let c = Kavenegar::builder(KEY)
        .base_url(base)
        .diagnostic_bodies(true)
        .build()
        .unwrap();
    let lookup = c.verify().lookup("09123456789", "otp", "456789");
    assert!(!format!("{lookup:?}").contains("09123456789"));
    for err in [
        lookup.await.unwrap_err(),
        c.verify()
            .templates()
            .sub_account_api_key("child-key")
            .await
            .unwrap_err(),
    ] {
        assert!(matches!(err, Error::UnexpectedStatus { body, .. } if body.is_empty()));
    }
}

#[tokio::test]
async fn optional_diagnostic_excerpts_are_bounded_and_omitted_from_debug() {
    let body = format!("private{}", "ش".repeat(2000));
    let (base, _) = raw_server(http_response("502 Bad Gateway", &body)).await;
    let client = Kavenegar::builder(KEY)
        .base_url(base)
        .diagnostic_bodies(true)
        .build()
        .unwrap();
    let err = client.sms().status([1]).await.unwrap_err();
    assert!(!render_every_way(&err).contains("private"));
    let Error::UnexpectedStatus { body, .. } = err else {
        panic!("expected HTTP failure")
    };
    assert!(body.starts_with("private") && body.len() < 2100);
}

#[test]
fn message_debug_omits_personal_data_but_serialization_preserves_it() {
    let msg: kavenegar::Message = serde_json::from_str(
        r#"{"message":"OTP 456789","receptor":"09123456789","sender":"432100","localid":"private"}"#
    ).unwrap();
    for field in ["456789", "09123456789", "432100", "private"] {
        assert!(!format!("{msg:?}").contains(field));
        assert!(serde_json::to_string(&msg).unwrap().contains(field));
    }
}

#[tokio::test]
async fn invalid_utf8_is_not_silently_replaced() {
    let (base, _) = raw_server(
        b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\nConnection: close\r\n\r\n\xff".to_vec(),
    )
    .await;
    assert!(matches!(
        client_for(&base).sms().status([1]).await,
        Err(Error::InvalidUtf8)
    ));
}

#[tokio::test]
async fn tiny_objects_cannot_expand_into_unbounded_response_lists() {
    let body = format!(
        r#"{{"return":{{"status":200}},"entries":[{}{{}}]}}"#,
        "{},".repeat(kavenegar::client::MAX_RESPONSE_ITEMS)
    );
    let (base, _) = raw_server(http_response("200 OK", &body)).await;
    assert!(matches!(
        client_for(&base).sms().status([1]).await,
        Err(Error::Decode { .. })
    ));
}

#[cfg(feature = "customers")]
#[tokio::test]
async fn customer_secrets_never_appear_in_diagnostics_even_on_parameterless_requests() {
    for (status, body) in [
        ("502 Bad Gateway", "private-replacement"),
        (
            "200 OK",
            r#"{"return":{"status":200},"entries":{"apikey":"private-replacement","remaincredit":null}}"#,
        ),
        (
            "200 OK",
            r#"{"return":{"status":503,"message":"private-replacement"}}"#,
        ),
    ] {
        let (base, _) = raw_server(http_response(status, body)).await;
        let c = Kavenegar::builder(KEY)
            .base_url(base)
            .diagnostic_bodies(true)
            .build()
            .unwrap();
        for err in [
            c.customers().list().await.unwrap_err(),
            c.customers()
                .renew_key(kavenegar::CustomerId::LocalId("local"))
                .await
                .unwrap_err(),
        ] {
            assert!(!render_every_way(&err).contains("private-replacement"));
            match err {
                Error::Api(api) => {
                    assert_eq!(api.status(), kavenegar::ApiStatus::DuplicateLocalId);
                    assert!(api.message().is_empty());
                    assert!(!api.status().is_retryable());
                }
                Error::Decode { body, .. } | Error::UnexpectedStatus { body, .. } => {
                    assert!(body.is_empty())
                }
                Error::IncompleteCustomer { method, key } => {
                    assert_eq!(method, "renewkey");
                    assert_eq!(key.api_key(), "private-replacement");
                    assert!(!format!("{key:?}").contains("private-replacement"));
                }
                Error::IncompleteCustomerList {
                    customers,
                    invalid_indices,
                    recovered_keys,
                } => {
                    assert_eq!(recovered_keys.len(), 1);
                    assert_eq!(recovered_keys[0].1.api_key(), "private-replacement");
                    assert!(!format!("{recovered_keys:?}").contains("private-replacement"));
                    assert!(customers.is_empty());
                    assert_eq!(invalid_indices, [0]);
                }
                other => panic!("unexpected error {other}"),
            }
        }
    }
}

#[tokio::test]
async fn request_limit_is_atomic_across_clones_and_counts_recipients() {
    use std::time::Duration;
    let (base, seen) = raw_server(http_response(
        "200 OK",
        r#"{"return":{"status":200},"entries":[{"messageid":1},{"messageid":2}]}"#,
    ))
    .await;
    let c = Kavenegar::builder(KEY)
        .base_url(base)
        .send_limit(2, Duration::from_secs(60))
        .build()
        .unwrap();
    let another = c.clone();
    // An invalid local parameter never consumes a reservation.
    assert!(matches!(
        c.sms().send(["1,2"], "test").await,
        Err(Error::InvalidParameter { .. })
    ));
    let (a, b) = tokio::join!(
        async { c.sms().send(["0912", "0913"], "test").await },
        async {
            another
                .sms()
                .send_array(["0914", "0915"], ["test", "test"])
                .sender("1000")
                .await
        },
    );
    assert!(matches!(
        (a, b),
        (Ok(_), Err(Error::SendLimitExceeded)) | (Err(Error::SendLimitExceeded), Ok(_))
    ));
    #[cfg(feature = "verify")]
    assert!(matches!(
        c.verify().lookup("0912", "Login", "123456").await,
        Err(Error::SendLimitExceeded)
    ));
    #[cfg(feature = "call")]
    assert!(matches!(
        c.call().text_to_speech(["0912"], "test").await,
        Err(Error::SendLimitExceeded)
    ));
    assert_eq!(seen.lock().unwrap().len(), 1);
    // Reconciliation is still possible.
    c.sms().status([1, 2]).await.unwrap();
    assert_eq!(seen.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn an_uncertain_send_does_not_restore_the_reservation() {
    use std::time::Duration;
    assert!(
        Kavenegar::builder(KEY)
            .send_limit(0, Duration::from_secs(60))
            .build()
            .is_err()
    );
    assert!(
        Kavenegar::builder(KEY)
            .send_limit(1, Duration::ZERO)
            .build()
            .is_err()
    );
    let (base, seen) = raw_server(http_response("502 Bad Gateway", "gateway")).await;
    let client = Kavenegar::builder(KEY)
        .base_url(base)
        .send_limit(1, Duration::from_secs(60))
        .build()
        .unwrap();
    assert!(matches!(
        client.sms().send(["0912"], "test").await,
        Err(Error::UnexpectedStatus { .. })
    ));
    let err = client.sms().send(["0912"], "test").await.unwrap_err();
    assert!(matches!(err, Error::SendLimitExceeded));
    assert!(!err.is_retryable());
    assert_eq!(seen.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn all_service_responses_require_object_records() {
    for body in [
        r#"[{"status":200},[{"messageid":1}]]"#,
        r#"{"return":[200,"ok"],"entries":[{"messageid":1}]}"#,
        r#"{"return":{"status":200},"entries":[[1,"private",10,"ok","sender","phone",123,0,"id"]]}"#,
    ] {
        let (base, _) = raw_server(http_response("200 OK", body)).await;
        assert!(matches!(
            client_for(&base).sms().status([1]).await,
            Err(Error::Decode { .. })
        ));
    }
}

#[tokio::test]
async fn standard_requests_discourage_caching_and_omit_referrer_and_version() {
    let (base, seen) = raw_server(http_response(
        "200 OK",
        r#"{"return":{"status":200},"entries":[]}"#,
    ))
    .await;
    client_for(&base).sms().status([1]).await.unwrap();
    let request = seen.lock().unwrap()[0].to_ascii_lowercase();
    assert!(request.contains("\r\ncache-control: no-store\r\n"));
    assert!(request.contains("\r\nuser-agent: kavenegar-rs\r\n"));
    assert!(!request.contains("\r\nreferer:"));
}

#[test]
fn ambiguous_origin_syntax_is_rejected() {
    for url in [
        "https:example.com",
        "https:///example.com",
        "https://@example.com",
        "https://%65xample.com",
        "http:localhost:8000",
        "https:////localhost",
    ] {
        assert!(matches!(
            Kavenegar::builder(KEY).base_url(url).build(),
            Err(Error::InvalidParameter { .. })
        ));
    }
}

#[cfg(feature = "verify")]
#[tokio::test]
async fn verification_messages_stay_private_even_for_partial_echoes() {
    let (base, _) = raw_server(http_response(
        "200 OK",
        r#"{"return":{"status":431,"message":"partial 456"}}"#,
    ))
    .await;
    let err = client_for(&base)
        .verify()
        .lookup("0912", "Login", "123456")
        .await
        .unwrap_err();
    let Error::Api(api) = err else {
        panic!("expected API error")
    };
    assert_eq!(api.message(), "[REDACTED]");
}

#[cfg(all(
    feature = "verify",
    feature = "line",
    feature = "media",
    feature = "account"
))]
#[test]
fn sensitive_builders_and_records_do_not_dump_data() {
    let c = client_for("http://127.0.0.1");
    let account: kavenegar::AccountConfig =
        serde_json::from_str(r#"{"defaultsender":"private"}"#).unwrap();
    let template: kavenegar::Template =
        serde_json::from_str(r#"{"id":7,"textmessage":"private","name":"private"}"#).unwrap();
    let line: kavenegar::BlockedResult = serde_json::from_str(r#"{"receptor":"private"}"#).unwrap();
    let media: kavenegar::Media = serde_json::from_str(r#"{"name":"private"}"#).unwrap();
    let shown = [
        format!("{account:#?} {template:?} {line:?} {media:?}"),
        format!(
            "{:?}",
            c.verify().lookup("0912", "private", "123").tag("private")
        ),
        format!(
            "{:?}",
            c.verify().clone_template("private").from_name("private")
        ),
        format!("{:?}", c.line().blocked("private")),
        format!(
            "{:?}",
            c.sms()
                .send(["0912"], "private")
                .tag("private")
                .policy("private")
                .media_id("private")
        ),
        format!("{:?}", c.sms().receive("private")),
        format!("{:?}", c.sms().inbox_paged("private")),
        format!("{:?}", c.sms().latest_outbox().sender("private")),
    ];
    for text in shown {
        assert!(!text.contains("private") && !text.contains(KEY));
    }
}

#[tokio::test]
async fn non_json_responses_are_rejected_without_format_detection() {
    let (base, seen) = raw_server(http_response("200 OK", "<response>private</response>")).await;
    let err = client_for(&base)
        .sms()
        .send(["0912"], "hi")
        .await
        .unwrap_err();
    assert!(matches!(err, Error::Decode { .. }));
    assert!(!render_every_way(&err).contains("private"));
    assert_eq!(seen.lock().unwrap().len(), 1);
}
