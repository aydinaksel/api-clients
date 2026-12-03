use std::net::Ipv4Addr;

use hetzner_cloud::{Attachment, Direction, HetznerCloud, Protocol, ServerId};
use serde_json::json;
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const TOKEN: &str = "test-token";
const FIREWALLS_PATH: &str = "/firewalls";
const SERVERS_PATH: &str = "/servers";

fn client(server: &MockServer) -> Result<HetznerCloud, hetzner_cloud::Error> {
    HetznerCloud::with_api_url(&server.uri(), TOKEN)
}

fn pagination(next_page: Option<u32>) -> serde_json::Value {
    json!({ "pagination": { "page": 1, "per_page": 50, "next_page": next_page, "last_page": 2, "total_entries": 2 } })
}

fn web_firewall(id: u64, name: &str) -> serde_json::Value {
    json!({
        "id": id,
        "name": name,
        "labels": { "managed-by": "firewall-plan" },
        "created": "2026-12-01T10:00:00+00:00",
        "rules": [
            {
                "direction": "in",
                "protocol": "tcp",
                "port": "22",
                "source_ips": ["203.0.113.7/32"],
                "destination_ips": [],
                "description": "SSH from home (zeus)"
            },
            {
                "direction": "in",
                "protocol": "udp",
                "port": "10000-20000",
                "source_ips": ["0.0.0.0/0", "::/0"],
                "destination_ips": [],
                "description": null
            },
            {
                "direction": "in",
                "protocol": "icmp",
                "port": null,
                "source_ips": ["0.0.0.0/0"],
                "destination_ips": [],
                "description": "Ping"
            }
        ],
        "applied_to": [
            {
                "type": "label_selector",
                "label_selector": { "selector": "firewall=web" },
                "applied_to_resources": [ { "type": "server", "server": { "id": 42 } } ]
            },
            { "type": "server", "server": { "id": 7 } }
        ]
    })
}

#[tokio::test]
async fn reads_every_page_of_firewalls_with_their_rules_and_attachments() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(FIREWALLS_PATH))
        .and(header("authorization", "Bearer test-token"))
        .and(query_param("page", "1"))
        .and(query_param("per_page", "50"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "firewalls": [web_firewall(1, "web")],
            "meta": pagination(Some(2))
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(FIREWALLS_PATH))
        .and(query_param("page", "2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "firewalls": [web_firewall(2, "mail")],
            "meta": pagination(None)
        })))
        .expect(1)
        .mount(&server)
        .await;

    let firewalls = client(&server).unwrap().firewalls().await.unwrap();

    let names: Vec<&str> = firewalls
        .iter()
        .map(|firewall| firewall.name.as_str())
        .collect();
    assert_eq!(names, ["web", "mail"]);
    let web = &firewalls[0];
    assert_eq!(web.labels["managed-by"], "firewall-plan");
    let ssh = &web.rules[0];
    assert_eq!(ssh.direction, Direction::In);
    assert_eq!(ssh.protocol, Protocol::Tcp);
    assert_eq!(ssh.port.map(|port| port.to_string()).as_deref(), Some("22"));
    assert_eq!(ssh.source_networks[0].to_string(), "203.0.113.7/32");
    assert_eq!(ssh.description.as_deref(), Some("SSH from home (zeus)"));
    let audio = &web.rules[1];
    assert_eq!(
        audio.port.map(|port| (port.first(), port.last())),
        Some((10000, 20000))
    );
    assert_eq!(web.rules[2].port, None);
    assert_eq!(
        web.attachments,
        [
            Attachment::LabelSelector {
                selector: "firewall=web".to_owned(),
                matched_servers: vec![ServerId::new(42)],
            },
            Attachment::Server(ServerId::new(7)),
        ]
    );
}

#[tokio::test]
async fn refuses_a_rule_whose_network_is_not_a_network() {
    let server = MockServer::start().await;
    let mut firewall = web_firewall(1, "web");
    firewall["rules"][0]["source_ips"] = json!(["203.0.113.7/24"]);
    Mock::given(method("GET"))
        .and(path(FIREWALLS_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "firewalls": [firewall],
            "meta": pagination(None)
        })))
        .mount(&server)
        .await;

    let error = client(&server).unwrap().firewalls().await.unwrap_err();

    assert!(error.to_string().contains("203.0.113.7/24"), "{error}");
}

#[tokio::test]
async fn reads_servers_with_their_labels_and_public_addresses() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(SERVERS_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "servers": [
                {
                    "id": 42,
                    "name": "argus",
                    "status": "running",
                    "labels": { "firewall": "web" },
                    "public_net": {
                        "ipv4": { "id": 1, "ip": "2.29.10.5", "blocked": false, "dns_ptr": "static.example" },
                        "ipv6": { "id": 2, "ip": "2a01:4f8:c17:1234::/64", "blocked": false, "dns_ptr": [] },
                        "floating_ips": [],
                        "firewalls": []
                    }
                },
                {
                    "id": 43,
                    "name": "private-only",
                    "status": "running",
                    "labels": {},
                    "public_net": { "ipv4": null, "ipv6": null, "floating_ips": [], "firewalls": [] }
                }
            ],
            "meta": pagination(None)
        })))
        .mount(&server)
        .await;

    let servers = client(&server).unwrap().servers().await.unwrap();

    assert_eq!(servers[0].name, "argus");
    assert_eq!(servers[0].labels["firewall"], "web");
    assert_eq!(servers[0].public_ipv4, Some(Ipv4Addr::new(2, 29, 10, 5)));
    assert_eq!(
        servers[0]
            .public_ipv6
            .map(|network| network.to_string())
            .as_deref(),
        Some("2a01:4f8:c17:1234::/64")
    );
    assert_eq!(servers[1].public_ipv4, None);
}

#[tokio::test]
async fn reports_hetzner_error_codes() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(FIREWALLS_PATH))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "error": { "code": "unauthorized", "message": "unable to authenticate", "details": {} }
        })))
        .mount(&server)
        .await;

    let error = client(&server).unwrap().firewalls().await.unwrap_err();

    assert!(error.is_unauthorized());
    assert_eq!(error.code(), Some("unauthorized"));
}
