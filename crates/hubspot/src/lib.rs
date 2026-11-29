mod client;
mod error;
mod properties;
mod records;

pub use client::HubSpot;
pub use error::Error;
pub use properties::{DropdownProperty, Property, PropertyOption};
pub use records::{BatchFailure, ObjectType, Record, RecordId, RecordUpsert, UpsertOutcome};
