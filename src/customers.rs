//! [Customer management](https://kavenegar.com/customers.html) for eligible master accounts.
//!
//! Enable the `customers` feature explicitly. The master key belongs in
//! [`Kavenegar`]. Child credentials are passed in POST form fields. Keep
//! returned customer records private. Server messages and diagnostic excerpts
//! from these endpoints are suppressed even when diagnostics are enabled.
//!
//! ```no_run
//! # async fn run(client: kavenegar::Kavenegar) -> kavenegar::Result<()> {
//! let customer = client.customers().fetch_by_local_id("order-42").await?;
//! let child = kavenegar::Kavenegar::builder(customer.api_key()).build()?;
//! # let _ = child;
//! # Ok(())
//! # }
//! ```

use serde::{Deserialize, Deserializer};

use crate::check;
use crate::client::{Kavenegar, Verb};
use crate::de::{lenient_i64, lenient_opt_string, lenient_string, required_i64};
use crate::error::{Error, Result};

const MODULE: &str = "client";
type Form = Vec<(&'static str, String)>;

/// Access granted to a child account when creating or updating it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum CustomerStatus {
    /// Service disabled.
    Disabled = 0,
    /// Service enabled with console login.
    Enabled = 1,
    /// Service enabled without console login.
    ApiOnly = 2,
}

/// Exactly one selector for rotating a child key.
#[derive(Clone, Copy)]
pub enum CustomerId<'a> {
    /// The current child API key.
    ApiKey(&'a str),
    /// The local ID supplied when the child was created.
    LocalId(&'a str),
}

/// Fields sent to `client/add`. Start with [`NewCustomer::new`].
#[non_exhaustive]
pub struct NewCustomer<'a> {
    /// Unique username.
    pub username: &'a str,
    /// Initial console password. Treat as secret.
    pub password: &'a str,
    /// Customer display name.
    pub full_name: &'a str,
    /// Initial access level.
    pub status: CustomerStatus,
    /// Minimum customer top-up, in rials.
    pub minimum_allowed_credit: i32,
    /// Identifier in your database, unique within this master account.
    pub local_id: Option<&'a str>,
    /// Initial allocation from the master account, in rials.
    pub credit: Option<i64>,
    /// Pricing plan. Required if the master has no default plan.
    pub plan_id: Option<i32>,
    /// Contact number.
    pub mobile: Option<&'a str>,
    /// Individual lines to assign.
    pub lines: Option<&'a [&'a str]>,
    /// Unix expiry time in seconds.
    pub expire_date: Option<i64>,
    /// Whether this customer may use the parent's lines.
    pub can_use_parent_lines: Option<bool>,
}

impl<'a> NewCustomer<'a> {
    /// Supplies all required fields. Optional permissions remain unset.
    #[must_use]
    pub fn new(
        username: &'a str,
        password: &'a str,
        full_name: &'a str,
        status: CustomerStatus,
        minimum_allowed_credit: i32,
    ) -> Self {
        Self {
            username,
            password,
            full_name,
            status,
            minimum_allowed_credit,
            local_id: None,
            credit: None,
            plan_id: None,
            mobile: None,
            lines: None,
            expire_date: None,
            can_use_parent_lines: None,
        }
    }
}

/// Changes to an existing customer. Only `Some` fields are sent.
/// The local ID and key cannot be edited using `client/update`.
#[derive(Default)]
pub struct CustomerUpdate<'a> {
    /// Replacement username.
    pub username: Option<&'a str>,
    /// New console password.
    pub password: Option<&'a str>,
    /// New customer display name.
    pub full_name: Option<&'a str>,
    /// New access level.
    pub status: Option<CustomerStatus>,
    /// Minimum customer top-up, in rials.
    pub minimum_allowed_credit: Option<i32>,
    /// Contact number.
    pub mobile: Option<&'a str>,
    /// Replacement set of assigned lines.
    pub lines: Option<&'a [&'a str]>,
    /// Unix expiry time in seconds.
    pub expire_date: Option<i64>,
    /// Whether this customer may use the parent's lines.
    pub can_use_parent_lines: Option<bool>,
    /// Permission to include links in messages.
    pub enable_link: Option<bool>,
    /// Permission to top up the account.
    pub can_charge: Option<bool>,
}

/// A customer account. This type deliberately omits the password hash
/// returned by the service and has no `Serialize` implementation.
#[derive(Deserialize)]
#[non_exhaustive]
pub struct Customer {
    #[serde(rename = "apikey", alias = "apiKey", deserialize_with = "child_key")]
    api_key: zeroize::Zeroizing<String>,
    /// Login name.
    #[serde(default, deserialize_with = "lenient_string")]
    pub username: String,
    /// Display name.
    #[serde(rename = "fullname", default, deserialize_with = "lenient_string")]
    pub full_name: String,
    /// Your identifier, preserved as text.
    #[serde(rename = "localid", default, deserialize_with = "lenient_opt_string")]
    pub local_id: Option<String>,
    /// Current balance, in rials.
    #[serde(rename = "remaincredit", deserialize_with = "required_i64")]
    pub remaining_credit: i64,
    /// Server status, e.g. `Approved` or `Removed`. This can differ from the input code.
    #[serde(default, deserialize_with = "lenient_string")]
    pub status: String,
    /// Contact number.
    #[serde(default, deserialize_with = "lenient_opt_string")]
    pub mobile: Option<String>,
    /// Plan name.
    #[serde(rename = "pricingname", default, deserialize_with = "lenient_string")]
    pub pricing_name: String,
    /// Persian SMS tariff as supplied by the service.
    #[serde(
        rename = "smsfarsicost",
        default,
        deserialize_with = "lenient_opt_string"
    )]
    pub sms_farsi_cost: Option<String>,
    /// English SMS tariff.
    #[serde(
        rename = "smsenglishcost",
        default,
        deserialize_with = "lenient_opt_string"
    )]
    pub sms_english_cost: Option<String>,
    /// Local voice tariff.
    #[serde(
        rename = "calllocalcost",
        default,
        deserialize_with = "lenient_opt_string"
    )]
    pub call_local_cost: Option<String>,
    /// Unix expiry time. Zero and `9999/12/31` (also at midnight) indicate no expiry.
    #[serde(rename = "expiredate", default, deserialize_with = "customer_expiry")]
    pub expire_date: i64,
    /// Last console login as a Unix timestamp, or zero when absent.
    #[serde(rename = "lastlogindate", default, deserialize_with = "lenient_i64")]
    pub last_login_date: i64,
    /// Assigned lines as a comma-separated string.
    #[serde(
        rename = "assignedlines",
        default,
        deserialize_with = "lenient_opt_string"
    )]
    pub assigned_lines: Option<String>,
    /// Minimum customer top-up, in rials.
    #[serde(
        rename = "mininumallowedcredit",
        alias = "minimumallowedcredit",
        default,
        deserialize_with = "lenient_i64"
    )]
    pub minimum_allowed_credit: i64,
}

fn customer_expiry<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<i64, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Expiry {
        Unix(i64),
        Text(String),
    }
    match Option::<Expiry>::deserialize(d)? {
        None => Ok(0),
        Some(Expiry::Unix(timestamp)) => Ok(timestamp),
        Some(Expiry::Text(text)) => match text.trim() {
            "" | "9999/12/31" | "9999/12/31 00:00:00" => Ok(0),
            value => value
                .parse()
                .map_err(|_| serde::de::Error::custom("invalid customer expiry")),
        },
    }
}

fn child_key<'de, D: Deserializer<'de>>(
    d: D,
) -> std::result::Result<zeroize::Zeroizing<String>, D::Error> {
    let key = zeroize::Zeroizing::new(String::deserialize(d)?);
    check::api_key("api_key", &key).map_err(serde::de::Error::custom)?;
    Ok(key)
}

/// A validated child key recovered from an otherwise unreadable customer record.
/// Its presence does not confirm the balance, identity or other account details.
/// Keep it private and reconcile the operation before retrying.
#[derive(Deserialize)]
pub struct RecoveredCustomerKey {
    #[serde(rename = "apikey", alias = "apiKey", deserialize_with = "child_key")]
    api_key: zeroize::Zeroizing<String>,
}

impl RecoveredCustomerKey {
    /// Explicitly access the recovered credential. Never log this value.
    #[must_use]
    pub fn api_key(&self) -> &str {
        &self.api_key
    }
}

impl Customer {
    /// Returns the child credential. Keep this value out of logs.
    #[must_use]
    pub fn api_key(&self) -> &str {
        &self.api_key
    }
}

private_debug!(
    Customer,
    RecoveredCustomerKey,
    CustomerId<'_>,
    NewCustomer<'_>,
    CustomerUpdate<'_>
);

fn field(name: &'static str, value: &str) -> Result<(&'static str, String)> {
    if value.trim().is_empty() || value.contains(char::is_control) {
        return Err(Error::invalid(
            name,
            "use a non-empty value without control characters",
        ));
    }
    Ok((name, value.to_owned()))
}

impl CustomerId<'_> {
    fn parameter(self) -> Result<(&'static str, String)> {
        match self {
            Self::ApiKey(key) => {
                check::api_key("api_key", key)?;
                Ok(("apikey", key.to_owned()))
            }
            Self::LocalId(id) => field("localid", id),
        }
    }
}

impl CustomerUpdate<'_> {
    fn form(self) -> Result<Form> {
        let mut params = Form::new();
        for (name, value) in [
            ("username", self.username),
            ("password", self.password),
            ("fullname", self.full_name),
        ] {
            if let Some(value) = value {
                params.push(field(name, value)?);
            }
        }
        if let Some(mobile) = self.mobile {
            check::number("mobile", mobile)?;
            params.push(("mobile", mobile.to_owned()));
        }
        if let Some(status) = self.status {
            params.push(("status", (status as u8).to_string()));
        }
        if let Some(min) = self.minimum_allowed_credit {
            if min < 0 {
                return Err(Error::invalid(
                    "minimum_allowed_credit",
                    "must not be negative",
                ));
            }
            // The spelling with "nin" is part of the published wire contract.
            params.push(("mininumallowedcredit", min.to_string()));
        }
        if let Some(lines) = self.lines {
            if lines.is_empty() {
                return Err(Error::invalid("lines", "supply at least one line"));
            }
            for line in lines {
                check::number("lines", line)?;
            }
            params.push(("lines", lines.join(",")));
        }
        if let Some(date) = self.expire_date {
            if date <= 0 {
                return Err(Error::invalid(
                    "expire_date",
                    "use a positive Unix timestamp",
                ));
            }
            params.push(("expiredate", date.to_string()));
        }
        for (name, value) in [
            ("canuseparentlines", self.can_use_parent_lines),
            ("enablelink", self.enable_link),
            ("cancharge", self.can_charge),
        ] {
            if let Some(enabled) = value {
                params.push((name, enabled.to_string()));
            }
        }
        Ok(params)
    }
}

/// Operations on child accounts, from [`Kavenegar::customers`].
#[derive(Clone, Copy, Debug)]
pub struct CustomerService<'a> {
    client: &'a Kavenegar,
}

impl<'a> CustomerService<'a> {
    pub(crate) fn new(client: &'a Kavenegar) -> Self {
        Self { client }
    }

    async fn one(self, method: &'static str, params: Form) -> Result<Customer> {
        self.client
            .call_one(Verb::Post, MODULE, method, params)
            .await
    }

    /// Creates a child account, optionally allocating credit.
    /// On [`Error::IncompleteCustomer`], secure the recovered key before
    /// checking the account. Repeating the operation can charge twice.
    pub async fn add(self, customer: NewCustomer<'_>) -> Result<Customer> {
        let mut params = CustomerUpdate {
            username: Some(customer.username),
            password: Some(customer.password),
            full_name: Some(customer.full_name),
            status: Some(customer.status),
            minimum_allowed_credit: Some(customer.minimum_allowed_credit),
            mobile: customer.mobile,
            lines: customer.lines,
            expire_date: customer.expire_date,
            can_use_parent_lines: customer.can_use_parent_lines,
            ..Default::default()
        }
        .form()?;
        if let Some(id) = customer.local_id {
            params.push(CustomerId::LocalId(id).parameter()?);
        }
        if let Some(credit) = customer.credit {
            if credit < 0 {
                return Err(Error::invalid(
                    "credit",
                    "initial credit must not be negative",
                ));
            }
            params.push(("credit", credit.to_string()));
        }
        if let Some(plan) = customer.plan_id {
            if plan <= 0 {
                return Err(Error::invalid("plan_id", "must be positive"));
            }
            params.push(("planid", plan.to_string()));
        }
        self.one("add", params).await
    }

    /// Changes only the supplied fields. Empty updates fail locally.
    pub async fn update(self, api_key: &str, changes: CustomerUpdate<'_>) -> Result<Customer> {
        let mut params = changes.form()?;
        if params.is_empty() {
            return Err(Error::invalid("changes", "supply at least one field"));
        }
        params.push(CustomerId::ApiKey(api_key).parameter()?);
        self.one("update", params).await
    }

    /// Looks up a customer by child key.
    pub async fn fetch(self, api_key: &str) -> Result<Customer> {
        self.one("fetch", vec![CustomerId::ApiKey(api_key).parameter()?])
            .await
    }

    /// Looks up a customer by your local identifier.
    pub async fn fetch_by_local_id(self, local_id: &str) -> Result<Customer> {
        self.one(
            "fetchbylocalid",
            vec![CustomerId::LocalId(local_id).parameter()?],
        )
        .await
    }

    /// Retrieves customer records including sensitive child keys.
    /// On [`Error::IncompleteCustomerList`], valid accounts remain available
    /// alongside the rejected positions. Each recoverable key is paired with
    /// the original zero-based row index. Missing credit is never assumed to be zero.
    pub async fn list(self) -> Result<Vec<Customer>> {
        self.client
            .call_batch(MODULE, "list", Vec::new(), |rows| {
                let mut customers = Vec::new();
                let mut invalid_indices = Vec::new();
                let mut recovered_keys = Vec::new();
                for (index, row) in rows.into_iter().enumerate() {
                    match serde_json::from_str::<crate::de::Object<Customer>>(row.get()) {
                        Ok(record) => customers.push(record.0),
                        Err(_) => {
                            invalid_indices.push(index);
                            if let Ok(crate::de::Object(key)) =
                                serde_json::from_str::<crate::de::Object<RecoveredCustomerKey>>(
                                    row.get(),
                                )
                            {
                                recovered_keys.push((index, key));
                            }
                        }
                    }
                }
                if invalid_indices.is_empty() {
                    Ok(customers)
                } else {
                    Err(Error::IncompleteCustomerList {
                        customers,
                        invalid_indices,
                        recovered_keys,
                    })
                }
            })
            .await
    }

    /// Transfers credit in rials. Positive amounts fund the customer and
    /// negative amounts withdraw credit. The minimum magnitude is 1,000.
    /// The customer can see `description`. Check the transaction history
    /// before retrying an ambiguous result to avoid a second transfer.
    pub async fn charge_credit(
        self,
        api_key: &str,
        credit: i64,
        description: Option<&str>,
        vat: Option<bool>,
    ) -> Result<Customer> {
        if credit.unsigned_abs() < 1_000 {
            return Err(Error::invalid(
                "credit",
                "transfer at least 1000 rials in either direction",
            ));
        }
        let mut params = vec![
            CustomerId::ApiKey(api_key).parameter()?,
            ("credit", credit.to_string()),
        ];
        if let Some(desc) = description {
            params.push(field("desc", desc)?);
        }
        if let Some(vat) = vat {
            params.push(("vat", u8::from(vat).to_string()));
        }
        self.one("chargecredit", params).await
    }

    /// Changes the customer's service and login access.
    pub async fn set_status(self, api_key: &str, status: CustomerStatus) -> Result<Customer> {
        self.one(
            "setstatus",
            vec![
                CustomerId::ApiKey(api_key).parameter()?,
                ("status", (status as u8).to_string()),
            ],
        )
        .await
    }

    /// Replaces the child API key. Store the returned credential securely.
    /// On [`Error::IncompleteCustomer`], secure the recovered key. Reconcile
    /// by local ID before retrying an uncertain rotation.
    pub async fn renew_key(self, customer: CustomerId<'_>) -> Result<Customer> {
        self.one("renewkey", vec![customer.parameter()?]).await
    }
}
