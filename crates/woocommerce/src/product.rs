use std::fmt::{self, Display, Formatter};

use chrono::NaiveDateTime;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::price::{self, PriceChange};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ProductId(u64);

impl ProductId {
    pub fn new(id: u64) -> Self {
        Self(id)
    }

    pub fn get(self) -> u64 {
        self.0
    }
}

impl Display for ProductId {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum ProductKind {
    Simple,
    Variable,
    Grouped,
    External,
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum ProductStatus {
    Publish,
    Future,
    Draft,
    Pending,
    Private,
    Trash,
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StockStatus {
    InStock,
    OutOfStock,
    OnBackorder,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[non_exhaustive]
pub struct MetaData {
    pub id: u64,
    pub key: String,
    pub value: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[non_exhaustive]
pub struct Product {
    pub id: ProductId,
    pub name: String,
    pub sku: String,
    #[serde(rename = "type")]
    pub kind: ProductKind,
    pub status: ProductStatus,
    pub manage_stock: bool,
    pub stock_quantity: Option<i64>,
    pub stock_status: StockStatus,
    #[serde(deserialize_with = "price::deserialize_optional")]
    pub price: Option<Decimal>,
    #[serde(deserialize_with = "price::deserialize_optional")]
    pub regular_price: Option<Decimal>,
    #[serde(deserialize_with = "price::deserialize_optional")]
    pub sale_price: Option<Decimal>,
    #[serde(default)]
    pub date_modified_gmt: Option<NaiveDateTime>,
    #[serde(default)]
    pub meta_data: Vec<MetaData>,
}

impl Product {
    pub fn meta_value(&self, key: &str) -> Option<&serde_json::Value> {
        self.meta_data
            .iter()
            .find(|entry| entry.key == key)
            .map(|entry| &entry.value)
    }

    pub fn meta_text(&self, key: &str) -> Option<&str> {
        self.meta_value(key).and_then(serde_json::Value::as_str)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct MetaDataChange {
    key: String,
    value: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProductUpdate {
    id: ProductId,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    regular_price: Option<PriceChange>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sale_price: Option<PriceChange>,
    #[serde(skip_serializing_if = "Option::is_none")]
    manage_stock: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stock_quantity: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stock_status: Option<StockStatus>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    meta_data: Vec<MetaDataChange>,
}

impl ProductUpdate {
    pub fn new(id: ProductId) -> Self {
        Self {
            id,
            name: None,
            regular_price: None,
            sale_price: None,
            manage_stock: None,
            stock_quantity: None,
            stock_status: None,
            meta_data: Vec::new(),
        }
    }

    pub fn id(&self) -> ProductId {
        self.id
    }

    #[must_use]
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    #[must_use]
    pub fn regular_price(mut self, price: Decimal) -> Self {
        self.regular_price = Some(PriceChange::Set(price));
        self
    }

    #[must_use]
    pub fn sale_price(mut self, price: Decimal) -> Self {
        self.sale_price = Some(PriceChange::Set(price));
        self
    }

    #[must_use]
    pub fn clear_sale_price(mut self) -> Self {
        self.sale_price = Some(PriceChange::Clear);
        self
    }

    #[must_use]
    pub fn managed_stock_quantity(mut self, quantity: i64) -> Self {
        self.manage_stock = Some(true);
        self.stock_quantity = Some(quantity);
        self
    }

    #[must_use]
    pub fn stock_status(mut self, status: StockStatus) -> Self {
        self.stock_status = Some(status);
        self
    }

    #[must_use]
    pub fn meta_value(mut self, key: impl Into<String>, value: serde_json::Value) -> Self {
        self.meta_data.push(MetaDataChange {
            key: key.into(),
            value,
        });
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ProductUpdateFailure {
    pub id: ProductId,
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Default)]
#[non_exhaustive]
pub struct BatchOutcome {
    pub updated: Vec<Product>,
    pub failed: Vec<ProductUpdateFailure>,
}

#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ProductPage {
    pub products: Vec<Product>,
    pub total_pages: u32,
}
