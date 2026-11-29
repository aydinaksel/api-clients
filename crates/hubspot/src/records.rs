use std::collections::BTreeMap;
use std::fmt::{self, Display, Formatter};

use reqwest::Method;
use serde::{Deserialize, Serialize};
use tracing::{Level, event};

use crate::client::{API_VERSION, HubSpot};
use crate::error::Error;

const MAXIMUM_PAGE_SIZE: &str = "100";
const MAXIMUM_BATCH_SIZE: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ObjectType {
    Companies,
    Contacts,
}

impl ObjectType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Companies => "companies",
            Self::Contacts => "contacts",
        }
    }
}

impl Display for ObjectType {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RecordId(String);

impl RecordId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Display for RecordId {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct Record {
    pub id: RecordId,
    #[serde(default)]
    pub properties: BTreeMap<String, Option<String>>,
}

impl Record {
    pub fn property(&self, name: &str) -> Option<&str> {
        self.properties.get(name).and_then(Option::as_deref)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordUpsert {
    id_value: String,
    properties: BTreeMap<String, String>,
}

impl RecordUpsert {
    pub fn new(id_value: impl Into<String>) -> Self {
        Self {
            id_value: id_value.into(),
            properties: BTreeMap::new(),
        }
    }

    #[must_use]
    pub fn property(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.properties.insert(name.into(), value.into());
        self
    }

    pub fn id_value(&self) -> &str {
        &self.id_value
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct BatchFailure {
    pub category: String,
    pub message: String,
    pub context: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct UpsertOutcome {
    pub upserted: Vec<Record>,
    pub failed: Vec<BatchFailure>,
}

#[derive(Deserialize)]
struct RecordPage {
    results: Vec<Record>,
    paging: Option<Paging>,
}

#[derive(Deserialize)]
struct Paging {
    next: Option<NextPage>,
}

#[derive(Deserialize)]
struct NextPage {
    after: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UpsertInput<'a> {
    id_property: &'a str,
    id: &'a str,
    properties: &'a BTreeMap<String, String>,
}

#[derive(Serialize)]
struct UpsertRequest<'a> {
    inputs: Vec<UpsertInput<'a>>,
}

#[derive(Deserialize)]
struct UpsertResponse {
    #[serde(default)]
    results: Vec<Record>,
    #[serde(default)]
    errors: Vec<BatchErrorBody>,
}

#[derive(Deserialize)]
struct BatchErrorBody {
    category: String,
    message: String,
    #[serde(default)]
    context: BTreeMap<String, Vec<String>>,
}

impl HubSpot {
    pub async fn records(
        &self,
        object_type: ObjectType,
        property_names: &[&str],
    ) -> Result<Vec<Record>, Error> {
        let path = format!("crm/objects/{API_VERSION}/{object_type}");
        let properties = property_names.join(",");
        let mut records = Vec::new();
        let mut after: Option<String> = None;
        loop {
            let mut request = self.request(Method::GET, &path)?.query(&[
                ("limit", MAXIMUM_PAGE_SIZE),
                ("properties", properties.as_str()),
            ]);
            if let Some(cursor) = &after {
                request = request.query(&[("after", cursor)]);
            }
            let page: RecordPage = self.send(request).await?;
            records.extend(page.results);
            after = page
                .paging
                .and_then(|paging| paging.next)
                .map(|next| next.after);
            if after.is_none() {
                event!(
                    name: "hubspot.records.read",
                    Level::DEBUG,
                    hubspot.object_type = object_type.as_str(),
                    records.count = records.len(),
                    "read {{records.count}} HubSpot {{hubspot.object_type}}",
                );
                return Ok(records);
            }
        }
    }

    pub async fn upsert_records(
        &self,
        object_type: ObjectType,
        id_property: &str,
        upserts: &[RecordUpsert],
    ) -> Result<UpsertOutcome, Error> {
        let path = format!("crm/objects/{API_VERSION}/{object_type}/batch/upsert");
        let mut outcome = UpsertOutcome::default();
        for chunk in upserts.chunks(MAXIMUM_BATCH_SIZE) {
            let inputs = chunk
                .iter()
                .map(|upsert| UpsertInput {
                    id_property,
                    id: &upsert.id_value,
                    properties: &upsert.properties,
                })
                .collect();
            let request = self
                .request(Method::POST, &path)?
                .json(&UpsertRequest { inputs });
            let response: UpsertResponse = self.send(request).await?;
            outcome.upserted.extend(response.results);
            outcome
                .failed
                .extend(response.errors.into_iter().map(|error| BatchFailure {
                    category: error.category,
                    message: error.message,
                    context: error.context,
                }));
        }
        event!(
            name: "hubspot.records.upsert",
            Level::DEBUG,
            hubspot.object_type = object_type.as_str(),
            records.upserted = outcome.upserted.len(),
            records.failed = outcome.failed.len(),
            "upserted {{records.upserted}} HubSpot {{hubspot.object_type}}, {{records.failed}} failed",
        );
        Ok(outcome)
    }
}
