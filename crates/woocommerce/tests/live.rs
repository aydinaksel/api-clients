use std::env::VarError;

use woocommerce::{Credentials, WooCommerce};

const STORE_URL_VARIABLE: &str = "WOOCOMMERCE_STORE_URL";
const CONSUMER_KEY_VARIABLE: &str = "WOOCOMMERCE_CONSUMER_KEY";
const CONSUMER_SECRET_VARIABLE: &str = "WOOCOMMERCE_CONSUMER_SECRET";
const PAGE_SIZE: usize = 100;

fn live_client() -> Result<WooCommerce, Box<dyn std::error::Error>> {
    let variable =
        |name: &str| std::env::var(name).map_err(|error: VarError| format!("{name}: {error}"));
    let credentials = Credentials::new(
        variable(CONSUMER_KEY_VARIABLE)?,
        variable(CONSUMER_SECRET_VARIABLE)?,
    );
    Ok(WooCommerce::new(
        &variable(STORE_URL_VARIABLE)?,
        credentials,
    )?)
}

#[tokio::test]
#[ignore = "reads a live store; needs WOOCOMMERCE_STORE_URL, WOOCOMMERCE_CONSUMER_KEY and WOOCOMMERCE_CONSUMER_SECRET"]
async fn reads_every_product_from_a_live_store() {
    let client = live_client().unwrap();
    let first_page = client.products_page(1).await.unwrap();
    let products = client.products().await.unwrap();

    let full_pages = usize::try_from(first_page.total_pages.saturating_sub(1)).unwrap();
    assert!(products.len() > full_pages * PAGE_SIZE);
    println!(
        "read {} products over {} pages",
        products.len(),
        first_page.total_pages
    );
}
