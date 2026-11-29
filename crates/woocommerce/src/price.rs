use std::str::FromStr;

use rust_decimal::Decimal;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

const UNSET_PRICE: &str = "";

pub(crate) fn deserialize_optional<'de, D>(deserializer: D) -> Result<Option<Decimal>, D::Error>
where
    D: Deserializer<'de>,
{
    let text = Option::<String>::deserialize(deserializer)?.unwrap_or_default();
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    Decimal::from_str(trimmed)
        .map(Some)
        .map_err(|error| D::Error::custom(format!("price {trimmed:?} is not a decimal: {error}")))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PriceChange {
    Set(Decimal),
    Clear,
}

impl Serialize for PriceChange {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match self {
            Self::Set(price) => serializer.serialize_str(&price.normalize().to_string()),
            Self::Clear => serializer.serialize_str(UNSET_PRICE),
        }
    }
}
