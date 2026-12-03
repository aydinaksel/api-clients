use std::sync::Arc;
use std::time::Duration;

use http_transport::ReceivedResponse;
use reqwest::{RequestBuilder, Url};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use tracing::{Level, event};

use crate::error::{Error, ErrorKind};
use crate::resources::{Firewall, FirewallBody, Server, ServerBody};

const DEFAULT_API_URL: &str = "https://api.hetzner.cloud/v1/";
const FIREWALLS_PATH: &str = "firewalls";
const SERVERS_PATH: &str = "servers";
const MAXIMUM_PAGE_SIZE: &str = "50";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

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
