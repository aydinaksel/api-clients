use graphql_client::GraphQLQuery;

type Money = rust_decimal::Decimal;
type Decimal = rust_decimal::Decimal;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "graphql/schema/admin-2026-10.json",
    query_path = "graphql/operations/locations.graphql",
    response_derives = "Debug"
)]
pub(crate) struct Locations;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "graphql/schema/admin-2026-10.json",
    query_path = "graphql/operations/product_variants.graphql",
    response_derives = "Debug"
)]
pub(crate) struct ProductVariants;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "graphql/schema/admin-2026-10.json",
    query_path = "graphql/operations/set_inventory_quantities.graphql",
    response_derives = "Debug"
)]
pub(crate) struct SetInventoryQuantities;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "graphql/schema/admin-2026-10.json",
    query_path = "graphql/operations/update_variant_prices.graphql",
    response_derives = "Debug",
    skip_serializing_none
)]
pub(crate) struct UpdateVariantPrices;
