use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use graphql_client::GraphQLQuery;
use reqwest::{StatusCode, Url};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use tokio::sync::Mutex;
use tokio::time::Instant;
use tracing::{Level, event};

use crate::error::{Error, ErrorKind, THROTTLED_CODE};

pub const ADMIN_API_VERSION: &str = "2026-10";

const ACCESS_TOKEN_PATH: &str = "admin/oauth/access_token";
const ACCESS_TOKEN_HEADER: &str = "X-Shopify-Access-Token";
const CLIENT_CREDENTIALS_GRANT: &str = "client_credentials";
const TOKEN_REFRESH_MARGIN: Duration = Duration::from_secs(5 * 60);
const MAXIMUM_THROTTLE_RETRIES: u32 = 5;
const MINIMUM_THROTTLE_WAIT: Duration = Duration::from_secs(1);
const MAXIMUM_THROTTLE_WAIT: Duration = Duration::from_secs(60);
const MAXIMUM_ERROR_BODY_CHARACTERS: usize = 500;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const COST_EXTENSION: &str = "cost";
const CODE_EXTENSION: &str = "code";

#[derive(Debug, Clone)]
pub struct Credentials {
    kind: CredentialsKind,
}

#[derive(Debug, Clone)]
enum CredentialsKind {
    ClientCredentials {
        client_id: String,
        client_secret: SecretString,
    },
    AccessToken(SecretString),
}

impl Credentials {
    pub fn client_credentials(
        client_id: impl Into<String>,
        client_secret: impl Into<String>,
    ) -> Self {
        Self {
            kind: CredentialsKind::ClientCredentials {
                client_id: client_id.into(),
                client_secret: SecretString::from(client_secret.into()),
            },
        }
    }

    pub fn access_token(access_token: impl Into<String>) -> Self {
        Self {
            kind: CredentialsKind::AccessToken(SecretString::from(access_token.into())),
        }
    }

    fn is_exchanged(&self) -> bool {
        matches!(self.kind, CredentialsKind::ClientCredentials { .. })
    }
}

#[derive(Debug, Clone)]
pub struct Shopify {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    http: reqwest::Client,
    graphql_url: Url,
    access_token_url: Url,
    credentials: Credentials,
    cached_token: Mutex<Option<CachedToken>>,
}

#[derive(Debug)]
struct CachedToken {
    value: SecretString,
    refresh_at: Instant,
}

#[derive(Deserialize)]
struct AccessTokenResponse {
    access_token: String,
    expires_in: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct QueryCost {
    requested_query_cost: f64,
    throttle_status: ThrottleStatus,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ThrottleStatus {
    currently_available: f64,
    restore_rate: f64,
}

enum Outcome<T> {
    Data(T),
    Throttled(Duration),
    Failed(Error),
}

impl Shopify {
    pub fn new(shop_url: &str, credentials: Credentials) -> Result<Self, Error> {
        let invalid = |reason: &dyn std::fmt::Display| {
            Error::new(ErrorKind::InvalidShopUrl {
                url: shop_url.to_owned(),
                reason: reason.to_string(),
            })
        };
        let shop_root = Url::parse(&format!("{}/", shop_url.trim_end_matches('/')))
            .map_err(|error| invalid(&error))?;
        if shop_root.cannot_be_a_base() {
            return Err(invalid(&"it has no path"));
        }
        let graphql_url = shop_root
            .join(&format!("admin/api/{ADMIN_API_VERSION}/graphql.json"))
            .map_err(|error| invalid(&error))?;
        let access_token_url = shop_root
            .join(ACCESS_TOKEN_PATH)
            .map_err(|error| invalid(&error))?;
        Ok(Self {
            inner: Arc::new(Inner {
                http: http_transport::client(REQUEST_TIMEOUT)?,
                graphql_url,
                access_token_url,
                credentials,
                cached_token: Mutex::new(None),
            }),
        })
    }

    pub(crate) async fn execute<Q: GraphQLQuery>(
        &self,
        variables: Q::Variables,
    ) -> Result<Q::ResponseData, Error> {
        let body = Q::build_query(variables);
        let mut throttle_retries: u32 = 0;
        let mut token_refreshed = false;
        loop {
            let token = self.access_token().await?;
            let request = self
                .inner
                .http
                .post(self.inner.graphql_url.clone())
                .header(ACCESS_TOKEN_HEADER, token.expose_secret())
                .json(&body);
            let response = http_transport::receive(request).await?;
            let status = response.status;
            if status == StatusCode::UNAUTHORIZED
                && self.inner.credentials.is_exchanged()
                && !token_refreshed
            {
                self.forget_access_token().await;
                token_refreshed = true;
                continue;
            }
            if !status.is_success() {
                return Err(status_error(status, &response.body));
            }
            let parsed: graphql_client::Response<Q::ResponseData> =
                serde_json::from_slice(&response.body)?;
            match outcome(parsed) {
                Outcome::Data(data) => return Ok(data),
                Outcome::Throttled(wait) if throttle_retries < MAXIMUM_THROTTLE_RETRIES => {
                    event!(
                        name: "shopify.graphql.throttled",
                        Level::DEBUG,
                        operation.name = body.operation_name,
                        retry.wait_milliseconds = wait.as_millis(),
                        "Shopify throttled {{operation.name}}, retrying in {{retry.wait_milliseconds}} ms",
                    );
                    tokio::time::sleep(wait).await;
                    throttle_retries = throttle_retries.saturating_add(1);
                }
                Outcome::Throttled(_) => return Err(throttled_error()),
                Outcome::Failed(error) => return Err(error),
            }
        }
    }

    async fn access_token(&self) -> Result<SecretString, Error> {
        match &self.inner.credentials.kind {
            CredentialsKind::AccessToken(token) => Ok(token.clone()),
            CredentialsKind::ClientCredentials {
                client_id,
                client_secret,
            } => {
                self.cached_or_exchanged_token(client_id, client_secret)
                    .await
            }
        }
    }

    async fn cached_or_exchanged_token(
        &self,
        client_id: &str,
        client_secret: &SecretString,
    ) -> Result<SecretString, Error> {
        let mut cached = self.inner.cached_token.lock().await;
        if let Some(token) = cached
            .as_ref()
            .filter(|token| Instant::now() < token.refresh_at)
        {
            return Ok(token.value.clone());
        }
        let token = self
            .exchange_client_credentials(client_id, client_secret)
            .await?;
        let value = token.value.clone();
        *cached = Some(token);
        Ok(value)
    }

    async fn exchange_client_credentials(
        &self,
        client_id: &str,
        client_secret: &SecretString,
    ) -> Result<CachedToken, Error> {
        let requested_at = Instant::now();
        let request = self
            .inner
            .http
            .post(self.inner.access_token_url.clone())
            .form(&[
                ("grant_type", CLIENT_CREDENTIALS_GRANT),
                ("client_id", client_id),
                ("client_secret", client_secret.expose_secret()),
            ]);
        let response = http_transport::receive(request).await?;
        if !response.status.is_success() {
            return Err(status_error(response.status, &response.body));
        }
        let token: AccessTokenResponse = serde_json::from_slice(&response.body)?;
        let lifetime = token
            .expires_in
            .map(Duration::from_secs)
            .map_or(Duration::ZERO, |lifetime| {
                lifetime.saturating_sub(TOKEN_REFRESH_MARGIN)
            });
        event!(
            name: "shopify.access_token.exchanged",
            Level::DEBUG,
            token.lifetime_seconds = lifetime.as_secs(),
            "exchanged Shopify client credentials for a token refreshed in {{token.lifetime_seconds}} s",
        );
        Ok(CachedToken {
            value: SecretString::from(token.access_token),
            refresh_at: requested_at.checked_add(lifetime).unwrap_or(requested_at),
        })
    }

    async fn forget_access_token(&self) {
        *self.inner.cached_token.lock().await = None;
    }
}

fn outcome<T>(response: graphql_client::Response<T>) -> Outcome<T> {
    let errors = response.errors.unwrap_or_default();
    if errors.is_empty() {
        return response.data.map_or_else(
            || Outcome::Failed(Error::new(ErrorKind::MissingData)),
            Outcome::Data,
        );
    }
    let code = errors.iter().find_map(error_code);
    if code.as_deref() == Some(THROTTLED_CODE) {
        return Outcome::Throttled(throttle_wait(response.extensions.as_ref()));
    }
    Outcome::Failed(Error::new(ErrorKind::GraphQl {
        code,
        messages: errors.into_iter().map(|error| error.message).collect(),
    }))
}

fn error_code(error: &graphql_client::Error) -> Option<String> {
    error
        .extensions
        .as_ref()
        .and_then(|extensions| extensions.get(CODE_EXTENSION))
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
}

fn throttle_wait(extensions: Option<&HashMap<String, serde_json::Value>>) -> Duration {
    let cost = extensions
        .and_then(|extensions| extensions.get(COST_EXTENSION))
        .and_then(|cost| QueryCost::deserialize(cost).ok());
    let Some(cost) = cost else {
        return MINIMUM_THROTTLE_WAIT;
    };
    let shortfall = cost.requested_query_cost - cost.throttle_status.currently_available;
    let seconds = (shortfall / cost.throttle_status.restore_rate).ceil();
    Duration::try_from_secs_f64(seconds)
        .unwrap_or(MAXIMUM_THROTTLE_WAIT)
        .clamp(MINIMUM_THROTTLE_WAIT, MAXIMUM_THROTTLE_WAIT)
}

fn throttled_error() -> Error {
    Error::new(ErrorKind::GraphQl {
        code: Some(THROTTLED_CODE.to_owned()),
        messages: vec![format!(
            "still throttled after {MAXIMUM_THROTTLE_RETRIES} retries"
        )],
    })
}

fn status_error(status: StatusCode, body: &[u8]) -> Error {
    Error::new(ErrorKind::Status {
        status: status.as_u16(),
        message: summarize_body(&String::from_utf8_lossy(body)),
    })
}

fn summarize_body(body: &str) -> String {
    let title = body
        .split_once("<title>")
        .and_then(|(_, rest)| rest.split_once("</title>"))
        .map(|(title, _)| title.trim());
    match title {
        Some(title) => title.to_owned(),
        None => body.chars().take(MAXIMUM_ERROR_BODY_CHARACTERS).collect(),
    }
}
