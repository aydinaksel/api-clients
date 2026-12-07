use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use http_transport::ReceivedResponse;
use reqwest::{RequestBuilder, Url};
use secrecy::{ExposeSecret, SecretString};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tracing::{Level, event};

use crate::error::{Error, ErrorKind};
use crate::resources::{
    ActionBody, ActionStatus, Attachment, Firewall, FirewallBody, FirewallId, ResourceTarget,
    Server, ServerBody, ServerId,
};
use crate::rule::Rule;

const DEFAULT_API_URL: &str = "https://api.hetzner.cloud/v1/";
const FIREWALLS_PATH: &str = "firewalls";
const SERVERS_PATH: &str = "servers";
const ACTIONS_PATH: &str = "actions";
const MAXIMUM_PAGE_SIZE: &str = "50";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const ACTION_POLL_INTERVAL: Duration = Duration::from_secs(1);
const ACTION_POLL_ATTEMPTS: u32 = 120;

#[derive(Debug, Clone)]
pub struct HetznerCloud {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    http: reqwest::Client,
    api_url: Url,
    token: SecretString,
}

#[derive(Deserialize)]
struct ErrorEnvelope {
    error: ErrorBody,
}

#[derive(Deserialize)]
struct ErrorBody {
    code: Option<String>,
    message: Option<String>,
}

#[derive(Deserialize)]
struct Meta {
    pagination: Option<Pagination>,
}

#[derive(Deserialize)]
struct Pagination {
    next_page: Option<u32>,
}

#[derive(Deserialize)]
struct FirewallPage {
    firewalls: Vec<FirewallBody>,
    meta: Option<Meta>,
}

#[derive(Deserialize)]
struct ServerPage {
    servers: Vec<ServerBody>,
    meta: Option<Meta>,
}

#[derive(Serialize)]
struct CreateFirewallRequest<'request> {
    name: &'request str,
    labels: &'request BTreeMap<String, String>,
    rules: &'request [Rule],
    apply_to: Vec<ResourceTarget>,
}

#[derive(Deserialize)]
struct CreateFirewallResponse {
    firewall: FirewallBody,
    #[serde(default)]
    actions: Vec<ActionBody>,
}

#[derive(Serialize)]
struct UpdateLabelsRequest<'request> {
    labels: &'request BTreeMap<String, String>,
}

#[derive(Serialize)]
struct SetRulesRequest<'request> {
    rules: &'request [Rule],
}

#[derive(Serialize)]
struct ApplyToResourcesRequest {
    apply_to: Vec<ResourceTarget>,
}

#[derive(Serialize)]
struct RemoveFromResourcesRequest {
    remove_from: Vec<ResourceTarget>,
}

#[derive(Deserialize)]
struct ActionsResponse {
    actions: Vec<ActionBody>,
}

#[derive(Deserialize)]
struct ActionResponse {
    action: ActionBody,
}

fn firewall_path(id: FirewallId) -> String {
    format!("{FIREWALLS_PATH}/{id}")
}

fn firewall_action_path(id: FirewallId, action: &str) -> String {
    format!("{FIREWALLS_PATH}/{id}/actions/{action}")
}

fn failure(action: ActionBody) -> Error {
    Error::new(ErrorKind::ActionFailed {
        command: action.command,
        reason: action
            .error
            .map(|error| format!("{}: {}", error.code, error.message)),
    })
}

fn next_page(meta: Option<Meta>) -> Option<u32> {
    meta.and_then(|meta| meta.pagination)
        .and_then(|pagination| pagination.next_page)
}

impl HetznerCloud {
    pub fn new(token: impl Into<String>) -> Result<Self, Error> {
        Self::with_api_url(DEFAULT_API_URL, token)
    }

    pub fn with_api_url(api_url: &str, token: impl Into<String>) -> Result<Self, Error> {
        let invalid = |reason: &dyn std::fmt::Display| {
            Error::new(ErrorKind::InvalidApiUrl {
                url: api_url.to_owned(),
                reason: reason.to_string(),
            })
        };
        let api_url = Url::parse(&format!("{}/", api_url.trim_end_matches('/')))
            .map_err(|error| invalid(&error))?;
        if api_url.cannot_be_a_base() {
            return Err(invalid(&"it has no path"));
        }
        Ok(Self {
            inner: Arc::new(Inner {
                http: http_transport::client(REQUEST_TIMEOUT)?,
                api_url,
                token: SecretString::from(token.into()),
            }),
        })
    }

    pub async fn firewalls(&self) -> Result<Vec<Firewall>, Error> {
        let mut firewalls = Vec::new();
        let mut page_number: u32 = 1;
        loop {
            let page: FirewallPage = self.get_page(FIREWALLS_PATH, page_number).await?;
            for body in page.firewalls {
                firewalls.push(body.into_firewall()?);
            }
            match next_page(page.meta) {
                Some(next) => page_number = next,
                None => break,
            }
        }
        event!(
            name: "hetzner_cloud.firewalls.listed",
            Level::DEBUG,
            firewalls.count = firewalls.len(),
            "listed {{firewalls.count}} Hetzner Cloud firewalls",
        );
        Ok(firewalls)
    }

    pub async fn servers(&self) -> Result<Vec<Server>, Error> {
        let mut servers = Vec::new();
        let mut page_number: u32 = 1;
        loop {
            let page: ServerPage = self.get_page(SERVERS_PATH, page_number).await?;
            servers.extend(page.servers.into_iter().map(Server::from));
            match next_page(page.meta) {
                Some(next) => page_number = next,
                None => break,
            }
        }
        Ok(servers)
    }

    pub async fn create_firewall(
        &self,
        name: &str,
        labels: &BTreeMap<String, String>,
        rules: &[Rule],
        servers: &[ServerId],
    ) -> Result<Firewall, Error> {
        let body = CreateFirewallRequest {
            name,
            labels,
            rules,
            apply_to: servers
                .iter()
                .copied()
                .map(ResourceTarget::server)
                .collect(),
        };
        let response: CreateFirewallResponse = self
            .send_json(reqwest::Method::POST, FIREWALLS_PATH, &body)
            .await?;
        self.wait_for_actions(response.actions).await?;
        let firewall = response.firewall.into_firewall()?;
        event!(
            name: "hetzner_cloud.firewall.created",
            Level::DEBUG,
            firewall.id = firewall.id.get(),
            firewall.name = firewall.name.as_str(),
            "created Hetzner Cloud firewall {{firewall.name}} ({{firewall.id}})",
        );
        Ok(firewall)
    }

    pub async fn set_firewall_labels(
        &self,
        firewall: FirewallId,
        labels: &BTreeMap<String, String>,
    ) -> Result<(), Error> {
        let request = self
            .request(reqwest::Method::PUT, &firewall_path(firewall))?
            .json(&UpdateLabelsRequest { labels });
        send(request).await?;
        event!(
            name: "hetzner_cloud.firewall.labelled",
            Level::DEBUG,
            firewall.id = firewall.get(),
            "relabelled Hetzner Cloud firewall {{firewall.id}}",
        );
        Ok(())
    }

    pub async fn set_firewall_rules(
        &self,
        firewall: FirewallId,
        rules: &[Rule],
    ) -> Result<(), Error> {
        self.firewall_action(firewall, "set_rules", &SetRulesRequest { rules })
            .await
    }

    pub async fn apply_firewall_to_servers(
        &self,
        firewall: FirewallId,
        servers: &[ServerId],
    ) -> Result<(), Error> {
        let body = ApplyToResourcesRequest {
            apply_to: servers
                .iter()
                .copied()
                .map(ResourceTarget::server)
                .collect(),
        };
        self.firewall_action(firewall, "apply_to_resources", &body)
            .await
    }

    pub async fn remove_firewall_from(
        &self,
        firewall: FirewallId,
        attachments: &[Attachment],
    ) -> Result<(), Error> {
        let body = RemoveFromResourcesRequest {
            remove_from: attachments.iter().map(ResourceTarget::from).collect(),
        };
        self.firewall_action(firewall, "remove_from_resources", &body)
            .await
    }

    pub async fn delete_firewall(&self, firewall: FirewallId) -> Result<(), Error> {
        send(self.request(reqwest::Method::DELETE, &firewall_path(firewall))?).await?;
        event!(
            name: "hetzner_cloud.firewall.deleted",
            Level::DEBUG,
            firewall.id = firewall.get(),
            "deleted Hetzner Cloud firewall {{firewall.id}}",
        );
        Ok(())
    }

    async fn firewall_action<B: Serialize>(
        &self,
        firewall: FirewallId,
        action: &str,
        body: &B,
    ) -> Result<(), Error> {
        let response: ActionsResponse = self
            .send_json(
                reqwest::Method::POST,
                &firewall_action_path(firewall, action),
                body,
            )
            .await?;
        self.wait_for_actions(response.actions).await?;
        event!(
            name: "hetzner_cloud.firewall.action.success",
            Level::DEBUG,
            firewall.id = firewall.get(),
            action.name = action,
            "ran {{action.name}} on Hetzner Cloud firewall {{firewall.id}}",
        );
        Ok(())
    }

    async fn wait_for_actions(&self, actions: Vec<ActionBody>) -> Result<(), Error> {
        for action in actions {
            self.wait_for_action(action).await?;
        }
        Ok(())
    }

    async fn wait_for_action(&self, mut action: ActionBody) -> Result<(), Error> {
        for _ in 0..ACTION_POLL_ATTEMPTS {
            match action.status {
                ActionStatus::Success => return Ok(()),
                ActionStatus::Error => return Err(failure(action)),
                ActionStatus::Running => {}
            }
            event!(
                name: "hetzner_cloud.action.waiting",
                Level::DEBUG,
                action.id = action.id.get(),
                action.command = action.command.as_str(),
                "waiting for Hetzner Cloud action {{action.command}} ({{action.id}})",
            );
            tokio::time::sleep(ACTION_POLL_INTERVAL).await;
            let request = self.request(
                reqwest::Method::GET,
                &format!("{ACTIONS_PATH}/{}", action.id),
            )?;
            let response = send(request).await?;
            action = serde_json::from_slice::<ActionResponse>(&response.body)?.action;
        }
        Err(Error::new(ErrorKind::ActionTimedOut {
            command: action.command,
            id: action.id,
        }))
    }

    async fn send_json<B: Serialize, T: DeserializeOwned>(
        &self,
        method: reqwest::Method,
        path: &str,
        body: &B,
    ) -> Result<T, Error> {
        let response = send(self.request(method, path)?.json(body)).await?;
        Ok(serde_json::from_slice(&response.body)?)
    }

    async fn get_page<T: DeserializeOwned>(
        &self,
        path: &str,
        page_number: u32,
    ) -> Result<T, Error> {
        let page_number_text = page_number.to_string();
        let request = self.request(reqwest::Method::GET, path)?.query(&[
            ("page", page_number_text.as_str()),
            ("per_page", MAXIMUM_PAGE_SIZE),
        ]);
        let response = send(request).await?;
        Ok(serde_json::from_slice(&response.body)?)
    }

    fn request(&self, method: reqwest::Method, path: &str) -> Result<RequestBuilder, Error> {
        let url = self.inner.api_url.join(path).map_err(|error| {
            Error::new(ErrorKind::InvalidApiUrl {
                url: format!("{}{path}", self.inner.api_url),
                reason: error.to_string(),
            })
        })?;
        Ok(self
            .inner
            .http
            .request(method, url)
            .bearer_auth(self.inner.token.expose_secret()))
    }
}

async fn send(request: RequestBuilder) -> Result<ReceivedResponse, Error> {
    let response = http_transport::receive(request).await?;
    if response.status.is_success() {
        return Ok(response);
    }
    let parsed = serde_json::from_slice::<ErrorEnvelope>(&response.body).ok();
    let code = parsed
        .as_ref()
        .and_then(|envelope| envelope.error.code.clone());
    let message = parsed
        .and_then(|envelope| envelope.error.message)
        .unwrap_or_else(|| String::from_utf8_lossy(&response.body).into_owned());
    Err(Error::new(ErrorKind::Status {
        status: response.status.as_u16(),
        code,
        message,
    }))
}
