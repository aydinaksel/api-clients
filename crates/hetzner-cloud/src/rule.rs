use std::fmt::{self, Display, Formatter};

use serde::{Deserialize, Serialize};

use crate::network::{IpNetwork, PortRange};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Traffic {
    Tcp(PortRange),
    Udp(PortRange),
    Icmp,
    Esp,
    Gre,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Direction {
    In { sources: Vec<IpNetwork> },
    Out { destinations: Vec<IpNetwork> },
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "RuleBody", into = "RuleBody")]
pub struct Rule {
    pub traffic: Traffic,
    pub direction: Direction,
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuleProblem {
    MissingPort(String),
    UnexpectedPort(String),
    NetworksOnBothSides,
}

impl Display for RuleProblem {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingPort(protocol) => write!(formatter, "a {protocol} rule has no port"),
            Self::UnexpectedPort(protocol) => {
                write!(
                    formatter,
                    "a {protocol} rule names a port, which {protocol} has none of"
                )
            }
            Self::NetworksOnBothSides => write!(
                formatter,
                "a rule names networks on the side its direction does not use"
            ),
        }
    }
}

impl std::error::Error for RuleProblem {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum DirectionBody {
    In,
    Out,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum ProtocolBody {
    Tcp,
    Udp,
    Icmp,
    Esp,
    Gre,
}

#[derive(Clone, Serialize, Deserialize)]
struct RuleBody {
    direction: DirectionBody,
    protocol: ProtocolBody,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    port: Option<PortRange>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    source_ips: Vec<IpNetwork>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    destination_ips: Vec<IpNetwork>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    description: Option<String>,
}

fn protocol_name(protocol: ProtocolBody) -> String {
    format!("{protocol:?}").to_uppercase()
}

fn traffic(protocol: ProtocolBody, port: Option<PortRange>) -> Result<Traffic, RuleProblem> {
    match (protocol, port) {
        (ProtocolBody::Tcp, Some(port)) => Ok(Traffic::Tcp(port)),
        (ProtocolBody::Udp, Some(port)) => Ok(Traffic::Udp(port)),
        (ProtocolBody::Icmp, None) => Ok(Traffic::Icmp),
        (ProtocolBody::Esp, None) => Ok(Traffic::Esp),
        (ProtocolBody::Gre, None) => Ok(Traffic::Gre),
        (ProtocolBody::Tcp | ProtocolBody::Udp, None) => {
            Err(RuleProblem::MissingPort(protocol_name(protocol)))
        }
        (ProtocolBody::Icmp | ProtocolBody::Esp | ProtocolBody::Gre, Some(_)) => {
            Err(RuleProblem::UnexpectedPort(protocol_name(protocol)))
        }
    }
}

impl TryFrom<RuleBody> for Rule {
    type Error = RuleProblem;

    fn try_from(body: RuleBody) -> Result<Self, Self::Error> {
        let direction = match body.direction {
            DirectionBody::In if body.destination_ips.is_empty() => Direction::In {
                sources: body.source_ips,
            },
            DirectionBody::Out if body.source_ips.is_empty() => Direction::Out {
                destinations: body.destination_ips,
            },
            DirectionBody::In | DirectionBody::Out => {
                return Err(RuleProblem::NetworksOnBothSides);
            }
        };
        Ok(Self {
            direction,
            traffic: traffic(body.protocol, body.port)?,
            description: body.description,
        })
    }
}

impl From<Rule> for RuleBody {
    fn from(rule: Rule) -> Self {
        let (protocol, port) = match rule.traffic {
            Traffic::Tcp(port) => (ProtocolBody::Tcp, Some(port)),
            Traffic::Udp(port) => (ProtocolBody::Udp, Some(port)),
            Traffic::Icmp => (ProtocolBody::Icmp, None),
            Traffic::Esp => (ProtocolBody::Esp, None),
            Traffic::Gre => (ProtocolBody::Gre, None),
        };
        let (direction, source_ips, destination_ips) = match rule.direction {
            Direction::In { sources } => (DirectionBody::In, sources, Vec::new()),
            Direction::Out { destinations } => (DirectionBody::Out, Vec::new(), destinations),
        };
        Self {
            direction,
            protocol,
            port,
            source_ips,
            destination_ips,
            description: rule.description,
        }
    }
}

impl Display for Traffic {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Tcp(port) => write!(formatter, "TCP {port}"),
            Self::Udp(port) => write!(formatter, "UDP {port}"),
            Self::Icmp => formatter.write_str("ICMP"),
            Self::Esp => formatter.write_str("ESP"),
            Self::Gre => formatter.write_str("GRE"),
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::json;

    use super::{Direction, Rule, Traffic};
    use crate::network::{IpNetwork, PortRange};

    fn parse(value: serde_json::Value) -> Result<Rule, serde_json::Error> {
        serde_json::from_value(value)
    }

    #[test]
    fn reads_the_rules_hetzner_returns() {
        let ssh = parse(json!({
            "direction": "in",
            "protocol": "tcp",
            "port": "22",
            "source_ips": ["203.0.113.7/32"],
            "destination_ips": [],
            "description": "SSH"
        }))
        .unwrap();
        let ping = parse(json!({
            "direction": "in",
            "protocol": "icmp",
            "port": null,
            "source_ips": ["0.0.0.0/0"],
            "destination_ips": [],
            "description": null
        }))
        .unwrap();

        assert_eq!(ssh.traffic, Traffic::Tcp("22".parse().unwrap()));
        assert_eq!(
            ssh.direction,
            Direction::In {
                sources: vec!["203.0.113.7/32".parse().unwrap()]
            }
        );
        assert_eq!(ping.traffic, Traffic::Icmp);
    }

    #[test]
    fn refuses_rules_hetzner_could_not_hold() {
        let tcp_without_port =
            json!({ "direction": "in", "protocol": "tcp", "source_ips": ["0.0.0.0/0"] });
        let icmp_with_port = json!({ "direction": "in", "protocol": "icmp", "port": "22", "source_ips": ["0.0.0.0/0"] });
        let inbound_with_destination = json!({
            "direction": "in",
            "protocol": "gre",
            "source_ips": ["0.0.0.0/0"],
            "destination_ips": ["0.0.0.0/0"]
        });

        for refused in [tcp_without_port, icmp_with_port, inbound_with_destination] {
            assert!(parse(refused.clone()).is_err(), "{refused}");
        }
    }

    fn network() -> impl Strategy<Value = IpNetwork> {
        any::<std::net::IpAddr>().prop_map(IpNetwork::single)
    }

    fn port_range() -> impl Strategy<Value = PortRange> {
        (1_u16..=u16::MAX, 1_u16..=u16::MAX).prop_filter_map("a valid range", |(first, last)| {
            PortRange::new(first.min(last), first.max(last)).ok()
        })
    }

    fn traffic() -> impl Strategy<Value = Traffic> {
        prop_oneof![
            port_range().prop_map(Traffic::Tcp),
            port_range().prop_map(Traffic::Udp),
            Just(Traffic::Icmp),
            Just(Traffic::Esp),
            Just(Traffic::Gre),
        ]
    }

    fn direction() -> impl Strategy<Value = Direction> {
        let networks = || proptest::collection::vec(network(), 1..4);
        prop_oneof![
            networks().prop_map(|sources| Direction::In { sources }),
            networks().prop_map(|destinations| Direction::Out { destinations }),
        ]
    }

    proptest! {
        #[test]
        fn a_rule_survives_serializing_and_parsing(
            direction in direction(),
            traffic in traffic(),
            description in proptest::option::of("[a-zA-Z0-9 ,]{0,40}"),
        ) {
            let rule = Rule { direction, traffic, description };

            let parsed = parse(serde_json::to_value(&rule).unwrap()).unwrap();

            prop_assert_eq!(parsed, rule);
        }
    }
}
