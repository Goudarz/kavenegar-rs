//! End-to-end tests against a stub HTTP server.
//!
//! These cover the parts most likely to break against the real API: the
//! `return` envelope, and the fact that Kavenegar is inconsistent about
//! whether `entries` is an object, an array, or absent entirely.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use std::sync::{Arc, Mutex};

use kavenegar::{ApiStatus, BlockedState, Error, Kavenegar, MessageStatus};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// A one-shot HTTP server that replies with a canned body and records what it
/// was sent.
struct Stub {
    base_url: String,
    requests: Arc<Mutex<Vec<String>>>,
}

impl Stub {
    async fn start(status_line: &'static str, body: &'static str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&requests);

        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let request = read_request(&mut socket).await;
                recorded.lock().unwrap().push(request);

                let response = format!(
                    "HTTP/1.1 {status_line}\r\n\
                     Content-Type: application/json; charset=utf-8\r\n\
                     Content-Length: {}\r\n\
                     Connection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(response.as_bytes()).await;
                let _ = socket.shutdown().await;
            }
        });

        Stub {
            base_url: format!("http://{addr}"),
            requests,
        }
    }

    fn client(&self) -> Kavenegar {
        Kavenegar::builder("test-key")
            .base_url(&self.base_url)
            .build()
            .unwrap()
    }

    fn assert_post(&self, path: &str, expected: &[(&str, &str)]) {
        let request = self.last_request();
        let (headers, body) = request.split_once("\r\n\r\n").unwrap();
        assert!(
            headers.starts_with(&format!("POST /test-key/{path}.json ")),
            "{headers}"
        );
        let mut fields: Vec<_> = url::form_urlencoded::parse(body.as_bytes()).collect();
        fields.sort_unstable();
        let mut expected = expected.to_vec();
        expected.sort_unstable();
        let actual: Vec<_> = fields
            .iter()
            .map(|(k, v)| (k.as_ref(), v.as_ref()))
            .collect();
        assert_eq!(actual, expected);
    }

    fn last_request(&self) -> String {
        self.requests.lock().unwrap().last().cloned().unwrap()
    }
}

/// Reads one full HTTP request, honouring `Content-Length` so a body split
/// across packets does not make the test flaky.
async fn read_request(socket: &mut tokio::net::TcpStream) -> String {
    let mut raw = Vec::new();
    let mut chunk = [0u8; 4096];

    loop {
        let read = socket.read(&mut chunk).await.unwrap_or(0);
        if read == 0 {
            break;
        }
        raw.extend_from_slice(&chunk[..read]);

        let text = String::from_utf8_lossy(&raw);
        let Some(head_end) = text.find("\r\n\r\n") else {
            continue;
        };

        let content_length = text[..head_end]
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.trim()
                    .eq_ignore_ascii_case("content-length")
                    .then(|| value.trim().parse::<usize>().ok())?
            })
            .unwrap_or(0);

        if raw.len() >= head_end + 4 + content_length {
            break;
        }
    }

    String::from_utf8_lossy(&raw).into_owned()
}

#[tokio::test]
async fn send_parses_entries_and_posts_a_form() {
    let stub = Stub::start(
        "200 OK",
        r#"{"return":{"status":200,"message":"تایید شد"},
            "entries":[{"messageid":85463238,"message":"hi","status":1,
                        "statustext":"در صف ارسال","sender":"10004346",
                        "receptor":"09177788155","date":1770000000,"cost":120}]}"#,
    )
    .await;

    let sent = stub
        .client()
        .sms()
        .send(["09177788155"], "hi")
        .sender("10004346")
        .await
        .unwrap();

    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].message_id, 85463238);
    assert_eq!(sent[0].status, MessageStatus::Queued);
    assert_eq!(sent[0].cost, 120);

    let request = stub.last_request();
    assert!(
        request.starts_with("POST /test-key/sms/send.json "),
        "{request}"
    );
    assert!(request.contains("receptor=09177788155"), "{request}");
    assert!(request.contains("sender=10004346"), "{request}");
}

#[tokio::test]
async fn a_failure_status_becomes_an_api_error() {
    let stub = Stub::start(
        "200 OK",
        r#"{"return":{"status":418,"message":"اعتبار شما کافی نیست"},"entries":null}"#,
    )
    .await;

    let err = stub
        .client()
        .sms()
        .send(["09177788155"], "hi")
        .await
        .unwrap_err();

    match err {
        Error::Api(ref e) => {
            assert_eq!(e.status(), ApiStatus::InsufficientCredit);
            assert_eq!(e.message(), "اعتبار شما کافی نیست");
        }
        other => panic!("expected an API error, got {other:?}"),
    }
    // Topping up is the caller's job; retrying the same call cannot help.
    assert!(!err.is_retryable());
}

#[tokio::test]
async fn a_null_entries_list_is_empty_not_an_error() {
    let stub = Stub::start(
        "200 OK",
        r#"{"return":{"status":200,"message":"ok"},"entries":null}"#,
    )
    .await;

    let found = stub.client().sms().latest_outbox().await.unwrap();
    assert!(found.is_empty());
    stub.assert_post("sms/latestoutbox", &[]);
}

#[tokio::test]
async fn lookup_accepts_a_bare_entries_object() {
    let stub = Stub::start(
        "200 OK",
        r#"{"return":{"status":200,"message":"ok"},
            "entries":{"messageid":1,"status":5,"receptor":"09177788155"}}"#,
    )
    .await;

    let sent = stub
        .client()
        .verify()
        .lookup("09177788155", "verify-login", "48391")
        .await
        .unwrap();

    stub.assert_post(
        "verify/lookup",
        &[
            ("receptor", "09177788155"),
            ("template", "verify-login"),
            ("token", "48391"),
        ],
    );
    assert_eq!(sent.message_id, 1);
    assert_eq!(sent.status, MessageStatus::Sent);
}

#[tokio::test]
async fn lookup_also_accepts_entries_wrapped_in_an_array() {
    let stub = Stub::start(
        "200 OK",
        r#"{"return":{"status":200,"message":"ok"},
            "entries":[{"messageid":2,"status":10,"receptor":"09177788155"}]}"#,
    )
    .await;

    let sent = stub
        .client()
        .verify()
        .lookup("09177788155", "verify-login", "48391")
        .await
        .unwrap();

    assert_eq!(sent.message_id, 2);
    assert!(sent.status.is_delivered());
}

#[tokio::test]
async fn a_gateway_page_is_reported_as_an_unexpected_status() {
    let stub = Stub::start("502 Bad Gateway", "<html><body>Bad Gateway</body></html>").await;

    let err = stub.client().account().info().await.unwrap_err();

    match err {
        Error::UnexpectedStatus { status, ref body } => {
            assert_eq!(status, 502);
            assert!(body.is_empty());
        }
        other => panic!("expected an unexpected-status error, got {other:?}"),
    }
    // A 502 is worth retrying.
    assert!(err.is_retryable());
}

#[tokio::test]
async fn blocking_posts_to_the_line_scoped_path() {
    let stub = Stub::start(
        "200 OK",
        r#"{"return":{"status":200,"message":"تایید شد"},
            "entries":[{"linenumber":"10004346","receptor":"09177788155","status":"Active"},
                       {"linenumber":"10004346","receptor":"09131234567","status":"AlreadyExists"}]}"#,
    )
    .await;

    let results = stub
        .client()
        .line()
        .block("10004346", ["09177788155", "09131234567"])
        .await
        .unwrap();

    assert_eq!(results.len(), 2);
    assert_eq!(results[0].status, BlockedState::Active);
    assert_eq!(results[1].status, BlockedState::AlreadyExists);
    assert!(results[1].status.is_blocked());

    // The blocked endpoints sit under `line/blocked`, not `blocked`, and
    // `linenumber` is mandatory.
    let request = stub.last_request();
    assert!(
        request.starts_with("POST /test-key/line/blocked/add.json "),
        "{request}"
    );
    assert!(request.contains("linenumber=10004346"), "{request}");
}

#[tokio::test]
async fn template_listing_uses_templatelist() {
    let stub = Stub::start(
        "200 OK",
        r#"{"return":{"status":200,"message":"ok"},
            "entries":[{"id":12345,"name":"LoginOtp","smsMessage":"کد ورود شما %token است",
                        "primaryLineNumber":"10004346","sendPriority":"SMS",
                        "switchTTL":2,"approvalStatus":"Approved"}]}"#,
    )
    .await;

    let templates = stub.client().verify().templates().page(1).await.unwrap();

    assert_eq!(templates.len(), 1);
    assert_eq!(templates[0].id, 12345);
    assert_eq!(templates[0].name, "LoginOtp");
    assert_eq!(templates[0].send_priority, "SMS");
    assert_eq!(templates[0].switch_ttl, 2);

    let request = stub.last_request();
    assert!(
        request.starts_with("POST /test-key/verify/templatelist.json "),
        "{request}"
    );
}

#[tokio::test]
async fn unblocking_is_a_delete_with_a_query_and_returns_the_message() {
    // The documented response: `entries` is an object, not a list.
    let stub = Stub::start(
        "200 OK",
        r#"{"return":{"status":200,"message":"تایید شد"},
            "entries":{"message":"Done-removed 1 item from blacklist"}}"#,
    )
    .await;

    let done = stub
        .client()
        .line()
        .unblock("10002263", ["09121234567"])
        .await
        .unwrap();
    assert_eq!(done.message, "Done-removed 1 item from blacklist");

    let request = stub.last_request();
    assert!(
        request.starts_with(
            "DELETE /test-key/line/blocked/remove.json?linenumber=10002263&receptor=09121234567 "
        ),
        "{request}"
    );
}

#[tokio::test]
async fn the_existence_check_is_a_get() {
    let stub = Stub::start(
        "200 OK",
        r#"{"return":{"status":200,"message":"تایید شد"},
            "entries":[{"linenumber":"123456","receptor":"09224445555","status":"NotExists"}]}"#,
    )
    .await;

    let found = stub
        .client()
        .line()
        .is_blocked("123456", ["09224445555"])
        .await
        .unwrap();
    assert_eq!(found[0].status, BlockedState::NotExists);

    let request = stub.last_request();
    assert!(
        request.starts_with(
            "GET /test-key/line/blocked/exists.json?linenumber=123456&receptor=09224445555 "
        ),
        "{request}"
    );
}

#[tokio::test]
async fn media_lookups_use_the_documented_verbs() {
    let stub = Stub::start(
        "200 OK",
        r#"{"return":{"status":200,"message":"ok"},
            "entries":{"id":"3fa85f64-5717-4562-b3fc-2c963f66afa6","deleted":true}}"#,
    )
    .await;
    let client = stub.client();

    client
        .media()
        .get("3fa85f64-5717-4562-b3fc-2c963f66afa6")
        .await
        .unwrap();
    assert!(
        stub.last_request()
            .starts_with("GET /test-key/media/get.json?id=3fa85f64-5717-4562-b3fc-2c963f66afa6 "),
        "{}",
        stub.last_request()
    );

    let gone = client
        .media()
        .delete("3fa85f64-5717-4562-b3fc-2c963f66afa6")
        .await
        .unwrap();
    assert!(gone.deleted);
    assert!(
        stub.last_request().starts_with(
            "DELETE /test-key/media/delete.json?id=3fa85f64-5717-4562-b3fc-2c963f66afa6 "
        ),
        "{}",
        stub.last_request()
    );
}

#[tokio::test]
async fn reading_the_config_is_a_get_and_decodes_the_documented_payload() {
    let stub = Stub::start(
        "200 OK",
        r#"{"return":{"status":200,"message":"تایید شد"},
            "entries":{"apilogs":"justfaults","dailyreport":"disabled","debugmode":"enabled",
                       "defaultsender":"10004535","mincreditalarm":"50000","resendfailed":"true"}}"#,
    )
    .await;

    let config = stub.client().account().config().await.unwrap();
    assert_eq!(config.min_credit_alarm, 50000);
    assert!(
        stub.last_request()
            .starts_with("GET /test-key/account/config.json "),
        "{}",
        stub.last_request()
    );
}

#[tokio::test]
async fn adding_a_template_decodes_the_documented_response() {
    // addtemplate answers with lowercase names and the id as a string.
    let stub = Stub::start(
        "200 OK",
        r#"{"return":{"status":200,"message":"تایید شد"},
            "entries":{"templateid":"12345","name":"LoginOtp","sourcetype":"0",
                       "sendmethod":"1","fallbackmethod":"2","primarylinenumber":"10004346",
                       "secondarylinenumber":"1000596446","switchttL":2,"sourceurl":null,
                       "sourcename":null,"textmessage":"کد ورود شما %token است",
                       "voicemessage":"کد ورود شما %token است"}}"#,
    )
    .await;

    let template = stub
        .client()
        .verify()
        .add_template(
            "LoginOtp",
            kavenegar::SourceType::Website,
            kavenegar::SendMethod::Sms,
        )
        .source_url("https://example.com")
        .source_name("Example")
        .text_message("کد ورود شما %token است")
        .await
        .unwrap();

    stub.assert_post(
        "verify/addtemplate",
        &[
            ("name", "LoginOtp"),
            ("sourceType", "0"),
            ("sendMethod", "1"),
            ("sourceUrl", "https://example.com"),
            ("sourceName", "Example"),
            ("textMessage", "کد ورود شما %token است"),
        ],
    );
    assert_eq!(template.id, 12345);
    assert_eq!(template.primary_line_number, "10004346");
    assert_eq!(template.switch_ttl, 2);
}

#[tokio::test]
async fn send_array_posts_json_arrays_and_documented_names() {
    let stub = Stub::start(
        "200 OK",
        r#"{"return":{"status":200,"message":"تایید شد"},"entries":[{"messageid":1},{"messageid":2}]}"#,
    )
    .await;

    stub.client()
        .sms()
        .send_array(["09121111111", "09122222222"], ["a", "b"])
        .sender("30002626")
        .local_ids([10, 11])
        .await
        .unwrap();

    let request = stub.last_request();
    assert!(
        request.starts_with("POST /test-key/sms/sendarray.json "),
        "{request}"
    );
    // Form-encoded `["09121111111","09122222222"]` and `[10,11]`.
    assert!(
        request.contains("receptor=%5B%2209121111111%22%2C%2209122222222%22%5D"),
        "{request}"
    );
    assert!(
        request.contains("localmessageids=%5B10%2C11%5D"),
        "{request}"
    );
}

#[tokio::test]
async fn inbox_records_carry_no_delivery_status() {
    let stub = Stub::start(
        "200 OK",
        r#"{"return":{"status":200,"message":"تایید شد"},
            "entries":[{"messageid":35850015,"message":"سلام","sender":"09121234567",
                        "receptor":"3000202030","date":1357206241}],
            "metadata":{"totalcount":"1","currentpage":"1","totalpages":"1","pagesize":"200"}}"#,
    )
    .await;

    let page = stub
        .client()
        .sms()
        .inbox_paged("3000202030")
        .unread()
        .await
        .unwrap();

    assert_eq!(page.len(), 1);
    stub.assert_post(
        "sms/inboxpaged",
        &[("linenumber", "3000202030"), ("isread", "0")],
    );
    assert_eq!(page.page_size, 200);
    assert_eq!(page[0].status, MessageStatus::Unknown);
    assert_eq!(page.next_page(), None);
}

#[tokio::test]
async fn an_unknown_status_code_still_surfaces_as_an_api_error() {
    let stub = Stub::start(
        "200 OK",
        r#"{"return":{"status":9999,"message":"something new"},"entries":null}"#,
    )
    .await;

    let err = stub.client().account().info().await.unwrap_err();

    assert_eq!(err.api_status(), Some(ApiStatus::Other(9999)));
}

#[tokio::test]
async fn conflicting_envelopes_never_report_success() {
    for (status, code, transient) in [
        ("302 Found", 302, false),
        ("400 Bad Request", 400, false),
        ("408 Request Timeout", 408, true),
        ("429 Too Many Requests", 429, true),
        ("502 Bad Gateway", 502, true),
    ] {
        let stub = Stub::start(
            status,
            r#"{"return":{"status":200},"entries":{"remaincredit":42}}"#,
        )
        .await;
        let err = stub.client().account().info().await.unwrap_err();
        assert!(matches!(err, Error::UnexpectedStatus { status, .. } if status == code));
        assert_eq!(err.is_retryable(), transient);
    }
    let stub = Stub::start("403 Forbidden", r#"{"return":{"status":403}}"#).await;
    assert_eq!(
        stub.client()
            .account()
            .info()
            .await
            .unwrap_err()
            .api_status(),
        Some(ApiStatus::InvalidApiKey)
    );
}

#[tokio::test]
async fn one_record_endpoints_reject_bad_envelopes_and_wrong_cardinality() {
    for bad in [
        r#"{"return":{},"entries":{}}"#,
        r#"{"return":{"status":200},"entries":[]}"#,
        r#"{"return":{"status":200},"entries":[{},{}]}"#,
        r#"{"return":{"status":200},"entries":[1,2,"master"]}"#,
    ] {
        let stub = Stub::start("200 OK", bad).await;
        assert!(matches!(
            stub.client().account().info().await,
            Err(Error::Decode { .. })
        ));
    }
}

#[tokio::test]
async fn invalid_parameters_fail_before_any_request() {
    use kavenegar::{SendMethod, SourceType, Toggle};
    let stub = Stub::start("200 OK", "{}").await;
    let c = stub.client();
    let template = || {
        c.verify()
            .add_template("Login", SourceType::Website, SendMethod::Sms)
            .text_message("Code %token")
    };
    let settings = || c.account().update_config();
    for result in [
        c.sms().inbox_paged("1000").page(0).await.unwrap_err(),
        c.line().blocked("1000").page(0).await.unwrap_err(),
        c.verify().templates().page(0).await.unwrap_err(),
        c.media().list().size(0).await.unwrap_err(),
        c.media().get("bad").await.unwrap_err(),
        c.media()
            .delete("3fa85f64-5717-4562-b3fc-2c963f66afaZ")
            .await
            .unwrap_err(),
        c.sms()
            .send(["0912"], "test")
            .media_id("1")
            .await
            .unwrap_err(),
        c.sms()
            .send_array(["0912"], ["a"])
            .sender("1000")
            .media_id("2")
            .await
            .unwrap_err(),
        c.sms()
            .send(["0912"], "test")
            .policy(" ")
            .await
            .unwrap_err(),
        c.verify().template(0).await.unwrap_err(),
        c.verify().delete_template(-1).await.unwrap_err(),
        c.verify()
            .clone_template("Login")
            .from_id(-1)
            .await
            .unwrap_err(),
        c.verify()
            .delete_template(1)
            .sub_account_api_key("child")
            .sub_account_local_id("0001")
            .await
            .unwrap_err(),
        c.media().list().page(0).await.unwrap_err(),
        c.verify()
            .templates()
            .sub_account_api_key("")
            .await
            .unwrap_err(),
        c.verify()
            .delete_template(1)
            .sub_account_local_id(" ")
            .await
            .unwrap_err(),
        c.verify()
            .lookup("0912", "Login", "123456")
            .token2("")
            .await
            .unwrap_err(),
        template().await.unwrap_err(),
        template()
            .source_url("https://example.com")
            .await
            .unwrap_err(),
        template()
            .source_name("Example")
            .source_url("https://example.com")
            .primary_line_number("1,2")
            .await
            .unwrap_err(),
        template()
            .source_name("Example")
            .source_url("https://example.com")
            .text_message("only %token2")
            .await
            .unwrap_err(),
        c.verify()
            .clone_template("Bad_Name")
            .from_id(1)
            .await
            .unwrap_err(),
        settings().default_sender("1,2").await.unwrap_err(),
        settings().debug_mode(Toggle::JustFaults).await.unwrap_err(),
        settings().min_credit_alarm(-1).await.unwrap_err(),
        settings().await.unwrap_err(),
        c.sms().status_by_local_id(0..3001).await.unwrap_err(),
        c.sms().count_inbox(1).end_date(86_402).await.unwrap_err(),
        c.sms().count_outbox(1).end_date(86_402).await.unwrap_err(),
        c.sms().select_outbox(1).end_date(86_402).await.unwrap_err(),
        c.sms()
            .status_by_receptor("0912", 1)
            .end_date(86_402)
            .await
            .unwrap_err(),
        c.sms()
            .inbox_paged("1000")
            .start_date(1)
            .end_date(172_802)
            .await
            .unwrap_err(),
        c.verify()
            .lookup("0912", "Login", "123a")
            .channel(kavenegar::VerifyChannel::Call)
            .await
            .unwrap_err(),
    ] {
        assert!(
            matches!(result, Error::InvalidParameter { .. }),
            "{result:?}"
        );
    }
    assert!(stub.requests.lock().unwrap().is_empty());
}

#[tokio::test]
async fn account_settings_have_one_value_per_parameter() {
    use kavenegar::Toggle;
    let stub = Stub::start("200 OK", r#"{"return":{"status":200},"entries":{}}"#).await;
    stub.client()
        .account()
        .update_config()
        .debug_mode(Toggle::Enabled)
        .debug_mode(Toggle::Disabled)
        .api_logs(Toggle::JustFaults)
        .default_sender("1000")
        .min_credit_alarm(1234)
        .resend_failed(Toggle::Disabled)
        .await
        .unwrap();
    stub.assert_post(
        "account/config",
        &[
            ("debugmode", "disabled"),
            ("apilogs", "justfaults"),
            ("defaultsender", "1000"),
            ("mincreditalarm", "1234"),
            ("resendfailed", "disabled"),
        ],
    );
}

#[tokio::test]
async fn upload_requires_an_id_that_can_be_used_for_media_requests() {
    for body in [
        r#"{"return":{"status":200},"entries":{}}"#,
        r#"{"return":{"status":200},"entries":{"id":null}}"#,
        r#"{"return":{"status":200},"entries":[{"id":""}]}"#,
        r#"{"return":{"status":200},"entries":{"id":"  "}}"#,
        r#"{"return":{"status":200},"entries":{"id":"not-a-guid"}}"#,
    ] {
        let stub = Stub::start("200 OK", body).await;
        let err = stub
            .client()
            .media()
            .upload("a.gif", b"GIF89a")
            .await
            .unwrap_err();
        assert!(matches!(err, Error::UnconfirmedUpload));
        assert!(!err.is_retryable());
        assert_eq!(stub.requests.lock().unwrap().len(), 1);
    }
}

#[tokio::test]
async fn upload_uses_a_checked_multipart_name_and_type() {
    let stub = Stub::start(
        "200 OK",
        r#"{"return":{"status":200},"entries":{"id":"3fa85f64-5717-4562-b3fc-2c963f66afa6"}}"#,
    )
    .await;
    let c = stub.client();
    for name in [
        "file.exe",
        ".jpg",
        "a\"b.gif",
        "a\r\nb.mp4",
        "../secret.jpg",
        r"C:\private\file.jpg",
    ] {
        let err = c.media().upload(name, b"data").await.unwrap_err();
        assert!(matches!(
            err,
            Error::InvalidParameter {
                parameter: "file_name",
                ..
            }
        ));
    }
    assert!(matches!(
        c.media().upload("a.jpg", b"data").mime("video/mp4").await,
        Err(Error::InvalidParameter {
            parameter: "mime",
            ..
        })
    ));
    assert!(stub.requests.lock().unwrap().is_empty());
    let media = c
        .media()
        .upload("a.GIF", b"GIF89a")
        .mime("IMAGE/GIF")
        .await
        .unwrap();
    assert_eq!(media.id, "3fa85f64-5717-4562-b3fc-2c963f66afa6");
    let request = stub.last_request();
    assert!(request.starts_with("POST /test-key/media/upload.json "));
    assert!(request.contains("name=\"File\"; filename=\"a.GIF\""));
    assert!(request.contains("image/gif"));
}

#[tokio::test]
async fn status_history_and_cancellation_use_distinct_identifiers() {
    let stub = Stub::start(
        "200 OK",
        r#"{"return":{"status":200},"entries":[{"messageid":"42","localid":123,"status":10}]}"#,
    )
    .await;
    let c = stub.client();
    let sms = c.sms();
    assert!(sms.status([42]).await.unwrap()[0].status.is_delivered());
    stub.assert_post("sms/status", &[("messageid", "42")]);

    let items = sms.status_by_local_id([123, 124]).await.unwrap();
    assert_eq!(items[0].local_id.as_deref(), Some("123"));
    stub.assert_post("sms/statuslocalmessageid", &[("localid", "123,124")]);

    sms.status_by_receptor("+98912", 10)
        .end_date(20)
        .await
        .unwrap();
    stub.assert_post(
        "sms/statusbyreceptor",
        &[
            ("receptor", "+98912"),
            ("startdate", "10"),
            ("enddate", "20"),
        ],
    );
    sms.select([42, 43]).await.unwrap();
    stub.assert_post("sms/select", &[("messageid", "42,43")]);
    sms.select_outbox(10)
        .end_date(20)
        .sender("1000")
        .await
        .unwrap();
    stub.assert_post(
        "sms/selectoutbox",
        &[("sender", "1000"), ("startdate", "10"), ("enddate", "20")],
    );
    sms.cancel([43]).await.unwrap();
    stub.assert_post("sms/cancel", &[("messageid", "43")]);
}

#[tokio::test]
async fn inbox_and_outbox_filters_use_form_values() {
    let stub = Stub::start(
        "200 OK",
        r#"{"return":{"status":200},"entries":[{"sumcount":"3","sumpart":4}]}"#,
    )
    .await;
    let c = stub.client();
    let sms = c.sms();
    let sent = sms
        .count_outbox(10)
        .end_date(20)
        .status(MessageStatus::Delivered)
        .await
        .unwrap();
    assert_eq!((sent.sum_count, sent.sum_part), (3, 4));
    stub.assert_post(
        "sms/countoutbox",
        &[("startdate", "10"), ("enddate", "20"), ("status", "10")],
    );
    let received = sms
        .count_inbox(10)
        .end_date(20)
        .is_read(false)
        .line_number("1000")
        .await
        .unwrap();
    assert_eq!(received.sum_count, 3);
    stub.assert_post(
        "sms/countinbox",
        &[
            ("startdate", "10"),
            ("enddate", "20"),
            ("isread", "0"),
            ("linenumber", "1000"),
        ],
    );

    let stub = Stub::start("200 OK", r#"{"return":{"status":200},"entries":[]}"#).await;
    stub.client().sms().receive("1000").await.unwrap();
    stub.assert_post("sms/receive", &[("linenumber", "1000"), ("isread", "0")]);
    let c = stub.client();
    c.sms().inbox_paged("1000").await.unwrap();
    stub.assert_post("sms/inboxpaged", &[("linenumber", "1000"), ("isread", "0")]);
    c.sms()
        .inbox_paged("1000")
        .already_read()
        .start_date(100)
        .end_date(172_900)
        .page(2)
        .await
        .unwrap();
    stub.assert_post(
        "sms/inboxpaged",
        &[
            ("linenumber", "1000"),
            ("isread", "1"),
            ("startdate", "100"),
            ("enddate", "172900"),
            ("pagenumber", "2"),
        ],
    );
}

#[tokio::test]
async fn template_management_keeps_sub_account_keys_in_the_form() {
    use kavenegar::{SendMethod, SourceType};
    let stub = Stub::start(
        "200 OK",
        r#"{"return":{"status":200},"entries":{"id":7,"name":"Login"}}"#,
    )
    .await;
    let c = stub.client();
    let verify = c.verify();
    verify
        .template(7)
        .sub_account_api_key("child-key")
        .await
        .unwrap();
    stub.assert_post(
        "verify/gettemplate",
        &[("id", "7"), ("apiKey", "child-key")],
    );

    verify
        .update_template(7, "Login", SourceType::Website, SendMethod::Sms)
        .text_message("Code %token")
        .sub_account_local_id("child-7")
        .await
        .unwrap();
    stub.assert_post(
        "verify/updatetemplate",
        &[
            ("templateId", "7"),
            ("name", "Login"),
            ("sourceType", "0"),
            ("sendMethod", "1"),
            ("textMessage", "Code %token"),
            ("localId", "child-7"),
        ],
    );

    verify
        .clone_template("NewLogin")
        .from_id(7)
        .from_name("ignored")
        .await
        .unwrap();
    stub.assert_post(
        "verify/clonetemplate",
        &[("sourceTemplateId", "7"), ("newTemplateName", "NewLogin")],
    );
    verify
        .delete_template(7)
        .sub_account_api_key("child-key")
        .await
        .unwrap();
    stub.assert_post(
        "verify/deletetemplate",
        &[("id", "7"), ("apiKey", "child-key")],
    );
}

#[tokio::test]
async fn line_and_media_listings_use_their_own_pagination_formats() {
    let stub = Stub::start(
        "200 OK",
        r#"{"return":{"status":200},"entries":[],"metadata":{"CurrentPage":"1","TotalPages":"2"}}"#,
    )
    .await;
    let page = stub
        .client()
        .line()
        .blocked("1000")
        .page(1)
        .start_date(1234)
        .block_reason(kavenegar::BlockReason::OptOut)
        .await
        .unwrap();
    assert_eq!(page.next_page(), Some(2));
    stub.assert_post(
        "line/blocked/list",
        &[
            ("linenumber", "1000"),
            ("pagenumber", "1"),
            ("blockreason", "2"),
            ("startdate", "1234"),
        ],
    );

    let stub = Stub::start("200 OK",r#"{"return":{"status":200},"entries":{"page":2,"size":2,"total":5,"list":[{"id":"a"},{"id":"b"}]}}"#).await;
    let page = stub.client().media().list().page(2).size(2).await.unwrap();
    assert_eq!(page.next_page(), Some(3));
    assert_eq!(page.len(), 2);
    assert!(
        stub.last_request()
            .starts_with("GET /test-key/media/list.json?page=2&size=2 ")
    );
}

#[cfg(feature = "call")]
#[tokio::test]
async fn tts_round_trips_persian_text_and_distinct_local_ids() {
    let stub = Stub::start(
        "200 OK",
        r#"{"return":{"status":200},"entries":[{"messageid":1},{"messageid":2}]}"#,
    )
    .await;
    let calls = stub
        .client()
        .call()
        .text_to_speech(["0912", "0913"], "سلام + &")
        .local_ids(["id-a", "id-b"])
        .schedule_at(1234)
        .repeat(2)
        .tag("reminder")
        .await
        .unwrap();
    assert_eq!(calls.len(), 2);
    stub.assert_post(
        "call/maketts",
        &[
            ("receptor", "0912,0913"),
            ("message", "سلام + &"),
            ("localid", "id-a,id-b"),
            ("date", "1234"),
            ("repeat", "2"),
            ("tag", "reminder"),
        ],
    );
}

#[cfg(feature = "utils")]
#[tokio::test]
async fn server_clock_and_credit_need_no_parameters() {
    let stub = Stub::start(
        "200 OK",
        r#"{"return":{"status":200},"entries":{"unixtime":"123"}}"#,
    )
    .await;
    assert_eq!(
        stub.client().utils().server_time().await.unwrap().unix_time,
        123
    );
    stub.assert_post("utils/getdate", &[]);

    let stub = Stub::start(
        "200 OK",
        r#"{"return":{"status":200},"entries":{"remaincredit":42}}"#,
    )
    .await;
    assert_eq!(
        stub.client()
            .account()
            .info()
            .await
            .unwrap()
            .remaining_credit,
        42
    );
    stub.assert_post("account/info", &[]);
}

#[tokio::test]
async fn an_empty_or_malformed_receipt_does_not_confirm_a_send() {
    for body in [
        r#"{"return":{"status":200},"entries":null}"#,
        r#"{"return":{"status":200},"entries":[]}"#,
        r#"{"return":{"status":200},"entries":{}}"#,
        r#"{"return":{"status":200},"entries":[{"messageid":"0"}]}"#,
    ] {
        let stub = Stub::start("200 OK", body).await;
        let c = stub.client();
        let err = c.sms().send(["0912"], "test").await.unwrap_err();
        assert!(matches!(err, Error::UnconfirmedSend { method: "send", .. }));
        assert!(!err.is_retryable());
        assert!(
            c.sms()
                .send_array(["0912"], ["a"])
                .sender("1000")
                .await
                .is_err()
        );
        assert!(c.verify().lookup("0912", "Login", "123456").await.is_err());
        #[cfg(feature = "call")]
        assert!(c.call().text_to_speech(["0912"], "test").await.is_err());
    }
}

#[tokio::test]
async fn a_missing_balance_is_not_zero() {
    for body in [
        r#"{"return":{"status":200},"entries":{}}"#,
        r#"{"return":{"status":200},"entries":{"remaincredit":null}}"#,
        r#"{"return":{"status":200},"entries":{"remaincredit":""}}"#,
        r#"{"return":{"status":200},"entries":{"remaincredit":123.5}}"#,
    ] {
        let stub = Stub::start("200 OK", body).await;
        assert!(matches!(
            stub.client().account().info().await,
            Err(Error::Decode { .. })
        ));
    }
    let stub = Stub::start(
        "200 OK",
        r#"{"return":{"status":200},"entries":{"remaincredit":"0"}}"#,
    )
    .await;
    assert_eq!(
        stub.client()
            .account()
            .info()
            .await
            .unwrap()
            .remaining_credit,
        0
    );
}

#[cfg(feature = "customers")]
mod customers {
    use super::*;
    use kavenegar::{CustomerId, CustomerStatus, CustomerUpdate, NewCustomer};

    #[tokio::test]
    async fn midnight_no_expiry_preserves_an_otherwise_complete_customer() {
        let stub = Stub::start(
            "200 OK",
            r#"{"return":{"status":200},"entries":[
            {"apiKey":"test-rotated","expiredate":"9999/12/31 00:00:00","remaincredit":"1000"}]}"#,
        )
        .await;
        let customer = stub
            .client()
            .customers()
            .renew_key(CustomerId::LocalId("0012"))
            .await
            .unwrap();
        assert_eq!(customer.expire_date, 0);
        assert_eq!(customer.remaining_credit, 1000);
        assert_eq!(customer.api_key(), "test-rotated");
        assert_eq!(stub.requests.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn customer_keys_survive_unreadable_dates_and_unknown_balances() {
        for body in [
            r#"{"return":{"status":200},"entries":{"lastlogindate":"2026/12/29 09:00:00","remaincredit":10,"apikey":"child-recovery"}}"#,
            r#"{"return":{"status":200},"entries":[{"apiKey":"child-recovery","remaincredit":null}]}"#,
            r#"{"return":{"status":200},"entries":{"expiredate":"unknown","apikey":"child-recovery","remaincredit":20}}"#,
        ] {
            let stub = Stub::start("200 OK", body).await;
            let c = stub.client();
            let customers = c.customers();
            let new = NewCustomer::new(
                "test",
                "pass-private",
                "test",
                CustomerStatus::ApiOnly,
                1000,
            );
            for (method, err) in [
                ("add", customers.add(new).await.unwrap_err()),
                (
                    "renewkey",
                    customers
                        .renew_key(CustomerId::LocalId("0012"))
                        .await
                        .unwrap_err(),
                ),
                (
                    "fetchbylocalid",
                    customers.fetch_by_local_id("0012").await.unwrap_err(),
                ),
                ("fetch", customers.fetch("old-test-key").await.unwrap_err()),
            ] {
                assert!(!err.is_retryable());
                assert!(!format!("{err:?} {err}").contains("child-recovery"));
                let Error::IncompleteCustomer {
                    method: returned,
                    key,
                } = err
                else {
                    panic!("expected recoverable key")
                };
                assert_eq!(returned, method);
                assert_eq!(key.api_key(), "child-recovery");
                assert!(!format!("{key:?}").contains("child-recovery"));
            }
            let err = customers.list().await.unwrap_err();
            let Error::IncompleteCustomerList {
                customers,
                invalid_indices,
                recovered_keys,
            } = err
            else {
                panic!("expected partial list")
            };
            assert!(customers.is_empty());
            assert_eq!(invalid_indices, [0]);
            assert_eq!(recovered_keys.len(), 1);
            assert_eq!(recovered_keys[0].0, 0);
            assert_eq!(recovered_keys[0].1.api_key(), "child-recovery");
            assert_eq!(stub.requests.lock().unwrap().len(), 5);
        }
    }

    #[tokio::test]
    async fn an_ambiguous_or_rejected_customer_response_never_releases_a_key() {
        for (status, body) in [
            (
                "500 Internal Server Error",
                r#"{"return":{"status":200},"entries":{"apikey":"test-private"}}"#,
            ),
            (
                "200 OK",
                r#"{"return":{"status":403},"entries":{"apikey":"test-private"}}"#,
            ),
            (
                "200 OK",
                r#"{"return":{"status":200},"entries":{"apikey":"test-private","apiKey":"ambiguous"}}"#,
            ),
            (
                "200 OK",
                r#"{"return":{"status":200},"entries":{"apikey":"test-private/invalid"}}"#,
            ),
            (
                "200 OK",
                r#"{"return":{"status":200},"entries":{"nested":{"apikey":"test-private"}}}"#,
            ),
            (
                "200 OK",
                r#"{"return":{"status":200},"entries":[{"apikey":"test-private"},{"apikey":"different"}]}"#,
            ),
            (
                "200 OK",
                r#"{"return":{"status":200},"entries":[["test-private"]]}"#,
            ),
        ] {
            let stub = Stub::start(status, body).await;
            let err = stub
                .client()
                .customers()
                .renew_key(CustomerId::LocalId("0012"))
                .await
                .unwrap_err();
            assert!(matches!(
                err,
                Error::Decode { .. } | Error::Api(_) | Error::UnexpectedStatus { .. }
            ));
            assert!(!format!("{err:?} {err}").contains("test-private"));
        }
    }

    const ACCOUNT: &str = r#"{"return":{"status":200},"entries":{
        "apikey":"child-fake","fullname":"نمونه","username":"user-private","localid":"0012",
        "remaincredit":"50000","smsfarsicost":150,"smsenglishcost":"360","calllocalcost":"37",
        "mininumallowedcredit":1000,"expiredate":0,"assignedlines":"1000,2000",
        "status":"Approved","pwdhashed":"unused-hash","mobile":"09120000000"
    }}"#;

    #[tokio::test]
    async fn master_can_read_one_or_many_without_exposing_credentials_in_urls_or_debug() {
        let stub = Stub::start("200 OK", ACCOUNT).await;
        let c = stub.client();
        let customer = c.customers().fetch("child-fake").await.unwrap();
        stub.assert_post("client/fetch", &[("apikey", "child-fake")]);
        assert_eq!(customer.api_key(), "child-fake");
        assert_eq!(customer.minimum_allowed_credit, 1000);
        assert_eq!(customer.remaining_credit, 50000);
        assert_eq!(customer.status, "Approved");
        assert_eq!(customer.sms_farsi_cost.as_deref(), Some("150"));
        assert_eq!(customer.local_id.as_deref(), Some("0012"));
        let debug = format!("{customer:?}");
        for private in [
            "child-fake",
            "unused-hash",
            "user-private",
            "09120000000",
            "نمونه",
        ] {
            assert!(!debug.contains(private));
        }
        c.customers().fetch_by_local_id("0012").await.unwrap();
        stub.assert_post("client/fetchbylocalid", &[("localid", "0012")]);

        let stub = Stub::start(
            "200 OK",
            r#"{"return":{"status":200},"entries":[
            {"apikey":"a","remaincredit":0,"status":"Approved"},
            {"apikey":"b","remaincredit":12,"status":"Removed","localid":123}]}"#,
        )
        .await;
        let entries = stub.client().customers().list().await.unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[1].local_id.as_deref(), Some("123"));
        stub.assert_post("client/list", &[]);
    }

    #[tokio::test]
    async fn customer_forms_distinguish_omitted_values_and_false_permissions() {
        let stub = Stub::start("200 OK", ACCOUNT).await;
        let c = stub.client();
        let customers = c.customers();
        let mut new = NewCustomer::new(
            "user-private",
            "pass+&word",
            "نام",
            CustomerStatus::ApiOnly,
            1000,
        );
        new.local_id = Some("0012");
        new.credit = Some(50000);
        new.mobile = Some("09120000000");
        new.plan_id = Some(12);
        new.lines = Some(&["1000", "2000"]);
        new.can_use_parent_lines = Some(false);
        new.expire_date = Some(2_000_000_000);
        assert!(!format!("{new:?}").contains("pass+&word"));
        customers.add(new).await.unwrap();
        stub.assert_post(
            "client/add",
            &[
                ("username", "user-private"),
                ("password", "pass+&word"),
                ("fullname", "نام"),
                ("status", "2"),
                ("mininumallowedcredit", "1000"),
                ("localid", "0012"),
                ("credit", "50000"),
                ("mobile", "09120000000"),
                ("planid", "12"),
                ("lines", "1000,2000"),
                ("canuseparentlines", "false"),
                ("expiredate", "2000000000"),
            ],
        );
        let changes = CustomerUpdate {
            password: Some("private-replacement"),
            enable_link: Some(false),
            can_charge: Some(true),
            ..Default::default()
        };
        assert!(!format!("{changes:?}").contains("private-replacement"));
        customers.update("child-fake", changes).await.unwrap();
        stub.assert_post(
            "client/update",
            &[
                ("apikey", "child-fake"),
                ("password", "private-replacement"),
                ("enablelink", "false"),
                ("cancharge", "true"),
            ],
        );
        customers
            .set_status("child-fake", CustomerStatus::Disabled)
            .await
            .unwrap();
        stub.assert_post(
            "client/setstatus",
            &[("apikey", "child-fake"), ("status", "0")],
        );
    }

    #[tokio::test]
    async fn credit_and_key_changes_send_one_request_each() {
        let stub = Stub::start("200 OK", ACCOUNT).await;
        let c = stub.client();
        let customers = c.customers();
        customers
            .charge_credit("child-fake", -1000, Some("نمونه"), Some(true))
            .await
            .unwrap();
        stub.assert_post(
            "client/chargecredit",
            &[
                ("apikey", "child-fake"),
                ("credit", "-1000"),
                ("desc", "نمونه"),
                ("vat", "1"),
            ],
        );
        customers
            .charge_credit("child-fake", 1000, None, Some(false))
            .await
            .unwrap();
        stub.assert_post(
            "client/chargecredit",
            &[("apikey", "child-fake"), ("credit", "1000"), ("vat", "0")],
        );
        let id = CustomerId::ApiKey("child-old");
        assert!(!format!("{id:?}").contains("child-old"));
        let updated = customers.renew_key(id).await.unwrap();
        assert_eq!(updated.api_key(), "child-fake");
        stub.assert_post("client/renewkey", &[("apikey", "child-old")]);
        customers
            .renew_key(CustomerId::LocalId("0012"))
            .await
            .unwrap();
        stub.assert_post("client/renewkey", &[("localid", "0012")]);
        assert_eq!(stub.requests.lock().unwrap().len(), 4);
    }

    #[tokio::test]
    async fn invalid_customer_operations_stop_locally() {
        let stub = Stub::start("200 OK", ACCOUNT).await;
        let c = stub.client();
        let customers = c.customers();
        let new = || NewCustomer::new("user", "password", "Name", CustomerStatus::Enabled, 0);
        let mut invalid_lines = new();
        invalid_lines.lines = Some(&["1000,2000"]);
        let mut invalid_credit = new();
        invalid_credit.credit = Some(-100);
        for error in [
            customers.add(invalid_lines).await.unwrap_err(),
            customers.add(invalid_credit).await.unwrap_err(),
            customers
                .update("child", CustomerUpdate::default())
                .await
                .unwrap_err(),
            customers.fetch(" ").await.unwrap_err(),
            customers
                .renew_key(CustomerId::LocalId(""))
                .await
                .unwrap_err(),
            customers
                .charge_credit("child", 999, None, None)
                .await
                .unwrap_err(),
            customers
                .charge_credit("child", -999, None, None)
                .await
                .unwrap_err(),
            customers
                .charge_credit("child", 0, None, None)
                .await
                .unwrap_err(),
        ] {
            assert!(matches!(error, Error::InvalidParameter { .. }));
        }
        assert!(stub.requests.lock().unwrap().is_empty());
    }
}

#[tokio::test]
async fn each_paid_recipient_requires_a_receipt() {
    let stub = Stub::start(
        "200 OK",
        r#"{"return":{"status":200},"entries":[{"messageid":1}]}"#,
    )
    .await;
    let c = stub.client();
    let err = c.sms().send(["0912", "0913"], "hi").await.unwrap_err();
    assert!(matches!(&err, Error::UnconfirmedSend { message_ids, .. } if message_ids == &[1]));
    assert!(!err.is_retryable());
    assert!(matches!(
        c.sms()
            .send_array(["0912", "0913"], ["a", "b"])
            .sender("1000")
            .await,
        Err(Error::UnconfirmedSend {message_ids, ..}) if message_ids == [1]
    ));
    #[cfg(feature = "call")]
    assert!(matches!(
        c.call().text_to_speech(["0912", "0913"], "hi").await,
        Err(Error::UnconfirmedSend {message_ids, ..}) if message_ids == [1]
    ));
}

#[tokio::test]
async fn block_checks_distinguish_absent_unknown_and_incomplete() {
    let stub = Stub::start(
        "200 OK",
        r#"{"return":{"status":200},"entries":[{"linenumber":"1000","receptor":"0912","status":"unknown"}]}"#,
    )
    .await;
    let c = stub.client();
    let results = c.line().is_blocked("1000", ["0912"]).await.unwrap();
    assert!(!results[0].status.is_confirmed_clear());
    assert!(BlockedState::NotExists.is_confirmed_clear());
    assert!(matches!(
        c.line().is_blocked("1000", ["0912", "0913"]).await,
        Err(Error::IncompleteBlockResults { .. })
    ));
}

#[tokio::test]
async fn block_results_must_match_each_requested_line_and_recipient() {
    for body in [
        r#"{"return":{"status":200},"entries":[{"linenumber":"1001","receptor":"0912","status":"NotExists"}]}"#,
        r#"{"return":{"status":200},"entries":[{"linenumber":"1000","receptor":"0913","status":"NotExists"}]}"#,
        r#"{"return":{"status":200},"entries":[{"receptor":"0912","status":"NotExists"}]}"#,
    ] {
        let stub = Stub::start("200 OK", body).await;
        assert!(matches!(
            stub.client().line().is_blocked("1000", ["0912"]).await,
            Err(Error::IncompleteBlockResults { .. })
        ));
    }
    let stub = Stub::start(
        "200 OK",
        r#"{"return":{"status":200},"entries":[
            {"linenumber":"1000","receptor":"0913","status":"NotExists"},
            {"linenumber":"1000","receptor":"0912","status":"Active"}]}"#,
    )
    .await;
    let client = stub.client();
    let results = client
        .line()
        .is_blocked("1000", ["0912", "0913"])
        .await
        .unwrap();
    assert_eq!(results[0].receptor, "0912");
    assert!(results[0].status.is_blocked());
    assert!(results[1].status.is_confirmed_clear());
    assert!(matches!(
        client.line().block("1000", ["0912", "0912"]).await,
        Err(Error::IncompleteBlockResults { .. })
    ));
}

#[tokio::test]
async fn invalid_routing_duplicate_ids_and_file_signatures_are_rejected_locally() {
    use kavenegar::MessageType;
    let stub = Stub::start("200 OK", "{}").await;
    let c = stub.client();
    for err in [
        c.sms()
            .send(["0912"], "test")
            .sender("1000")
            .message_type(MessageType::Flash)
            .await
            .unwrap_err(),
        c.sms()
            .send_array(["0912", "0913"], ["a", "b"])
            .senders(["3000123", "1000"])
            .message_type(MessageType::AppMemory)
            .await
            .unwrap_err(),
        c.sms()
            .send(["0912", "0913"], "test")
            .local_ids([8, 8])
            .await
            .unwrap_err(),
        c.sms()
            .send_array(["0912", "0913"], ["a", "b"])
            .sender("1000")
            .local_ids([8, 8])
            .await
            .unwrap_err(),
        c.sms()
            .send(["0912"], "test")
            .schedule_at(-1)
            .await
            .unwrap_err(),
        c.media().upload("a.gif", b"nonsense").await.unwrap_err(),
        c.media().upload("a.jpg", b"GIF89a").await.unwrap_err(),
        c.media().upload("a.mp4", b"GIF89a").await.unwrap_err(),
        c.media()
            .upload("a\u{202e}.gif", b"GIF89a")
            .await
            .unwrap_err(),
    ] {
        assert!(matches!(err, Error::InvalidParameter { .. }));
    }
    #[cfg(feature = "call")]
    assert!(matches!(
        c.call()
            .text_to_speech(["0912", "0913"], "test")
            .local_ids(["abc", "abc"])
            .await,
        Err(Error::InvalidParameter { .. })
    ));
    assert!(stub.requests.lock().unwrap().is_empty());
}

#[tokio::test]
async fn optional_fields_match_the_rest_guide() {
    use kavenegar::{FallbackMethod, MessageType, SendMethod, SourceType};
    let stub = Stub::start(
        "200 OK",
        r#"{"return":{"status":200},"entries":[{"messageid":1},{"messageid":2}]}"#,
    )
    .await;
    let c = stub.client();
    c.sms()
        .send_array(["0912", "0913"], ["الف", "ب"])
        .senders(["300012", "300034"])
        .message_types([MessageType::Flash, MessageType::SimMemory])
        .schedule_at(1234)
        .tag("group")
        .local_ids([4, 5])
        .hide_recipient(true)
        .await
        .unwrap();
    stub.assert_post(
        "sms/sendarray",
        &[
            ("receptor", r#"["0912","0913"]"#),
            ("sender", r#"["300012","300034"]"#),
            ("message", r#"["الف","ب"]"#),
            ("type", "[0,2]"),
            ("date", "1234"),
            ("tag", "group"),
            ("localmessageids", "[4,5]"),
            ("hide", "1"),
        ],
    );
    let stub = Stub::start("200 OK", r#"{"return":{"status":200},"entries":{"id":7}}"#).await;
    stub.client()
        .verify()
        .add_template("Login", SourceType::MobileApp, SendMethod::Sms)
        .source_name("sample")
        .source_url("https://example.com")
        .fallback_method(FallbackMethod::Call)
        .switch_ttl(3)
        .primary_line_number("1000")
        .secondary_line_number("2000")
        .text_message("code %token")
        .voice_message("$token")
        .sub_account_local_id("child-7")
        .await
        .unwrap();
    stub.assert_post(
        "verify/addtemplate",
        &[
            ("name", "Login"),
            ("sourceType", "1"),
            ("sendMethod", "1"),
            ("sourceUrl", "https://example.com"),
            ("sourceName", "sample"),
            ("fallBackMethod", "2"),
            ("switchTTL", "3"),
            ("primaryLineNumber", "1000"),
            ("secondaryLineNumber", "2000"),
            ("textMessage", "code %token"),
            ("voiceMessage", "$token"),
            ("localId", "child-7"),
        ],
    );
}

#[tokio::test]
async fn single_sms_and_lookup_send_all_optional_form_fields() {
    use kavenegar::{MessageType, VerifyChannel};
    let stub = Stub::start(
        "200 OK",
        r#"{"return":{"status":200},"entries":[{"messageid":"123"}]}"#,
    )
    .await;
    let c = stub.client();
    c.sms()
        .send(["0912"], "متن & +")
        .sender("3000123")
        .schedule_at(1234)
        .message_type(MessageType::AppMemory)
        .local_ids([8])
        .hide_recipient(true)
        .tag("label")
        .await
        .unwrap();
    stub.assert_post(
        "sms/send",
        &[
            ("receptor", "0912"),
            ("message", "متن & +"),
            ("sender", "3000123"),
            ("date", "1234"),
            ("type", "3"),
            ("localid", "8"),
            ("hide", "1"),
            ("tag", "label"),
        ],
    );
    let media_id = "3fa85f64-5717-4562-b3fc-2c963f66afa6";
    c.sms()
        .send(["0912"], "hi")
        .policy("flow")
        .media_id(media_id)
        .await
        .unwrap();
    stub.assert_post(
        "sms/send",
        &[
            ("receptor", "0912"),
            ("message", "hi"),
            ("mediaid", media_id),
            ("policy", "flow"),
        ],
    );
    c.sms()
        .send_array(["0912"], ["hi"])
        .sender("1000")
        .policy("flow")
        .media_id(media_id)
        .await
        .unwrap();
    stub.assert_post(
        "sms/sendarray",
        &[
            ("receptor", r#"["0912"]"#),
            ("message", r#"["hi"]"#),
            ("sender", r#"["1000"]"#),
            ("mediaid", media_id),
            ("policy", "flow"),
        ],
    );
    c.verify()
        .lookup("0912", "Login", "123456")
        .token2("ب")
        .token3("C")
        .token10("دو کلمه")
        .token20("two words")
        .channel(VerifyChannel::Sms)
        .tag("otp")
        .await
        .unwrap();
    stub.assert_post(
        "verify/lookup",
        &[
            ("receptor", "0912"),
            ("template", "Login"),
            ("type", "sms"),
            ("token", "123456"),
            ("token2", "ب"),
            ("token3", "C"),
            ("token10", "دو کلمه"),
            ("token20", "two words"),
            ("tag", "otp"),
        ],
    );
    c.sms()
        .latest_outbox()
        .page_size(200)
        .sender("1000")
        .await
        .unwrap();
    stub.assert_post(
        "sms/latestoutbox",
        &[("pagesize", "200"), ("sender", "1000")],
    );
}

#[tokio::test]
async fn alternative_template_selectors_are_sent_to_the_intended_method() {
    use kavenegar::{FallbackMethod, SendMethod, SourceType};
    let stub = Stub::start(
        "200 OK",
        r#"{"return":{"status":200},"entries":[{"id":"7"}]}"#,
    )
    .await;
    let c = stub.client();
    let service = c.verify();
    service
        .templates()
        .page(3)
        .sub_account_api_key("child")
        .await
        .unwrap();
    stub.assert_post("verify/templatelist", &[("page", "3"), ("apiKey", "child")]);
    service
        .templates()
        .sub_account_local_id("12")
        .await
        .unwrap();
    stub.assert_post("verify/templatelist", &[("localId", "12")]);
    service
        .template(7)
        .sub_account_local_id("12")
        .await
        .unwrap();
    stub.assert_post("verify/gettemplate", &[("id", "7"), ("localId", "12")]);
    service
        .clone_template("NewLogin")
        .from_name("Login")
        .sub_account_api_key("child")
        .await
        .unwrap();
    stub.assert_post(
        "verify/clonetemplate",
        &[
            ("sourceTemplateName", "Login"),
            ("newTemplateName", "NewLogin"),
            ("apiKey", "child"),
        ],
    );
    service
        .clone_template("Second")
        .from_id(7)
        .sub_account_local_id("12")
        .await
        .unwrap();
    stub.assert_post(
        "verify/clonetemplate",
        &[
            ("sourceTemplateId", "7"),
            ("newTemplateName", "Second"),
            ("localId", "12"),
        ],
    );
    service
        .add_template("Login", SourceType::Website, SendMethod::Sms)
        .text_message("%token")
        .source_url("https://example.com")
        .source_name("Example")
        .sub_account_api_key("child")
        .await
        .unwrap();
    stub.assert_post(
        "verify/addtemplate",
        &[
            ("name", "Login"),
            ("sourceType", "0"),
            ("sendMethod", "1"),
            ("textMessage", "%token"),
            ("sourceUrl", "https://example.com"),
            ("sourceName", "Example"),
            ("apiKey", "child"),
        ],
    );
    service
        .update_template(7, "Login", SourceType::Website, SendMethod::Call)
        .fallback_method(FallbackMethod::Sms)
        .switch_ttl(2)
        .primary_line_number("1000")
        .secondary_line_number("2000")
        .source_url("https://example.com")
        .source_name("Example")
        .voice_message("$token")
        .text_message("%token")
        .sub_account_api_key("child")
        .await
        .unwrap();
    stub.assert_post(
        "verify/updatetemplate",
        &[
            ("templateId", "7"),
            ("name", "Login"),
            ("sourceType", "0"),
            ("sendMethod", "2"),
            ("fallBackMethod", "1"),
            ("switchTTL", "2"),
            ("primaryLineNumber", "1000"),
            ("secondaryLineNumber", "2000"),
            ("sourceUrl", "https://example.com"),
            ("sourceName", "Example"),
            ("voiceMessage", "$token"),
            ("textMessage", "%token"),
            ("apiKey", "child"),
        ],
    );
    service
        .delete_template(7)
        .sub_account_local_id("12")
        .await
        .unwrap();
    stub.assert_post("verify/deletetemplate", &[("id", "7"), ("localId", "12")]);
}

#[tokio::test]
async fn block_matches_complete_mobile_numbers_across_prefixes() {
    let stub = Stub::start(
        "200 OK",
        r#"{"return":{"status":200},"entries":[
        {"linenumber":"123456","receptor":"09121234567","status":"Active"}]}"#,
    )
    .await;
    for number in [
        "+989121234567",
        "00989121234567",
        "989121234567",
        "9121234567",
        "09121234567",
    ] {
        let c = stub.client();
        let added = c.line().block("123456", [number]).await.unwrap();
        assert_eq!(added[0].status, BlockedState::Active);
        assert!(
            c.line().is_blocked("123456", [number]).await.unwrap()[0]
                .status
                .is_blocked()
        );
    }
    for number in ["+449121234567", "09121234568", "0912", "009809121234567"] {
        let err = stub
            .client()
            .line()
            .is_blocked("123456", [number])
            .await
            .unwrap_err();
        assert!(matches!(err, Error::IncompleteBlockResults { .. }));
    }
}

#[tokio::test]
async fn mismatched_block_line_keeps_unverified_records_private() {
    let stub = Stub::start(
        "200 OK",
        r#"{"return":{"status":200},"entries":[
        {"linenumber":"12345","receptor":"09224443333","status":"AlreadyExists"},
        {"linenumber":"12345","receptor":"09111235555","status":"Active"}]}"#,
    )
    .await;
    let err = stub
        .client()
        .line()
        .block("123456", ["09224443333", "09111235555"])
        .await
        .unwrap_err();
    assert!(!err.is_retryable());
    assert!(!format!("{err:?} {err}").contains("09224443333"));
    let Error::IncompleteBlockResults { results } = err else {
        panic!("expected unverified results")
    };
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].line_number, "12345");
    assert_eq!(stub.requests.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn incomplete_sends_preserve_only_usable_ids_and_do_not_log_them() {
    let stub = Stub::start(
        "200 OK",
        r#"{"return":{"status":200},"entries":[
        {"messageid":"88888881","message":"private"},
        {"messageid":0},
        {"messageid":88888882,"cost":"invalid"},
        {"messageid":-5},
        {"messageid":"invalid"},
        [88888883]]}"#,
    )
    .await;
    let c = stub.client();
    let targets = ["0911", "0912", "0913", "0914", "0915", "0916"];
    let err = c.sms().send(targets, "text").await.unwrap_err();
    assert!(!err.is_retryable());
    let shown = format!("{err:?} {err}");
    assert!(!shown.contains("8888888") && !shown.contains("private"));
    let Error::UnconfirmedSend {
        method,
        message_ids,
    } = err
    else {
        panic!("expected partial receipt")
    };
    assert_eq!(method, "send");
    assert_eq!(message_ids, [88888881, 88888882]);
    let err = c
        .verify()
        .lookup("0912", "Login", "1234")
        .await
        .unwrap_err();
    assert!(
        matches!(err, Error::UnconfirmedSend {method:"lookup",message_ids} if message_ids==[88888881,88888882])
    );
}

#[tokio::test]
async fn quoted_status_and_null_message_still_check_http_and_api_status() {
    let body = r#"{"return":{"status":"200","message":null},"entries":[{"messageid":"987654"}]}"#;
    let stub = Stub::start("200 OK", body).await;
    let sent = stub.client().sms().send(["0912"], "test").await.unwrap();
    assert_eq!(sent[0].message_id, 987654);
    let fail = Stub::start("502 Bad Gateway", body).await;
    assert!(matches!(
        fail.client().sms().send(["0912"], "test").await,
        Err(Error::UnexpectedStatus { status: 502, .. })
    ));
    let denied = Stub::start(
        "403 Forbidden",
        r#"{"return":{"status":"403","message":null}}"#,
    )
    .await;
    let err = denied.client().account().info().await.unwrap_err();
    assert_eq!(err.api_status(), Some(ApiStatus::InvalidApiKey));
    for raw in [
        r#"{"return":{"status":null}}"#,
        r#"{"return":{"status":true}}"#,
        r#"{"return":{"status":"200.0"}}"#,
        r#"{"return":{"status":"4294967496"}}"#,
    ] {
        let stub = Stub::start("200 OK", raw).await;
        assert!(matches!(
            stub.client().sms().status([1]).await,
            Err(Error::Decode { .. })
        ));
    }
}

#[tokio::test]
async fn lookup_accepts_an_existing_underscore_name_but_keeps_token_rules() {
    let stub = Stub::start(
        "200 OK",
        r#"{"return":{"status":200},"entries":{"messageid":17}}"#,
    )
    .await;
    let c = stub.client();
    assert_eq!(
        c.verify()
            .lookup("0912", "Old_OTP", "1234")
            .await
            .unwrap()
            .message_id,
        17
    );
    stub.assert_post(
        "verify/lookup",
        &[
            ("template", "Old_OTP"),
            ("receptor", "0912"),
            ("token", "1234"),
        ],
    );
    for (name, token) in [
        ("", "123"),
        ("Bad Name", "123"),
        ("bad\nname", "123"),
        ("Good", "1_2"),
    ] {
        assert!(matches!(
            c.verify().lookup("0912", name, token).await,
            Err(Error::InvalidParameter { .. })
        ));
    }
    assert_eq!(stub.requests.lock().unwrap().len(), 1);
}

#[cfg(feature = "call")]
#[tokio::test]
async fn voice_limit_counts_characters_and_refuses_oversized_text_locally() {
    let stub = Stub::start(
        "200 OK",
        r#"{"return":{"status":200},"entries":{"messageid":7}}"#,
    )
    .await;
    let c = stub.client();
    let limit = kavenegar::call::MAX_TTS_CHARS;
    for text in ["س".repeat(limit + 1), "a".repeat(2_000_000)] {
        assert!(matches!(
            c.call().text_to_speech(["0912"], text).await,
            Err(Error::InvalidParameter {
                parameter: "message",
                ..
            })
        ));
    }
    assert!(stub.requests.lock().unwrap().is_empty());
    assert_eq!(
        c.call()
            .text_to_speech(["0912"], "س".repeat(limit))
            .await
            .unwrap()[0]
            .message_id,
        7
    );
}

#[cfg(feature = "customers")]
#[tokio::test]
async fn customer_creation_preserves_the_child_key_with_unlimited_expiry() {
    use kavenegar::{CustomerStatus, NewCustomer};
    let stub = Stub::start(
        "200 OK",
        r#"{"return":{"status":200},"entries":{
        "apikey":"test-child","remaincredit":"1000","expiredate":"9999/12/31"}}"#,
    )
    .await;
    let mut new = NewCustomer::new(
        "test",
        "test-password",
        "test",
        CustomerStatus::ApiOnly,
        1000,
    );
    new.credit = Some(1000);
    let account = stub.client().customers().add(new).await.unwrap();
    assert_eq!(account.expire_date, 0);
    assert_eq!(account.remaining_credit, 1000);
    assert_eq!(account.api_key(), "test-child");
    assert_eq!(stub.requests.lock().unwrap().len(), 1);
}

#[cfg(feature = "customers")]
#[tokio::test]
async fn customer_list_keeps_valid_records_and_marks_each_invalid_position() {
    let stub = Stub::start(
        "200 OK",
        r#"{"return":{"status":200},"entries":[
        {"apikey":"valid-key","remaincredit":"0","expiredate":"9999/12/31"},
        {"apikey":"missing-balance"},
        {"remaincredit":100},
        {"apikey":"bad-date","remaincredit":100,"expiredate":"unknown"},
        null, ["fake",12],
        {"apikey":"second-key","remaincredit":10,"expiredate":"1900000000"}]}"#,
    )
    .await;
    let err = stub.client().customers().list().await.unwrap_err();
    assert!(!format!("{err:?} {err}").contains("valid-key"));
    assert!(!err.is_retryable());
    let Error::IncompleteCustomerList {
        customers,
        invalid_indices,
        recovered_keys,
    } = err
    else {
        panic!("expected partial list")
    };
    assert_eq!(invalid_indices, [1, 2, 3, 4, 5]);
    assert_eq!(recovered_keys.len(), 2);
    assert_eq!(recovered_keys[0].0, 1);
    assert_eq!(recovered_keys[0].1.api_key(), "missing-balance");
    assert_eq!(recovered_keys[1].0, 3);
    assert_eq!(recovered_keys[1].1.api_key(), "bad-date");
    assert_eq!(customers.len(), 2);
    assert_eq!(customers[0].expire_date, 0);
    assert_eq!(customers[1].api_key(), "second-key");
    assert_eq!(customers[1].expire_date, 1_900_000_000);
}
