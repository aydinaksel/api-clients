use hubspot::{DropdownProperty, HubSpot, ObjectType, PropertyOption, RecordId, RecordUpsert};
use serde_json::json;
use wiremock::matchers::{body_json, header, method, path, query_param, query_param_is_missing};
use wiremock::{Mock, MockServer, ResponseTemplate};

const ACCESS_TOKEN: &str = "pat-test";
const COMPANIES_PATH: &str = "/crm/objects/2026-09/companies";
const UPSERT_PATH: &str = "/crm/objects/2026-09/companies/batch/upsert";
const PRICE_LIST_PATH: &str = "/crm/properties/2026-09/companies/price_list";

fn client(server: &MockServer) -> Result<HubSpot, hubspot::Error> {
    HubSpot::with_api_url(&server.uri(), ACCESS_TOKEN)
}

fn company(id: &str, code: Option<&str>) -> serde_json::Value {
    json!({
        "id": id,
        "properties": { "name": format!("Company {id}"), "business_partner_code": code },
        "createdAt": "2026-01-01T00:00:00Z",
        "updatedAt": "2026-01-02T00:00:00Z",
        "archived": false
    })
}

fn price_list_property(options: serde_json::Value) -> serde_json::Value {
    json!({
        "name": "price_list",
        "label": "Price List",
        "type": "enumeration",
        "fieldType": "select",
        "groupName": "companyinformation",
        "options": options,
        "hasUniqueValue": false
    })
}

#[tokio::test]
async fn follows_the_after_cursor_through_every_page() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(COMPANIES_PATH))
        .and(header("authorization", "Bearer pat-test"))
        .and(query_param("properties", "name,business_partner_code"))
        .and(query_param("limit", "100"))
        .and(query_param_is_missing("after"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "results": [company("1", Some("PTC001"))],
            "paging": { "next": { "after": "2", "link": "ignored" } }
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(COMPANIES_PATH))
        .and(query_param("after", "2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "results": [company("2", None)]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let companies = client(&server)
        .unwrap()
        .records(ObjectType::Companies, &["name", "business_partner_code"])
        .await
        .unwrap();

    assert_eq!(companies.len(), 2);
    assert_eq!(
        companies[0].property("business_partner_code"),
        Some("PTC001")
    );
    assert_eq!(companies[1].id, RecordId::new("2"));
    assert_eq!(companies[1].property("business_partner_code"), None);
}

#[tokio::test]
async fn upserts_by_the_id_property_and_keeps_partial_failures() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(UPSERT_PATH))
        .and(body_json(json!({
            "inputs": [
                {
                    "idProperty": "business_partner_code",
                    "id": "PTC001",
                    "properties": { "name": "Acme Tile", "price_list": "2" }
                },
                {
                    "idProperty": "business_partner_code",
                    "id": "PTC002",
                    "properties": { "name": "Beta Stone" }
                }
            ]
        })))
        .respond_with(ResponseTemplate::new(207).set_body_json(json!({
            "status": "COMPLETE",
            "results": [company("1", Some("PTC001"))],
            "numErrors": 1,
            "errors": [{
                "status": "error",
                "category": "VALIDATION_ERROR",
                "message": "Property values were not valid",
                "context": { "ids": ["PTC002"] }
            }]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let upserts = [
        RecordUpsert::new("PTC001")
            .property("name", "Acme Tile")
            .property("price_list", "2"),
        RecordUpsert::new("PTC002").property("name", "Beta Stone"),
    ];
    let outcome = client(&server)
        .unwrap()
        .upsert_records(ObjectType::Companies, "business_partner_code", &upserts)
        .await
        .unwrap();

    assert_eq!(outcome.upserted.len(), 1);
    assert_eq!(outcome.failed.len(), 1);
    assert_eq!(outcome.failed[0].category, "VALIDATION_ERROR");
    assert_eq!(outcome.failed[0].context["ids"], ["PTC002"]);
}

#[tokio::test]
async fn splits_upserts_into_batches_of_one_hundred() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(UPSERT_PATH))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "status": "COMPLETE", "results": [] })),
        )
        .expect(2)
        .mount(&server)
        .await;

    let upserts: Vec<RecordUpsert> = (1..=150)
        .map(|number| RecordUpsert::new(format!("PTC{number:03}")).property("name", "Company"))
        .collect();
    client(&server)
        .unwrap()
        .upsert_records(ObjectType::Companies, "business_partner_code", &upserts)
        .await
        .unwrap();
}

#[tokio::test]
async fn retries_after_a_rate_limit() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(COMPANIES_PATH))
        .respond_with(
            ResponseTemplate::new(429)
                .insert_header("Retry-After", "0")
                .set_body_json(json!({
                    "status": "error",
                    "message": "You have reached your secondly limit.",
                    "category": "RATE_LIMITS"
                })),
        )
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(COMPANIES_PATH))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "results": [company("1", None)] })),
        )
        .expect(1)
        .mount(&server)
        .await;

    let companies = client(&server)
        .unwrap()
        .records(ObjectType::Companies, &["name"])
        .await
        .unwrap();

    assert_eq!(companies.len(), 1);
}

#[tokio::test]
async fn reports_the_hubspot_error_category() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(COMPANIES_PATH))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({
            "status": "error",
            "message": "This app hasn't been granted all required scopes to make this call.",
            "category": "MISSING_SCOPES"
        })))
        .mount(&server)
        .await;

    let error = client(&server)
        .unwrap()
        .records(ObjectType::Companies, &["name"])
        .await
        .unwrap_err();

    assert!(error.is_unauthorized());
    assert_eq!(error.category(), Some("MISSING_SCOPES"));
}

#[tokio::test]
async fn a_missing_property_is_none() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(PRICE_LIST_PATH))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({
            "status": "error",
            "message": "Unable to find property price_list",
            "category": "OBJECT_NOT_FOUND"
        })))
        .mount(&server)
        .await;

    let property = client(&server)
        .unwrap()
        .property(ObjectType::Companies, "price_list")
        .await
        .unwrap();

    assert_eq!(property, None);
}

#[tokio::test]
async fn creates_a_dropdown_and_replaces_its_options() {
    let server = MockServer::start().await;
    let options = json!([
        { "label": "Retail", "value": "1", "displayOrder": 0, "hidden": false },
        { "label": "Trade", "value": "2", "displayOrder": 1, "hidden": false }
    ]);
    Mock::given(method("POST"))
        .and(path("/crm/properties/2026-09/companies"))
        .and(body_json(json!({
            "name": "price_list",
            "label": "Price List",
            "groupName": "companyinformation",
            "type": "enumeration",
            "fieldType": "select",
            "options": options
        })))
        .respond_with(
            ResponseTemplate::new(201).set_body_json(price_list_property(options.clone())),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PATCH"))
        .and(path(PRICE_LIST_PATH))
        .and(body_json(json!({ "options": [options[1].clone()] })))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(price_list_property(json!([options[1].clone()]))),
        )
        .expect(1)
        .mount(&server)
        .await;

    let hubspot = client(&server).unwrap();
    let retail = PropertyOption::new("Retail", "1", 0);
    let trade = PropertyOption::new("Trade", "2", 1);
    let created = hubspot
        .create_dropdown_property(
            ObjectType::Companies,
            &DropdownProperty {
                name: "price_list".to_owned(),
                label: "Price List".to_owned(),
                group_name: "companyinformation".to_owned(),
                options: vec![retail, trade.clone()],
            },
        )
        .await
        .unwrap();
    let updated = hubspot
        .replace_property_options(
            ObjectType::Companies,
            "price_list",
            std::slice::from_ref(&trade),
        )
        .await
        .unwrap();

    assert_eq!(created.options.len(), 2);
    assert_eq!(updated.options, [trade]);
}
