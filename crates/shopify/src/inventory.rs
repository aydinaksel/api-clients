use tracing::{Level, event};

use crate::client::Shopify;
use crate::error::{Error, UserError, enum_name, reject_user_errors};
use crate::ids::{InventoryItemId, LocationId};
use crate::operations::{SetInventoryQuantities, set_inventory_quantities};

const AVAILABLE_QUANTITY_NAME: &str = "available";
const CORRECTION_REASON: &str = "correction";
const MAXIMUM_QUANTITIES_PER_MUTATION: usize = 250;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InventoryQuantity {
    pub inventory_item_id: InventoryItemId,
    pub location_id: LocationId,
    pub quantity: i64,
}

impl Shopify {
    pub async fn set_available_quantities(
        &self,
        quantities: &[InventoryQuantity],
        reference_document_uri: Option<&str>,
    ) -> Result<(), Error> {
        for chunk in quantities.chunks(MAXIMUM_QUANTITIES_PER_MUTATION) {
            let variables = set_inventory_quantities::Variables {
                idempotency_key: uuid::Uuid::new_v4().to_string(),
                input: set_inventory_quantities::InventorySetQuantitiesInput {
                    name: AVAILABLE_QUANTITY_NAME.to_owned(),
                    reason: CORRECTION_REASON.to_owned(),
                    reference_document_uri: reference_document_uri.map(str::to_owned),
                    quantities: chunk.iter().map(quantity_input).collect(),
                },
            };
            let data = self.execute::<SetInventoryQuantities>(variables).await?;
            let user_errors = data
                .inventory_set_quantities
                .map(|payload| {
                    payload
                        .user_errors
                        .into_iter()
                        .map(inventory_user_error)
                        .collect()
                })
                .unwrap_or_default();
            reject_user_errors(user_errors)?;
        }
        event!(
            name: "shopify.inventory.set",
            Level::DEBUG,
            quantities.count = quantities.len(),
            "set {{quantities.count}} Shopify available quantities",
        );
        Ok(())
    }
}

fn quantity_input(
    quantity: &InventoryQuantity,
) -> set_inventory_quantities::InventoryQuantityInput {
    set_inventory_quantities::InventoryQuantityInput {
        inventory_item_id: quantity.inventory_item_id.as_str().to_owned(),
        location_id: quantity.location_id.as_str().to_owned(),
        quantity: quantity.quantity,
        change_from_quantity: None,
    }
}

fn inventory_user_error(
    error: set_inventory_quantities::SetInventoryQuantitiesInventorySetQuantitiesUserErrors,
) -> UserError {
    UserError {
        code: error.code.as_ref().and_then(enum_name),
        field: error.field.unwrap_or_default(),
        message: error.message,
    }
}
