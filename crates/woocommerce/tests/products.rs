use std::str::FromStr;

use serde_json::json;
use wiremock::matchers::{basic_auth, body_json, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};
use woocommerce::{
    Credentials, Decimal, NaiveDateTime, ProductId, ProductKind, ProductStatus, ProductUpdate,
    StockStatus, WooCommerce,
};

const CONSUMER_KEY: &str = "ck_test";
const CONSUMER_SECRET: &str = "cs_test";
const PRODUCTS_PATH: &str = "/wp-json/wc/v3/products";
const BATCH_PATH: &str = "/wp-json/wc/v3/products/batch";

fn client(server: &MockServer) -> Result<WooCommerce, woocommerce::Error> {
    WooCommerce::new(
        &server.uri(),
        Credentials::new(CONSUMER_KEY, CONSUMER_SECRET),
    )
}

fn product_json(id: u64, sku: &str, regular_price: &str) -> serde_json::Value {
    json!({
        "id": id,
        "name": format!("Product {id}"),
        "sku": sku,
        "type": "simple",
        "status": "publish",
        "manage_stock": false,
        "stock_quantity": null,
        "stock_status": "instock",
        "price": regular_price,
        "regular_price": regular_price,
        "sale_price": "",
        "meta_data": [{ "id": 9, "key": "_sap_item_code", "value": sku }]
    })
}

fn page_response(products: serde_json::Value, total_pages: u32) -> ResponseTemplate {
    ResponseTemplate::new(200)
        .insert_header("X-WP-TotalPages", total_pages.to_string())
        .set_body_json(products)
}

#[tokio::test]
async fn reads_every_page_in_id_order() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(PRODUCTS_PATH))
        .and(basic_auth(CONSUMER_KEY, CONSUMER_SECRET))
        .and(query_param("page", "1"))
        .and(query_param("orderby", "id"))
        .and(query_param("per_page", "100"))
        .respond_with(page_response(json!([product_json(1, "A-1", "51")]), 2))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(PRODUCTS_PATH))
        .and(query_param("page", "2"))
        .respond_with(page_response(json!([product_json(2, "A-2", "12.50")]), 2))
        .expect(1)
        .mount(&server)
        .await;

    let products = client(&server).unwrap().products().await.unwrap();

    let skus: Vec<&str> = products
        .iter()
        .map(|product| product.sku.as_str())
        .collect();
    assert_eq!(skus, ["A-1", "A-2"]);
    let second = &products[1];
    assert_eq!(
        second.regular_price,
        Some(Decimal::from_str("12.50").unwrap())
    );
    assert_eq!(second.sale_price, None);
    assert_eq!(second.kind, ProductKind::Simple);
    assert_eq!(second.status, ProductStatus::Publish);
    assert_eq!(second.stock_status, StockStatus::InStock);
    assert_eq!(second.meta_text("_sap_item_code"), Some("A-2"));
}

#[tokio::test]
async fn unknown_product_types_and_statuses_still_parse() {
    let server = MockServer::start().await;
    let mut product = product_json(1, "B-1", "");
    product["type"] = json!("bundle");
    product["status"] = json!("archived");
    Mock::given(method("GET"))
        .and(path(PRODUCTS_PATH))
        .respond_with(page_response(json!([product]), 1))
        .mount(&server)
        .await;

    let page = client(&server).unwrap().products_page(1).await.unwrap();

    let product = &page.products[0];
    assert_eq!(product.kind, ProductKind::Other);
    assert_eq!(product.status, ProductStatus::Other);
    assert_eq!(product.regular_price, None);
}

#[tokio::test]
async fn sends_only_the_fields_that_change() {
    let server = MockServer::start().await;
    let expected = json!({
        "update": [
            {
                "id": 7,
                "regular_price": "12.5",
                "sale_price": "",
                "manage_stock": true,
                "stock_quantity": 40
            },
            { "id": 8, "stock_status": "outofstock" }
        ]
    });
    Mock::given(method("POST"))
        .and(path(BATCH_PATH))
        .and(body_json(&expected))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "update": [
                product_json(7, "C-7", "12.5"),
                {
                    "id": 8,
                    "error": {
                        "code": "woocommerce_rest_product_invalid_id",
                        "message": "Invalid ID.",
                        "data": { "status": 400 }
                    }
                }
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let updates = [
        ProductUpdate::new(ProductId::new(7))
            .regular_price(Decimal::from_str("12.500000").unwrap())
            .clear_sale_price()
            .managed_stock_quantity(40),
        ProductUpdate::new(ProductId::new(8)).stock_status(StockStatus::OutOfStock),
    ];
    let outcome = client(&server)
        .unwrap()
        .update_products(&updates)
        .await
        .unwrap();

    assert_eq!(outcome.updated.len(), 1);
    assert_eq!(outcome.updated[0].id, ProductId::new(7));
    assert_eq!(outcome.failed.len(), 1);
    assert_eq!(outcome.failed[0].id, ProductId::new(8));
    assert_eq!(
        outcome.failed[0].code,
        "woocommerce_rest_product_invalid_id"
    );
}

#[tokio::test]
async fn splits_updates_into_batches_of_one_hundred() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(BATCH_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "update": [] })))
        .expect(3)
        .mount(&server)
        .await;

    let updates: Vec<ProductUpdate> = (1..=201)
        .map(|id| ProductUpdate::new(ProductId::new(id)).stock_status(StockStatus::InStock))
        .collect();
    client(&server)
        .unwrap()
        .update_products(&updates)
        .await
        .unwrap();
}

#[tokio::test]
async fn reports_the_woocommerce_error_code() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(PRODUCTS_PATH))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "code": "woocommerce_rest_cannot_view",
            "message": "Sorry, you cannot list resources.",
            "data": { "status": 401 }
        })))
        .mount(&server)
        .await;

    let error = client(&server).unwrap().products_page(1).await.unwrap_err();

    assert!(error.is_unauthorized());
    assert_eq!(error.code(), Some("woocommerce_rest_cannot_view"));
    assert!(
        error
            .to_string()
            .contains("Sorry, you cannot list resources.")
    );
}

#[test]
fn rejects_a_store_url_that_is_not_a_url() {
    let error =
        WooCommerce::new("not a url", Credentials::new(CONSUMER_KEY, CONSUMER_SECRET)).unwrap_err();
    assert!(error.to_string().contains("not a url"));
}

#[tokio::test]
async fn asks_only_for_products_modified_after_a_gmt_time() {
    let server = MockServer::start().await;
    let mut changed = product_json(5, "D-5", "10");
    changed["date_modified_gmt"] = json!("2026-11-17T19:51:07");
    Mock::given(method("GET"))
        .and(path(PRODUCTS_PATH))
        .and(query_param("modified_after", "2026-11-01T00:00:00"))
        .and(query_param("dates_are_gmt", "true"))
        .respond_with(page_response(json!([changed]), 1))
        .expect(1)
        .mount(&server)
        .await;

    let modified_after =
        NaiveDateTime::parse_from_str("2026-11-01 00:00:00", "%Y-%m-%d %H:%M:%S").unwrap();
    let products = client(&server)
        .unwrap()
        .products_modified_after(modified_after)
        .await
        .unwrap();

    assert_eq!(products.len(), 1);
    assert_eq!(
        products[0].date_modified_gmt,
        Some(NaiveDateTime::parse_from_str("2026-11-17 19:51:07", "%Y-%m-%d %H:%M:%S").unwrap())
    );
}

#[tokio::test]
async fn a_product_that_shifts_onto_the_next_page_is_returned_once() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(PRODUCTS_PATH))
        .and(query_param("page", "1"))
        .respond_with(page_response(
            json!([product_json(1, "E-1", "1"), product_json(2, "E-2", "2")]),
            2,
        ))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(PRODUCTS_PATH))
        .and(query_param("page", "2"))
        .respond_with(page_response(
            json!([product_json(2, "E-2", "2"), product_json(3, "E-3", "3")]),
            2,
        ))
        .mount(&server)
        .await;

    let products = client(&server).unwrap().products().await.unwrap();

    let ids: Vec<u64> = products.iter().map(|product| product.id.get()).collect();
    assert_eq!(ids, [1, 2, 3]);
}
