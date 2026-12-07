use std::collections::BTreeMap;
use std::fmt::{self, Display, Formatter};
use std::net::Ipv4Addr;

use serde::{Deserialize, Serialize};

use crate::network::IpNetwork;
use crate::rule::Rule;

macro_rules! resource_id {
    ($name:ident) => {
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
        )]
        #[serde(transparent)]
        pub struct $name(u64);

        impl $name {
            pub const fn new(id: u64) -> Self {
                Self(id)
            }

            pub const fn get(self) -> u64 {
                self.0
            }
        }

        impl Display for $name {
            fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
                self.0.fmt(formatter)
            }
        }
    };
}

resource_id!(FirewallId);
resource_id!(ServerId);
resource_id!(ActionId);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Attachment {
    Server(ServerId),
    LabelSelector {
        selector: String,
        matched_servers: Vec<ServerId>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Firewall {
    pub id: FirewallId,
    pub name: String,
    pub labels: BTreeMap<String, String>,
    pub rules: Vec<Rule>,
    pub attachments: Vec<Attachment>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    pub id: ServerId,
    pub name: String,
    pub labels: BTreeMap<String, String>,
    pub public_ipv4: Option<Ipv4Addr>,
    pub public_ipv6: Option<IpNetwork>,
}

#[derive(Deserialize)]
pub(crate) struct FirewallBody {
    id: FirewallId,
    name: String,
    #[serde(default)]
    labels: BTreeMap<String, String>,
    #[serde(default)]
    rules: Vec<Rule>,
    #[serde(default)]
    applied_to: Vec<AttachmentBody>,
}

#[derive(Deserialize)]
struct AttachmentBody {
    #[serde(rename = "type")]
    kind: String,
    server: Option<ServerReference>,
    label_selector: Option<LabelSelectorBody>,
    #[serde(default)]
    applied_to_resources: Vec<AttachmentBody>,
}

#[derive(Deserialize)]
struct ServerReference {
    id: ServerId,
}

#[derive(Deserialize)]
struct LabelSelectorBody {
    selector: String,
}

#[derive(Deserialize)]
pub(crate) struct ServerBody {
    id: ServerId,
    name: String,
    #[serde(default)]
    labels: BTreeMap<String, String>,
    public_net: PublicNetworkBody,
}

#[derive(Deserialize)]
struct PublicNetworkBody {
    ipv4: Option<Ipv4Body>,
    ipv6: Option<Ipv6Body>,
}

#[derive(Deserialize)]
struct Ipv4Body {
    ip: Ipv4Addr,
}

#[derive(Deserialize)]
struct Ipv6Body {
    ip: IpNetwork,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownAttachment {
    pub firewall: String,
    pub kind: String,
}

impl Display for UnknownAttachment {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "firewall {} is applied to a {:?} resource this client does not know",
            self.firewall, self.kind
        )
    }
}

impl FirewallBody {
    pub(crate) fn into_firewall(self) -> Result<Firewall, UnknownAttachment> {
        let attachments = self
            .applied_to
            .into_iter()
            .map(|attachment| attachment.into_attachment(&self.name))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Firewall {
            id: self.id,
            name: self.name,
            labels: self.labels,
            rules: self.rules,
            attachments,
        })
    }
}

impl AttachmentBody {
    fn into_attachment(self, firewall: &str) -> Result<Attachment, UnknownAttachment> {
        let unknown = || UnknownAttachment {
            firewall: firewall.to_owned(),
            kind: self.kind.clone(),
        };
        match (self.kind.as_str(), &self.server, &self.label_selector) {
            ("server", Some(server), _) => Ok(Attachment::Server(server.id)),
            ("label_selector", _, Some(label_selector)) => Ok(Attachment::LabelSelector {
                selector: label_selector.selector.clone(),
                matched_servers: self
                    .applied_to_resources
                    .iter()
                    .filter_map(|resource| resource.server.as_ref().map(|server| server.id))
                    .collect(),
            }),
            _ => Err(unknown()),
        }
    }
}

impl From<ServerBody> for Server {
    fn from(body: ServerBody) -> Self {
        Self {
            id: body.id,
            name: body.name,
            labels: body.labels,
            public_ipv4: body.public_net.ipv4.map(|ipv4| ipv4.ip),
            public_ipv6: body.public_net.ipv6.map(|ipv6| ipv6.ip),
        }
    }
}

#[derive(Serialize)]
pub(crate) struct ServerTarget {
    id: ServerId,
}

#[derive(Serialize)]
pub(crate) struct LabelSelectorTarget {
    selector: String,
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum ResourceTarget {
    Server { server: ServerTarget },
    LabelSelector { label_selector: LabelSelectorTarget },
}

impl ResourceTarget {
    pub(crate) fn server(id: ServerId) -> Self {
        Self::Server {
            server: ServerTarget { id },
        }
    }
}

impl From<&Attachment> for ResourceTarget {
    fn from(attachment: &Attachment) -> Self {
        match attachment {
            Attachment::Server(id) => Self::server(*id),
            Attachment::LabelSelector { selector, .. } => Self::LabelSelector {
                label_selector: LabelSelectorTarget {
                    selector: selector.clone(),
                },
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ActionStatus {
    Running,
    Success,
    Error,
}

#[derive(Deserialize)]
pub(crate) struct ActionErrorBody {
    pub(crate) code: String,
    pub(crate) message: String,
}

#[derive(Deserialize)]
pub(crate) struct ActionBody {
    pub(crate) id: ActionId,
    pub(crate) command: String,
    pub(crate) status: ActionStatus,
    pub(crate) error: Option<ActionErrorBody>,
}
