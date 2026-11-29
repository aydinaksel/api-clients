use rust_decimal::Decimal;

use crate::client::Shopify;
use crate::error::{Error, UserError, enum_name, reject_user_errors};
use crate::ids::{ProductId, VariantId};
use crate::operations::{UpdateVariantPrices, update_variant_prices};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariantPrice {
    pub variant_id: VariantId,
    pub price: Decimal,
}

impl Shopify {
    pub async fn update_variant_prices(
        &self,
        product_id: &ProductId,
        prices: &[VariantPrice],
    ) -> Result<(), Error> {
        let variables = update_variant_prices::Variables {
            product_id: product_id.as_str().to_owned(),
            variants: prices.iter().map(price_input).collect(),
        };
        let data = self.execute::<UpdateVariantPrices>(variables).await?;
        let user_errors = data
            .product_variants_bulk_update
            .map(|payload| {
                payload
                    .user_errors
                    .into_iter()
                    .map(price_user_error)
                    .collect()
            })
            .unwrap_or_default();
        reject_user_errors(user_errors)
    }
}

fn price_input(price: &VariantPrice) -> update_variant_prices::ProductVariantsBulkInput {
    update_variant_prices::ProductVariantsBulkInput {
        id: Some(price.variant_id.as_str().to_owned()),
        price: Some(price.price.normalize()),
        barcodes: None,
        compare_at_price: None,
        media_src: None,
        inventory_policy: None,
        inventory_quantities: None,
        quantity_adjustments: None,
        inventory_item: None,
        media_id: None,
        metafields: None,
        option_values: None,
        taxable: None,
        tax_code: None,
        unit_price_measurement: None,
        show_unit_price: None,
        requires_components: None,
        published: None,
    }
}

fn price_user_error(
    error: update_variant_prices::UpdateVariantPricesProductVariantsBulkUpdateUserErrors,
) -> UserError {
    UserError {
        code: error.code.as_ref().and_then(enum_name),
        field: error.field.unwrap_or_default(),
        message: error.message,
    }
}
