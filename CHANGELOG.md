# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project
adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

While the version stays below `1.0.0`, a minor bump (`0.1` → `0.2`) may contain
breaking changes; patch bumps never do.

## [0.2.0] - 2026-12-29

### Added

- `ClientBuilder::send_limit` caps attempted recipients per fixed window
  across clones. `BlockedState::is_confirmed_clear` requires an explicit
  negative block result.
- The opt-in `customers` feature supports the eight `client/*` operations for
  master accounts. The default `full` feature continues to cover the standard
  messaging services. See the [customer guide](README.md#customer-accounts).
- Recover validated keys from incomplete customer responses through
  `IncompleteCustomer`. For lists, `IncompleteCustomerList` includes complete
  records, rejected positions and recoverable keys indexed by original row.
- Name 18 additional administration and template errors in `ApiStatus`.
  `CancellationReason` maps the 18 separate codes in table 4 of the REST guide.

### Security

- Withhold error text and diagnostic bodies for all verification requests.
  Use JSON only and reject malformed record shapes. Limit form input,
  omit raw transport errors and zeroize
  stored key buffers. Disable automatic referrers and decompression.

- Require `url >= 2.5.9` and `serde_json >= 1.0.157` to resolve
  [#1](https://github.com/Goudarz/kavenegar-rs/issues/1),
  [#3](https://github.com/Goudarz/kavenegar-rs/issues/3),
  [#4](https://github.com/Goudarz/kavenegar-rs/issues/4) and
  [#5](https://github.com/Goudarz/kavenegar-rs/issues/5).
  Replace the yanked `pin-project-lite` lockfile entry.
- Keep API error messages and diagnostic payloads out of formatted errors.
  Remove rejected values from serde error sources and hide personal fields
  in `Message` debug output.
- Reject credentials in base URLs and bypass automatic proxies for local
  HTTP. Limit collection of oversized request iterators and response lists.
- Suppress diagnostic bodies and provider error text for all customer
  operations. Hide child credentials in debug output, discard password
  hashes and disable reqwest retries on the built-in client.
- Replace the retired RustSec action with a read-only audit. Workflow failures
  now appear in Actions without opening public issues.

### Migration from 0.1 to 0.2

- Check each SMS against 1,800 characters. Use `.domestic_messenger()` for
  text-only domestic messenger lines up to 4,000 characters. An attached
  media ID implies this limit. For explicit message types without a routing
  policy, a specified sender must be a 3000 line.
- Use distinct local IDs per send and nonnegative scheduled dates. Partial
  receipt sets now return `Error::UnconfirmedSend` with the available
  `message_ids`. Check their status before resending.
- Block results are matched in request order, accepting equivalent Iranian
  mobile prefixes. Check the original line if `IncompleteBlockResults`
  returns unverified records. Validate media signatures before upload.
- Built-in HTTPS clients require a TLS feature at construction. The local
  limit for TTS text is 1,800 Unicode scalar values.
- Error bodies are empty by default. Use `diagnostic_bodies(true)` only for
  private diagnostics. See [SECURITY.md](SECURITY.md) for exclusions.
  Use `ApiError::message()` for explicit access to the sanitized server text.
- Set `source_url` and `source_name` when adding a template. Supply each
  required primary placeholder and use positive page numbers and sizes.
- Use bare JPEG, GIF or MP4 file names for uploads. `MediaStatus` now
  serializes as its numeric API code. Only 0 and 1 are valid numeric booleans.
- Supply a GUID for media references. Provide a positive template ID, use
  only one child selector per template call and use documented token suffixes.
  Explicit voice lookups require an ASCII numeric primary token.
- `inbox_paged` now always supplies the required `isread` parameter. The
  default fetches unread items and marks them read. Use `already_read()`
  to fetch previously read messages.
- Explicit report ranges are capped at 24 hours, or 48 hours for `inbox_paged`.
- `MessageStatus::Invalid` no longer counts as a final delivery failure.
  `Error::UnconfirmedSend` flags missing or unusable send receipts.
  Check delivery before resending. Missing account balances, server timestamps
  and template IDs now produce decode errors.
- Empty account updates and invalid toggles fail locally. Repeated settings
  use the last value. Voice-call identifiers cannot contain commas or controls.

### Fixed

- Read quoted integer API statuses and null response messages.
- Decode `9999/12/31` with or without a midnight time as no customer expiry.
- Return `UnconfirmedUpload` if an upload reports success without a usable
  media GUID. Check the media list before uploading the same file again.
- Missing, null and blank block reasons all map to `BlockReason::Unknown`,
  so they never imply permission to remove the block.
- A non-2xx HTTP status with a success envelope fails. Missing API status,
  malformed UTF-8 and bad single-record arrays no longer yield misleading results.
- HTTP 408 and 429 count as transient. Pagination stops on invalid or
  unrepresentable page numbers and handles large media totals without overflow.
- Feature-specific examples and integration tests declare their prerequisites.

## [0.1.0] - 2026-10-27

Initial release. Covers all 32 endpoints documented at
<https://kavenegar.com/rest.html>.

### Added

- `Kavenegar` async client, cheap to clone and sharing one connection pool.
- `sms()` — `send`, `send_array`, `status`, `status_by_local_id`,
  `status_by_receptor`, `select`, `select_outbox`, `latest_outbox`,
  `count_outbox`, `cancel`, `receive`, `inbox_paged`, `count_inbox`.
  `send` and `send_array` take every documented option, including `policy`
  (a sending policy) and `media_id` (an uploaded image or video).
- `verify()` — `lookup` for one-time passwords, plus full template management:
  `templates`, `template`, `add_template`, `update_template`, `clone_template`,
  `delete_template`.
- `call()` — `text_to_speech` for voice delivery.
- `account()` — `info`, `config`, `update_config`.
- `line()` — `blocked`, `block`, `unblock`, `is_blocked`, all scoped to a line
  as the API requires, with a typed `BlockReason`.
- `media()` — `upload`, `list`, `get`, `delete`.
- `utils()` — `server_time`.
- `Page<T>` for paginated endpoints: dereferences to a slice and carries
  `total_count`, `current_page`, `total_pages`, `page_size` and `next_page()`.
- Each endpoint is called with the HTTP verb Kavenegar documents for it:
  `line/blocked/remove` and `media/delete` as DELETE, `line/blocked/exists`,
  `media/list`, `media/get` and reading `account/config` as GET, everything
  else as a form POST.
- Responses decode even where the API is loose about types: numbers sent as
  strings, and `null` where text is expected, no longer fail a whole call.
- Typed `ApiStatus`, `MessageStatus`, `MediaStatus` and `BlockedState` enums
  naming every documented code, each with an `Other(_)` variant so a new
  server-side code decodes instead of failing. `ApiStatus` also names `430`
  (account not verified), which the live API returns but the published table
  does not list.
- `Error::is_retryable()` to separate transient failures from permanent ones.
- Every phone and line number must be plain digits with an optional leading
  `+`, so a user-supplied value such as `"0912…,0913…"` cannot add
  recipients (SMS pumping). Tags are checked against Kavenegar's alphabet, and
  the API key against characters that would change the request URL.
- `Debug` redacts a sub-account's API key and lookup token values, and shows an
  upload's size rather than its bytes.
- TLS 1.2 is the minimum on both TLS stacks, and a client with an HTTPS base
  URL refuses plain-HTTP requests.
- Kavenegar's error message is stripped of control characters and Unicode
  direction overrides and capped before it reaches `Display`, so it cannot
  forge log lines. `Error::Decode`'s `Display` no longer quotes the rejected
  value, which could be personal data.
- `Debug` on `send`, `send_array` and `text_to_speech` builders shows counts
  instead of recipients and message text.
- Responses are decoded in a single pass over borrowed JSON, and the body is
  only cleaned up for an error when an error actually happens.
- `native-tls` selects the platform TLS stack. (In `reqwest` 0.13 the
  `default-tls` feature means rustls, so it must not be used for this.)
- Local validation before a request is spent: recipient/message/local-id list
  lengths, the documented per-call limits (200 recipients, 50 unblocks, 500
  message ids), date windows that end before they start, lookup token rules
  (length, spaces, newlines, underscores), template names, `switch_ttl` range,
  and `%token` presence.
- Sub-account support (`sub_account_api_key`, `sub_account_local_id`) on every
  `verify` template endpoint, for resellers managing a customer's templates.
- Hardening against the API key escaping through a log: transport errors are
  re-wrapped as `TransportError` so the request URL — which contains the key —
  never reaches `Display`, `Debug` or the error source chain. Response bodies
  kept for diagnostics are scrubbed of the key too.
- `base_url` refuses plain HTTP to non-loopback hosts, redirects are not
  followed, and response bodies are capped at `MAX_RESPONSE_BYTES` (8 MiB)
  while streaming.
- `SECURITY.md` with the threat model and reporting address; CI runs
  `cargo audit` and `cargo deny` on every push and weekly.
- Per-service Cargo features (`sms`, `verify`, `call`, `account`, `line`,
  `media`, `utils`, and `full`), plus `rustls-tls` (default) and `native-tls`.

[0.2.0]: https://github.com/goudarz/kavenegar-rs/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/goudarz/kavenegar-rs/releases/tag/v0.1.0
