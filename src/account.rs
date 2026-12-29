//! Credit, expiry and account settings.

use std::future::IntoFuture;

use serde::{Deserialize, Serialize};

use crate::client::{BoxFuture, Kavenegar, Verb};
use crate::de::{lenient_i64, lenient_string, required_i64};
use crate::error::{Error, Result};

const MODULE: &str = "account";

/// Entry point for the `account` endpoints, from [`Kavenegar::account`].
#[derive(Debug, Clone, Copy)]
pub struct AccountService<'a> {
    client: &'a Kavenegar,
}

impl<'a> AccountService<'a> {
    pub(crate) fn new(client: &'a Kavenegar) -> Self {
        Self { client }
    }

    /// Reads the remaining credit, expiry date and account tier.
    ///
    /// ```no_run
    /// # async fn run(client: kavenegar::Kavenegar) -> Result<(), kavenegar::Error> {
    /// let info = client.account().info().await?;
    /// println!("{} Rials remaining", info.remaining_credit);
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`Error::Api`] when Kavenegar refuses the request, or
    /// another [`Error`] if it cannot be sent or decoded.
    pub async fn info(self) -> Result<AccountInfo> {
        self.client
            .call_one(Verb::Post, MODULE, "info", Vec::new())
            .await
    }

    /// Reads the current account settings, changing nothing.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Api`] when Kavenegar refuses the request, or
    /// another [`Error`] if it cannot be sent or decoded.
    pub async fn config(self) -> Result<AccountConfig> {
        // Documented as a parameterless GET.
        self.client
            .call_one(Verb::Get, MODULE, "config", Vec::new())
            .await
    }

    /// Updates account settings. Only the fields you set are sent, and the
    /// full settings are returned as they stand afterwards.
    ///
    /// ```no_run
    /// # use kavenegar::Toggle;
    /// # async fn run(client: kavenegar::Kavenegar) -> Result<(), kavenegar::Error> {
    /// let updated = client
    ///     .account()
    ///     .update_config()
    ///     .default_sender("10004346")
    ///     .api_logs(Toggle::JustFaults)
    ///     .await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn update_config(self) -> UpdateConfigBuilder<'a> {
        UpdateConfigBuilder {
            client: self.client,
            params: Vec::new(),
        }
    }
}

/// The account state returned by `account/info`.
#[derive(Clone, PartialEq, Eq, Default, Deserialize, Serialize)]
#[non_exhaustive]
pub struct AccountInfo {
    /// Remaining credit in Rials.
    #[serde(rename = "remaincredit", deserialize_with = "required_i64")]
    pub remaining_credit: i64,
    /// Account expiry, as a Unix timestamp. Kavenegar describes this as a
    /// security measure for sub-accounts, not a deadline to act on.
    #[serde(rename = "expiredate", default, deserialize_with = "lenient_i64")]
    pub expire_date: i64,
    /// Account tier: `master` or `child`.
    #[serde(rename = "type", default, deserialize_with = "lenient_string")]
    pub account_type: String,
}

/// The settings returned and accepted by `account/config`.
#[derive(Clone, PartialEq, Eq, Default, Deserialize, Serialize)]
#[non_exhaustive]
pub struct AccountConfig {
    /// API logging mode: `enabled`, `disabled` or `justfaults`.
    #[serde(rename = "apilogs", default, deserialize_with = "lenient_string")]
    pub api_logs: String,
    /// Daily report mode.
    #[serde(rename = "dailyreport", default, deserialize_with = "lenient_string")]
    pub daily_report: String,
    /// Debug mode. While enabled, sends are accepted but never delivered.
    #[serde(rename = "debugmode", default, deserialize_with = "lenient_string")]
    pub debug_mode: String,
    /// The line used when a send omits a sender.
    #[serde(rename = "defaultsender", default, deserialize_with = "lenient_string")]
    pub default_sender: String,
    /// Credit threshold, in Rials, that triggers an alert.
    #[serde(rename = "mincreditalarm", default, deserialize_with = "lenient_i64")]
    pub min_credit_alarm: i64,
    /// Whether undelivered messages are resent automatically. The API has
    /// been seen to report this as `true` as well as `enabled`.
    #[serde(rename = "resendfailed", default, deserialize_with = "lenient_string")]
    pub resend_failed: String,
}

/// A toggle accepted by several `account/config` fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Toggle {
    /// Turn the feature on.
    Enabled,
    /// Turn the feature off.
    Disabled,
    /// Report only failures. Not valid for every field.
    JustFaults,
}

impl Toggle {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Toggle::Enabled => "enabled",
            Toggle::Disabled => "disabled",
            Toggle::JustFaults => "justfaults",
        }
    }
}

/// Builds a call to `account/config`. Await it to apply the changes.
#[must_use = "the settings are only applied when the builder is awaited"]
pub struct UpdateConfigBuilder<'a> {
    client: &'a Kavenegar,
    params: Vec<(&'static str, String)>,
}

impl std::fmt::Debug for UpdateConfigBuilder<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UpdateConfigBuilder")
            .field("settings", &self.params.len())
            .finish_non_exhaustive()
    }
}

impl<'a> UpdateConfigBuilder<'a> {
    // Match other builders: the last setter wins. Never send duplicate keys.
    fn set(&mut self, parameter: &'static str, value: String) {
        self.params.retain(|(name, _)| *name != parameter);
        self.params.push((parameter, value));
    }

    /// Controls whether API calls are logged.
    pub fn api_logs(mut self, value: Toggle) -> Self {
        self.set("apilogs", value.as_str().to_owned());
        self
    }

    /// Requests a change to daily reporting. This field occurs in the
    /// sample response but is absent from the published input table.
    /// Verify the returned setting before relying on it.
    pub fn daily_report(mut self, value: Toggle) -> Self {
        self.set("dailyreport", value.as_str().to_owned());
        self
    }

    /// Controls debug mode. While enabled, sends are accepted and charged
    /// nothing, but no message is delivered — useful for testing your code.
    pub fn debug_mode(mut self, value: Toggle) -> Self {
        self.set("debugmode", value.as_str().to_owned());
        self
    }

    /// Sets the line used when a send omits a sender.
    pub fn default_sender(mut self, sender: impl Into<String>) -> Self {
        self.set("defaultsender", sender.into());
        self
    }

    /// Sets the credit threshold, in Rials, that triggers a low-balance alert.
    pub fn min_credit_alarm(mut self, rials: i64) -> Self {
        self.set("mincreditalarm", rials.to_string());
        self
    }

    /// Controls whether failed messages are resent automatically.
    pub fn resend_failed(mut self, value: Toggle) -> Self {
        self.set("resendfailed", value.as_str().to_owned());
        self
    }
}

impl<'a> IntoFuture for UpdateConfigBuilder<'a> {
    type Output = Result<AccountConfig>;
    type IntoFuture = BoxFuture<'a, Result<AccountConfig>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            if self.params.is_empty() {
                return Err(Error::invalid(
                    "settings",
                    "set at least one account setting",
                ));
            }
            for &(name, ref value) in &self.params {
                match name {
                    "defaultsender" => crate::check::number("default_sender", value)?,
                    "mincreditalarm" if value.starts_with('-') => {
                        return Err(Error::invalid("min_credit_alarm", "must not be negative"));
                    }
                    "dailyreport" | "debugmode" | "resendfailed" if value == "justfaults" => {
                        return Err(Error::invalid(
                            name,
                            "JustFaults is only supported for api_logs",
                        ));
                    }
                    _ => {}
                }
            }
            self.client
                .call_one(Verb::Post, MODULE, "config", self.params)
                .await
        })
    }
}

private_debug!(AccountInfo, AccountConfig);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_config_sends_only_what_was_set() {
        let c = crate::client::local_test_client();
        let builder = c
            .account()
            .update_config()
            .default_sender("10004346")
            .api_logs(Toggle::JustFaults);

        assert_eq!(builder.params.len(), 2);
        assert_eq!(builder.params[0], ("defaultsender", "10004346".to_owned()));
        assert_eq!(builder.params[1], ("apilogs", "justfaults".to_owned()));
    }

    #[test]
    fn config_decodes_the_documented_payload() {
        // The documented example sends `mincreditalarm` as a string.
        let config: AccountConfig = serde_json::from_str(
            r#"{"apilogs":"justfaults","dailyreport":"disabled","debugmode":"enabled",
                "defaultsender":"10004535","mincreditalarm":"50000","resendfailed":"true"}"#,
        )
        .unwrap();
        assert_eq!(config.min_credit_alarm, 50000);
        assert_eq!(config.default_sender, "10004535");
        assert_eq!(config.resend_failed, "true");
    }

    #[test]
    fn an_untouched_update_sends_nothing() {
        let c = crate::client::local_test_client();
        assert!(c.account().update_config().params.is_empty());
    }
}
