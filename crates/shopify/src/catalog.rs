use rust_decimal::Decimal;
use tracing::{Level, event};

use crate::client::Shopify;
use crate::error::Error;
use crate::ids::{InventoryItemId, LocationId, ProductId, VariantId};
use crate::operations::{Locations, ProductVariants, locations, product_variants};

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Location {
    pub id: LocationId,
    pub name: String,
    pub is_active: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ProductStatus {
    Active,
    Archived,
    Draft,
    Unlisted,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Variant {
    pub id: VariantId,
    pub title: String,
    pub sku: Option<String>,
    pub price: Decimal,
    pub product_id: ProductId,
    pub product_title: String,
    pub product_status: ProductStatus,
    pub inventory_item_id: InventoryItemId,
    pub inventory_tracked: bool,
}

impl Shopify {
    pub async fn locations(&self) -> Result<Vec<Location>, Error> {
        let mut found = Vec::new();
        let mut after = None;
        loop {
            let data = self
                .execute::<Locations>(locations::Variables { after })
                .await?;
            let connection = data.locations;
            found.extend(connection.nodes.into_iter().map(|node| Location {
                id: LocationId::new(node.id),
                name: node.name,
                is_active: node.is_active,
            }));
            if !connection.page_info.has_next_page {
                return Ok(found);
            }
            after = connection.page_info.end_cursor;
        }
    }

    pub async fn variants(&self) -> Result<Vec<Variant>, Error> {
        let mut found = Vec::new();
        let mut after = None;
        loop {
            let data = self
                .execute::<ProductVariants>(product_variants::Variables { after })
                .await?;
            let connection = data.product_variants;
            found.extend(connection.nodes.into_iter().map(variant));
            event!(
                name: "shopify.variants.page",
                Level::DEBUG,
                variants.read = found.len(),
                "read {{variants.read}} Shopify variants so far",
            );
            if !connection.page_info.has_next_page {
                return Ok(found);
            }
            after = connection.page_info.end_cursor;
        }
    }
}

fn variant(node: product_variants::ProductVariantsProductVariantsNodes) -> Variant {
    Variant {
        id: VariantId::new(node.id),
        title: node.title,
        sku: node.sku.filter(|sku| !sku.trim().is_empty()),
        price: node.price,
        product_id: ProductId::new(node.product.id),
        product_title: node.product.title,
        product_status: product_status(&node.product.status),
        inventory_item_id: InventoryItemId::new(node.inventory_item.id),
        inventory_tracked: node.inventory_item.tracked,
    }
}

fn product_status(status: &product_variants::ProductStatus) -> ProductStatus {
    match status {
        product_variants::ProductStatus::ACTIVE => ProductStatus::Active,
        product_variants::ProductStatus::ARCHIVED => ProductStatus::Archived,
        product_variants::ProductStatus::DRAFT => ProductStatus::Draft,
        product_variants::ProductStatus::UNLISTED => ProductStatus::Unlisted,
        product_variants::ProductStatus::Other(_) => ProductStatus::Other,
    }
}
