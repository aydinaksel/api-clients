use reqwest::Method;
use serde::{Deserialize, Serialize};

use crate::client::{API_VERSION, HubSpot};
use crate::error::Error;
use crate::records::ObjectType;

const ENUMERATION_TYPE: &str = "enumeration";
const SELECT_FIELD_TYPE: &str = "select";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PropertyOption {
    pub label: String,
    pub value: String,
    #[serde(default)]
    pub display_order: i32,
    #[serde(default)]
    pub hidden: bool,
}

impl PropertyOption {
    pub fn new(label: impl Into<String>, value: impl Into<String>, display_order: i32) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            display_order,
            hidden: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct Property {
    pub name: String,
    pub label: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub field_type: String,
    pub group_name: String,
    #[serde(default)]
    pub options: Vec<PropertyOption>,
    #[serde(default)]
    pub has_unique_value: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DropdownProperty {
    pub name: String,
    pub label: String,
    pub group_name: String,
    pub options: Vec<PropertyOption>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CreatePropertyRequest<'a> {
    name: &'a str,
    label: &'a str,
    group_name: &'a str,
    #[serde(rename = "type")]
    kind: &'a str,
    field_type: &'a str,
    options: &'a [PropertyOption],
}

#[derive(Serialize)]
struct UpdateOptionsRequest<'a> {
    options: &'a [PropertyOption],
}

impl HubSpot {
    pub async fn property(
        &self,
        object_type: ObjectType,
        name: &str,
    ) -> Result<Option<Property>, Error> {
        let request = self.request(
            Method::GET,
            &format!("crm/properties/{API_VERSION}/{object_type}/{name}"),
        )?;
        self.send_optional(request).await
    }

    pub async fn create_dropdown_property(
        &self,
        object_type: ObjectType,
        property: &DropdownProperty,
    ) -> Result<Property, Error> {
        let body = CreatePropertyRequest {
            name: &property.name,
            label: &property.label,
            group_name: &property.group_name,
            kind: ENUMERATION_TYPE,
            field_type: SELECT_FIELD_TYPE,
            options: &property.options,
        };
        let request = self
            .request(
                Method::POST,
                &format!("crm/properties/{API_VERSION}/{object_type}"),
            )?
            .json(&body);
        self.send(request).await
    }

    pub async fn replace_property_options(
        &self,
        object_type: ObjectType,
        name: &str,
        options: &[PropertyOption],
    ) -> Result<Property, Error> {
        let request = self
            .request(
                Method::PATCH,
                &format!("crm/properties/{API_VERSION}/{object_type}/{name}"),
            )?
            .json(&UpdateOptionsRequest { options });
        self.send(request).await
    }
}
