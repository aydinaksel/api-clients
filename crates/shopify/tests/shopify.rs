use std::str::FromStr;

use serde_json::json;
use shopify::{
    Credentials, Decimal, InventoryItemId, InventoryQuantity, LocationId, ProductId, ProductStatus,
    Shopify, VariantId, VariantPrice,
};
use wiremock::matchers::{body_partial_json, body_string_contains, header, method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

const TOKEN_PATH: &str = "/admin/oauth/access_token";
const GRAPHQL_PATH: &str = "/admin/api/2026-10/graphql.json";
const ACCESS_TOKEN_HEADER: &str = "X-Shopify-Access-Token";
const EXCHANGED_TOKEN: &str = "shpat_exchanged";

fn client(server: &MockServer) -> Result<Shopify, shopify::Error> {
    Shopify::new(
        &server.uri(),
        Credentials::client_credentials("client-id", "client-secret"),
    )
}

async fn mount_token_exchange(server: &MockServer, expected_exchanges: u64) {
    Mock::given(method("POST"))
        .and(path(TOKEN_PATH))
        .and(body_string_contains("grant_type=client_credentials"))
        .and(body_string_contains("client_id=client-id"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "access_token": EXCHANGED_TOKEN,
            "scope": "read_products",
            "expires_in": 86399
        })))
        .expect(expected_exchanges)
        .mount(server)
        .await;
}

fn locations_page(names: &[&str], end_cursor: Option<&str>) -> ResponseTemplate {
    let nodes: Vec<_> = names
        .iter()
        .map(|name| json!({ "id": format!("gid://shopify/Location/{name}"), "name": name, "isActive": true }))
        .collect();
    ResponseTemplate::new(200).set_body_json(json!({
        "data": {
            "locations": {
                "nodes": nodes,
                "pageInfo": { "hasNextPage": end_cursor.is_some(), "endCursor": end_cursor }
            }
        }
    }))
}

#[tokio::test]
async fn exchanges_client_credentials_once_and_reads_every_page() {
    let server = MockServer::start().await;
    mount_token_exchange(&server, 1).await;
    Mock::given(method("POST"))
        .and(path(GRAPHQL_PATH))
        .and(header(ACCESS_TOKEN_HEADER, EXCHANGED_TOKEN))
        .and(body_partial_json(json!({ "variables": { "after": null } })))
        .respond_with(locations_page(&["Warehouse"], Some("cursor-1")))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(GRAPHQL_PATH))
        .and(body_partial_json(
            json!({ "variables": { "after": "cursor-1" } }),
        ))
        .respond_with(locations_page(&["Showroom"], None))
        .expect(1)
        .mount(&server)
        .await;

    let locations = client(&server).unwrap().locations().await.unwrap();

    let names: Vec<&str> = locations
        .iter()
        .map(|location| location.name.as_str())
        .collect();
    assert_eq!(names, ["Warehouse", "Showroom"]);
    assert_eq!(
        locations[1].id,
        LocationId::new("gid://shopify/Location/Showroom")
    );
}

#[tokio::test]
async fn exchanges_a_new_token_when_shopify_rejects_the_cached_one() {
    let server = MockServer::start().await;
    mount_token_exchange(&server, 2).await;
    Mock::given(method("POST"))
        .and(path(GRAPHQL_PATH))
        .respond_with(
            ResponseTemplate::new(401).set_body_string("[API] Invalid API key or access token"),
        )
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(GRAPHQL_PATH))
        .respond_with(locations_page(&["Warehouse"], None))
        .mount(&server)
        .await;

    let locations = client(&server).unwrap().locations().await.unwrap();

    assert_eq!(locations.len(), 1);
}

#[tokio::test]
async fn waits_out_a_throttle_and_retries() {
    let server = MockServer::start().await;
    mount_token_exchange(&server, 1).await;
    Mock::given(method("POST"))
        .and(path(GRAPHQL_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "errors": [{ "message": "Throttled", "extensions": { "code": "THROTTLED" } }],
            "extensions": {
                "cost": {
                    "requestedQueryCost": 752,
                    "actualQueryCost": null,
                    "throttleStatus": { "maximumAvailable": 2000.0, "currentlyAvailable": 751, "restoreRate": 100.0 }
                }
            }
        })))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(GRAPHQL_PATH))
        .respond_with(locations_page(&["Warehouse"], None))
        .expect(1)
        .mount(&server)
        .await;

    let locations = client(&server).unwrap().locations().await.unwrap();

    assert_eq!(locations.len(), 1);
}

#[tokio::test]
async fn reports_graphql_errors_with_their_code() {
    let server = MockServer::start().await;
    mount_token_exchange(&server, 1).await;
    Mock::given(method("POST"))
        .and(path(GRAPHQL_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "errors": [{
                "message": "Access denied for locations field.",
                "extensions": { "code": "ACCESS_DENIED" }
            }]
        })))
        .mount(&server)
        .await;

    let error = client(&server).unwrap().locations().await.unwrap_err();

    assert_eq!(error.graphql_code(), Some("ACCESS_DENIED"));
    assert!(
        error
            .to_string()
            .contains("Access denied for locations field.")
    );
}

#[tokio::test]
async fn reports_the_title_of_an_html_token_error() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(TOKEN_PATH))
        .respond_with(ResponseTemplate::new(400).set_body_string(
            "<!DOCTYPE html><html><head><title>400 - Oauth error app_not_installed</title></head></html>",
        ))
        .mount(&server)
        .await;

    let error = client(&server).unwrap().locations().await.unwrap_err();

    assert_eq!(error.status(), Some(400));
    assert!(
        error
            .to_string()
            .ends_with("400 - Oauth error app_not_installed")
    );
}

#[tokio::test]
async fn reads_variants_with_their_product_and_inventory_item() {
    let server = MockServer::start().await;
    let access_token = "shpat_fixed";
    Mock::given(method("POST"))
        .and(path(GRAPHQL_PATH))
        .and(header(ACCESS_TOKEN_HEADER, access_token))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": {
                "productVariants": {
                    "nodes": [{
                        "id": "gid://shopify/ProductVariant/1",
                        "title": "12 x 24",
                        "sku": "",
                        "price": "8.95",
                        "product": { "id": "gid://shopify/Product/9", "title": "Travertine", "status": "ACTIVE" },
                        "inventoryItem": { "id": "gid://shopify/InventoryItem/5", "tracked": true }
                    }],
                    "pageInfo": { "hasNextPage": false, "endCursor": null }
                }
            }
        })))
        .mount(&server)
        .await;

    let shopify = Shopify::new(&server.uri(), Credentials::access_token(access_token)).unwrap();
    let variants = shopify.variants().await.unwrap();

    let variant = &variants[0];
    assert_eq!(variant.sku, None);
    assert_eq!(variant.price, Decimal::from_str("8.95").unwrap());
    assert_eq!(
        variant.product_id,
        ProductId::new("gid://shopify/Product/9")
    );
    assert_eq!(variant.product_status, ProductStatus::Active);
    assert_eq!(
        variant.inventory_item_id,
        InventoryItemId::new("gid://shopify/InventoryItem/5")
    );
    assert!(variant.inventory_tracked);
}

#[tokio::test]
async fn sets_available_quantities_without_a_compare_and_swap_check() {
    let server = MockServer::start().await;
    mount_token_exchange(&server, 1).await;
    Mock::given(method("POST"))
        .and(path(GRAPHQL_PATH))
        .and(body_string_contains("@idempotent(key: $idempotencyKey)"))
        .and(body_partial_json(json!({
            "variables": {
                "input": {
                    "name": "available",
                    "reason": "correction",
                    "referenceDocumentUri": "gid://sync/StockRun/1",
                    "quantities": [{
                        "inventoryItemId": "gid://shopify/InventoryItem/5",
                        "locationId": "gid://shopify/Location/1",
                        "quantity": 42,
                        "changeFromQuantity": null
                    }]
                }
            }
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": { "inventorySetQuantities": { "userErrors": [] } }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let quantities = [InventoryQuantity {
        inventory_item_id: InventoryItemId::new("gid://shopify/InventoryItem/5"),
        location_id: LocationId::new("gid://shopify/Location/1"),
        quantity: 42,
    }];
    client(&server)
        .unwrap()
        .set_available_quantities(&quantities, Some("gid://sync/StockRun/1"))
        .await
        .unwrap();

    let requests = server.received_requests().await.unwrap();
    let mutation = requests
        .iter()
        .find(|request| request.url.path() == GRAPHQL_PATH)
        .unwrap();
    assert!(idempotency_key(mutation).is_some_and(|key| !key.is_empty()));
}

fn idempotency_key(request: &Request) -> Option<String> {
    let body: serde_json::Value = serde_json::from_slice(&request.body).ok()?;
    body.pointer("/variables/idempotencyKey")?
        .as_str()
        .map(str::to_owned)
}

#[tokio::test]
async fn sends_only_the_price_and_surfaces_user_errors() {
    let server = MockServer::start().await;
    mount_token_exchange(&server, 1).await;
    Mock::given(method("POST"))
        .and(path(GRAPHQL_PATH))
        .and(body_partial_json(json!({
            "variables": {
                "productId": "gid://shopify/Product/9",
                "variants": [{ "id": "gid://shopify/ProductVariant/1", "price": "9.5" }]
            }
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": {
                "productVariantsBulkUpdate": {
                    "userErrors": [{
                        "code": "PRODUCT_VARIANT_DOES_NOT_EXIST",
                        "field": ["variants", "0", "id"],
                        "message": "Product variant does not exist"
                    }]
                }
            }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let prices = [VariantPrice {
        variant_id: VariantId::new("gid://shopify/ProductVariant/1"),
        price: Decimal::from_str("9.50").unwrap(),
    }];
    let error = client(&server)
        .unwrap()
        .update_variant_prices(&ProductId::new("gid://shopify/Product/9"), &prices)
        .await
        .unwrap_err();

    let user_errors = error.user_errors();
    assert_eq!(user_errors.len(), 1);
    assert_eq!(
        user_errors[0].code.as_deref(),
        Some("PRODUCT_VARIANT_DOES_NOT_EXIST")
    );
    assert_eq!(user_errors[0].field, ["variants", "0", "id"]);

    let requests = server.received_requests().await.unwrap();
    let mutation = requests
        .iter()
        .find(|request| request.url.path() == GRAPHQL_PATH)
        .unwrap();
    let body: serde_json::Value = serde_json::from_slice(&mutation.body).unwrap();
    let variant = body["variables"]["variants"][0].as_object().unwrap();
    let mut sent_fields: Vec<&str> = variant.keys().map(String::as_str).collect();
    sent_fields.sort_unstable();
    assert_eq!(sent_fields, ["id", "price"]);
}
