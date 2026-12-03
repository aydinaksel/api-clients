# API Clients

Typed Rust clients for the platforms my integrations talk to, one crate per
platform. They know nothing about any customer; customer rules live in the app
that depends on them, such as proteus.

- `crates/woocommerce`: WooCommerce REST API
- `crates/shopify`: Shopify Admin GraphQL API
- `crates/hubspot`: HubSpot CRM API
- `crates/hetzner-cloud`: Hetzner Cloud API, firewalls and servers
