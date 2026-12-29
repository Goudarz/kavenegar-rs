//! Media files usable by messenger lines.
//!
//! Uploaded files are usable only by domestic messenger lines, and Kavenegar
//! deletes any file that goes 30 consecutive days without use.
//!
//! Upload limits: images (`image/jpeg`, `image/gif`) up to 10 MB with no
//! duration limit; video (`video/mp4`) up to 20 MB and 60 seconds.

use std::future::IntoFuture;

use serde::{Deserialize, Deserializer, Serialize};

use crate::client::{BoxFuture, Kavenegar, Verb};
use crate::de::{lenient_bool, lenient_i64, lenient_string};
use crate::error::{Error, Result};
use crate::page::Page;

const MODULE: &str = "media";

/// The largest image Kavenegar accepts, in bytes.
const MAX_IMAGE_BYTES: usize = 10 * 1024 * 1024;

/// The largest video Kavenegar accepts, in bytes.
const MAX_VIDEO_BYTES: usize = 20 * 1024 * 1024;

/// Entry point for the `media` endpoints, from [`Kavenegar::media`].
#[derive(Debug, Clone, Copy)]
pub struct MediaService<'a> {
    client: &'a Kavenegar,
}

impl<'a> MediaService<'a> {
    pub(crate) fn new(client: &'a Kavenegar) -> Self {
        Self { client }
    }

    /// Uploads a JPEG, GIF or MP4. Supply a bare file name with the matching
    /// extension. Kavenegar checks the actual content and video duration.
    ///
    /// This crate does not read the file for you, so you stay in charge of
    /// how it is loaded — with `tokio::fs::read` in async code, or
    /// `std::fs::read` elsewhere. On [`Error::UnconfirmedUpload`], check
    /// the media list before retrying.
    ///
    /// ```no_run
    /// # async fn run(client: kavenegar::Kavenegar) -> Result<(), Box<dyn std::error::Error>> {
    /// let bytes = tokio::fs::read("sample.jpg").await?;
    /// let media = client
    ///     .media()
    ///     .upload("sample.jpg", bytes)
    ///     .mime("image/jpeg")
    ///     .await?;
    /// println!("uploaded as {}", media.id);
    /// # Ok(())
    /// # }
    /// ```
    pub fn upload(
        self,
        file_name: impl Into<String>,
        bytes: impl Into<Vec<u8>>,
    ) -> UploadBuilder<'a> {
        UploadBuilder {
            client: self.client,
            file_name: file_name.into(),
            bytes: bytes.into(),
            mime: None,
        }
    }

    /// Lists uploaded media, 50 per page by default.
    pub fn list(self) -> MediaListBuilder<'a> {
        MediaListBuilder {
            client: self.client,
            page: None,
            size: None,
        }
    }

    /// Fetches one media file's details by its identifier.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidParameter`], before
    /// anything is sent, if `id` is not a GUID. Otherwise returns
    /// [`Error::Api`] when Kavenegar refuses the request, or
    /// another [`Error`] if it cannot be sent or decoded.
    pub async fn get(self, id: impl Into<String>) -> Result<Media> {
        let id = id.into();
        crate::check::media_id("id", &id)?;
        // Documented as an HTTP GET.
        self.client
            .call_one(Verb::Get, MODULE, "get", vec![("id", id)])
            .await
    }

    /// Deletes a media file permanently.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidParameter`], before
    /// anything is sent, if `id` is not a GUID. Otherwise returns
    /// [`Error::Api`] when Kavenegar refuses the request, or
    /// another [`Error`] if it cannot be sent or decoded.
    pub async fn delete(self, id: impl Into<String>) -> Result<MediaDeletion> {
        let id = id.into();
        crate::check::media_id("id", &id)?;
        // Documented as an HTTP DELETE.
        self.client
            .call_one(Verb::Delete, MODULE, "delete", vec![("id", id)])
            .await
    }
}

/// Builds a call to `media/upload`. Await it to send the file.
#[must_use = "the file is only uploaded when the builder is awaited"]
pub struct UploadBuilder<'a> {
    client: &'a Kavenegar,
    file_name: String,
    bytes: Vec<u8>,
    mime: Option<String>,
}

impl std::fmt::Debug for UploadBuilder<'_> {
    /// Shows the file's size rather than dumping its bytes into a log.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UploadBuilder")
            .field("bytes", &self.bytes.len())
            .finish_non_exhaustive()
    }
}

impl<'a> UploadBuilder<'a> {
    /// Declares the file's MIME type.
    ///
    /// Without it, the type is guessed from the file extension.
    pub fn mime(mut self, mime: impl Into<String>) -> Self {
        self.mime = Some(mime.into());
        self
    }
}

impl<'a> IntoFuture for UploadBuilder<'a> {
    type Output = Result<Media>;
    type IntoFuture = BoxFuture<'a, Result<Media>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            if self.file_name.len() > 255
                || self
                    .file_name
                    .chars()
                    .any(|c| matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
                || self.file_name.trim() != self.file_name
                || self.file_name.contains(['/', '\\', '"', ':'])
                || self.file_name.contains(char::is_control)
            {
                return Err(Error::invalid(
                    "file_name",
                    "use a bare name of at most 255 bytes without paths, quotes or controls",
                ));
            }
            if self.bytes.is_empty() {
                return Err(Error::invalid("bytes", "must not be empty"));
            }

            let mime = guess_mime(&self.file_name).ok_or_else(|| {
                Error::invalid("file_name", "expected a .jpg, .jpeg, .gif or .mp4 file")
            })?;
            if self
                .mime
                .is_some_and(|value| !value.eq_ignore_ascii_case(mime))
            {
                return Err(Error::invalid("mime", "must match the file extension"));
            }
            let limit = if mime.starts_with("video/") {
                MAX_VIDEO_BYTES
            } else {
                MAX_IMAGE_BYTES
            };
            if self.bytes.len() > limit {
                return Err(Error::invalid(
                    "bytes",
                    format!(
                        "{} bytes exceeds Kavenegar's {} MB limit for `{mime}`",
                        self.bytes.len(),
                        limit / (1024 * 1024)
                    ),
                ));
            }

            if !matches_signature(mime, &self.bytes) {
                return Err(Error::invalid(
                    "bytes",
                    "file signature does not match its extension",
                ));
            }
            let part = reqwest::multipart::Part::bytes(self.bytes)
                .file_name(self.file_name)
                .mime_str(mime)
                .map_err(|_| Error::invalid("mime", "invalid MIME type"))?;

            let media: Media = self
                .client
                .call_upload(MODULE, "upload", "File", part)
                .await?;
            crate::check::media_id("id", &media.id).map_err(|_| Error::UnconfirmedUpload)?;
            Ok(media)
        })
    }
}

/// Builds a call to `media/list`. Await it to run the query.
#[derive(Debug)]
#[must_use = "the query only runs when the builder is awaited"]
pub struct MediaListBuilder<'a> {
    client: &'a Kavenegar,
    page: Option<u32>,
    size: Option<u32>,
}

impl<'a> MediaListBuilder<'a> {
    /// Selects a page, counting from 1.
    pub fn page(mut self, page: u32) -> Self {
        self.page = Some(page);
        self
    }

    /// Sets how many records a page holds. Defaults to 50.
    pub fn size(mut self, size: u32) -> Self {
        self.size = Some(size);
        self
    }
}

impl<'a> IntoFuture for MediaListBuilder<'a> {
    type Output = Result<Page<Media>>;
    type IntoFuture = BoxFuture<'a, Result<Page<Media>>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let mut params = Vec::new();
            if let Some(page) = self.page {
                crate::check::positive("page", page)?;
                params.push(("page", page.to_string()));
            }
            if let Some(size) = self.size {
                crate::check::positive("size", size)?;
                params.push(("size", size.to_string()));
            }

            // `media/list` nests its own pagination inside `entries`, rather
            // than using the `metadata` block the other endpoints use.
            // Documented as an HTTP GET.
            let listing: MediaListing = self
                .client
                .call_one(Verb::Get, MODULE, "list", params)
                .await?;
            Ok(listing.into_page())
        })
    }
}

/// The `entries` payload of `media/list`.
#[derive(Debug, Deserialize)]
struct MediaListing {
    #[serde(default, deserialize_with = "lenient_i64")]
    page: i64,
    #[serde(default, deserialize_with = "lenient_i64")]
    size: i64,
    #[serde(default, deserialize_with = "lenient_i64")]
    total: i64,
    #[serde(default, deserialize_with = "null_list")]
    list: Vec<Media>,
}

/// Reads a list that may arrive as `null`.
fn null_list<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Vec<Media>, D::Error> {
    Ok(
        Option::<crate::de::BoundedList<crate::de::Object<Media>>>::deserialize(d)?
            .map(|records| records.0.into_iter().map(|record| record.0).collect())
            .unwrap_or_default(),
    )
}

impl MediaListing {
    fn into_page(self) -> Page<Media> {
        // Subtract before dividing so even i64::MAX rounds up safely.
        let total_pages = match self.size {
            size if size > 0 && self.total > 0 => 1 + (self.total - 1) / size,
            _ => 1,
        };
        Page {
            items: self.list,
            total_count: self.total,
            current_page: self.page.max(1),
            total_pages,
            page_size: self.size,
        }
    }
}

/// An uploaded media file.
#[derive(Clone, PartialEq, Eq, Default, Deserialize, Serialize)]
#[non_exhaustive]
pub struct Media {
    /// The file's unique identifier, a GUID.
    #[serde(default, deserialize_with = "lenient_string")]
    pub id: String,
    /// The file name.
    #[serde(default, deserialize_with = "lenient_string")]
    pub name: String,
    /// The file's MIME type.
    #[serde(default, deserialize_with = "lenient_string")]
    pub mime_type: String,
    /// The file extension, without a leading dot.
    #[serde(default, deserialize_with = "lenient_string")]
    pub extension: String,
    /// Size in bytes.
    #[serde(default, deserialize_with = "lenient_i64")]
    pub size: i64,
    /// Duration in seconds; `0` for images.
    #[serde(default, deserialize_with = "lenient_i64")]
    pub duration: i64,
    /// Pixel dimensions, such as `1800x600`.
    #[serde(default, deserialize_with = "lenient_string")]
    pub resolution: String,
    /// How far along the file's processing is.
    #[serde(default)]
    pub status: MediaStatus,
    /// The Persian description of `status`.
    #[serde(default, deserialize_with = "lenient_string")]
    pub status_desc: String,
    /// The moderation outcome, once the file has been reviewed. `media/get`
    /// does not send this.
    #[serde(default)]
    pub review: Option<MediaReview>,
}

/// The moderation outcome for an uploaded file.
#[derive(Clone, PartialEq, Eq, Default, Deserialize, Serialize)]
#[non_exhaustive]
pub struct MediaReview {
    /// `1` when approved, `2` when rejected.
    #[serde(default, deserialize_with = "lenient_i64")]
    pub status: i64,
    /// The Persian description of `status`.
    #[serde(default, deserialize_with = "lenient_string")]
    pub status_desc: String,
    /// A code explaining the decision.
    #[serde(default, deserialize_with = "lenient_i64")]
    pub reason: i64,
    /// The Persian description of `reason`.
    #[serde(default, deserialize_with = "lenient_string")]
    pub reason_desc: String,
}

impl MediaReview {
    /// Whether the file cleared moderation.
    #[must_use]
    pub fn is_approved(&self) -> bool {
        self.status == 1
    }
}

/// How far along a media file's processing is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum MediaStatus {
    /// Still being processed.
    #[default]
    Processing,
    /// Processed and usable.
    Ready,
    /// Processing failed.
    Failed,
    /// A state this crate does not recognise.
    Other(i64),
}

impl MediaStatus {
    /// The numeric code as sent by the API.
    #[must_use]
    pub fn code(self) -> i64 {
        match self {
            MediaStatus::Processing => 0,
            MediaStatus::Ready => 1,
            MediaStatus::Failed => 2,
            MediaStatus::Other(c) => c,
        }
    }

    /// Whether the file is processed and usable.
    #[must_use]
    pub fn is_ready(self) -> bool {
        self == MediaStatus::Ready
    }
}

impl From<i64> for MediaStatus {
    fn from(code: i64) -> Self {
        match code {
            0 => MediaStatus::Processing,
            1 => MediaStatus::Ready,
            2 => MediaStatus::Failed,
            other => MediaStatus::Other(other),
        }
    }
}

impl Serialize for MediaStatus {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_i64(self.code())
    }
}

impl<'de> Deserialize<'de> for MediaStatus {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        Ok(MediaStatus::from(lenient_i64(d)?))
    }
}

/// The outcome of deleting a media file.
#[derive(Clone, PartialEq, Eq, Default, Deserialize, Serialize)]
#[non_exhaustive]
pub struct MediaDeletion {
    /// The identifier that was deleted.
    #[serde(default, deserialize_with = "lenient_string")]
    pub id: String,
    /// Whether the file is now gone.
    #[serde(default, deserialize_with = "lenient_bool")]
    pub deleted: bool,
}

// Catch wrong file types locally. A matching prefix does not validate
// container contents, codecs, duration or safety for a media decoder.
fn matches_signature(mime: &str, bytes: &[u8]) -> bool {
    match mime {
        "image/jpeg" => bytes.starts_with(&[0xff, 0xd8, 0xff]),
        "image/gif" => bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a"),
        "video/mp4" => bytes.len() >= 16 && bytes.get(4..8) == Some(b"ftyp"),
        _ => false,
    }
}

/// Maps the extensions Kavenegar accepts to their MIME types.
fn guess_mime(file_name: &str) -> Option<&'static str> {
    let (stem, extension) = file_name.rsplit_once('.')?;
    if stem.trim_matches(['.', ' ']).is_empty() {
        return None;
    }
    match extension.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "mp4" => Some("video/mp4"),
        _ => None,
    }
}

private_debug!(Media, MediaReview, MediaDeletion);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mime_is_guessed_from_the_extension() {
        assert_eq!(guess_mime("sample.jpg"), Some("image/jpeg"));
        assert_eq!(guess_mime("SAMPLE.JPEG"), Some("image/jpeg"));
        assert_eq!(guess_mime("clip.mp4"), Some("video/mp4"));
        assert_eq!(guess_mime("art.gif"), Some("image/gif"));
        assert_eq!(guess_mime("notes.txt"), None);
        // A bare name is not an extension.
        assert_eq!(guess_mime("jpg"), None);
    }

    #[test]
    fn media_decodes_the_documented_payload() {
        let json = r#"{
            "id":"3fa85f64-5717-4562-b3fc-2c963f66afa6","name":"sample.jpg",
            "mime_type":"image/jpeg","extension":"jpg","size":2048576,"duration":0,
            "resolution":"1800x600","status":1,"status_desc":"تایید شده",
            "review":{"status":1,"status_desc":"تایید شده","reason":0,"reason_desc":""}
        }"#;
        let media: Media = serde_json::from_str(json).unwrap();

        assert_eq!(media.id, "3fa85f64-5717-4562-b3fc-2c963f66afa6");
        assert_eq!(media.size, 2048576);
        assert!(media.status.is_ready());
        assert!(media.review.unwrap().is_approved());
    }

    #[test]
    fn media_tolerates_nulls_and_quoted_numbers() {
        let json = r#"{"id":"abc","name":"clip.mp4","mime_type":"video/mp4",
                       "extension":"mp4","size":"2048","duration":12,"resolution":null,
                       "status":"0","status_desc":null}"#;
        let media: Media = serde_json::from_str(json).unwrap();
        assert_eq!(media.size, 2048);
        assert_eq!(media.resolution, "");
        assert_eq!(media.status, MediaStatus::Processing);
        assert!(media.review.is_none());

        let gone: MediaDeletion = serde_json::from_str(r#"{"id":"abc","deleted":"true"}"#).unwrap();
        assert!(gone.deleted);
    }

    #[test]
    fn status_round_trips_as_a_number_and_invalid_deletion_flags_fail() {
        for status in [MediaStatus::Ready, MediaStatus::Other(67)] {
            let json = serde_json::to_string(&status).unwrap();
            assert_eq!(json, status.code().to_string());
            assert_eq!(serde_json::from_str::<MediaStatus>(&json).unwrap(), status);
        }
        assert!(serde_json::from_str::<MediaDeletion>(r#"{"deleted":2}"#).is_err());
        assert!(serde_json::from_str::<MediaDeletion>(r#"{"deleted":-1}"#).is_err());
    }

    #[test]
    fn large_totals_do_not_wrap_or_hide_following_pages() {
        let listing = MediaListing {
            page: 1,
            size: 2,
            total: i64::MAX,
            list: vec![],
        };
        assert_eq!(listing.into_page().total_pages, i64::MAX / 2 + 1);
    }

    #[test]
    fn listing_derives_its_page_count() {
        let listing = MediaListing {
            page: 2,
            size: 50,
            total: 120,
            list: Vec::new(),
        };
        let page = listing.into_page();

        assert_eq!(page.total_pages, 3);
        assert_eq!(page.current_page, 2);
        assert!(page.has_more());
    }

    #[test]
    fn an_empty_listing_still_reports_one_page() {
        let listing = MediaListing {
            page: 0,
            size: 0,
            total: 0,
            list: Vec::new(),
        };
        let page = listing.into_page();

        assert_eq!(page.current_page, 1);
        assert_eq!(page.total_pages, 1);
        assert!(!page.has_more());
    }
}
