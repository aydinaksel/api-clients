use std::env::VarError;

use shopify::{Credentials, Shopify};

const SHOP_URL_VARIABLE: &str = "SHOPIFY_SHOP_URL";
const CLIENT_ID_VARIABLE: &str = "SHOPIFY_CLIENT_ID";
const CLIENT_SECRET_VARIABLE: &str = "SHOPIFY_CLIENT_SECRET";

fn live_client() -> Result<Shopify, Box<dyn std::error::Error>> {
    let variable =
        |name: &str| std::env::var(name).map_err(|error: VarError| format!("{name}: {error}"));
    let credentials = Credentials::client_credentials(
        variable(CLIENT_ID_VARIABLE)?,
        variable(CLIENT_SECRET_VARIABLE)?,
    );
    Ok(Shopify::new(&variable(SHOP_URL_VARIABLE)?, credentials)?)
}

#[tokio::test]
#[ignore = "reads a live shop; needs SHOPIFY_SHOP_URL, SHOPIFY_CLIENT_ID and SHOPIFY_CLIENT_SECRET"]
async fn reads_locations_and_variants_from_a_live_shop() {
    let client = live_client().unwrap();
    let locations = client.locations().await.unwrap();
    let variants = client.variants().await.unwrap();

    assert!(!locations.is_empty());
    let without_sku = variants
        .iter()
        .filter(|variant| variant.sku.is_none())
        .count();
    println!(
        "read {} locations and {} variants, {without_sku} without a SKU",
        locations.len(),
        variants.len()
    );
}
