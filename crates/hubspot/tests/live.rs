use std::env::VarError;

use hubspot::{HubSpot, ObjectType};

const ACCESS_TOKEN_VARIABLE: &str = "HUBSPOT_ACCESS_TOKEN";
const COMPANY_NAME_PROPERTY: &str = "name";

fn live_client() -> Result<HubSpot, Box<dyn std::error::Error>> {
    let access_token = std::env::var(ACCESS_TOKEN_VARIABLE)
        .map_err(|error: VarError| format!("{ACCESS_TOKEN_VARIABLE}: {error}"))?;
    Ok(HubSpot::new(access_token)?)
}

#[tokio::test]
#[ignore = "reads a live portal; needs HUBSPOT_ACCESS_TOKEN"]
async fn reads_companies_and_their_name_property_from_a_live_portal() {
    let client = live_client().unwrap();
    let companies = client
        .records(ObjectType::Companies, &[COMPANY_NAME_PROPERTY])
        .await
        .unwrap();
    let name_property = client
        .property(ObjectType::Companies, COMPANY_NAME_PROPERTY)
        .await
        .unwrap();

    assert!(name_property.is_some());
    println!("read {} companies", companies.len());
}
