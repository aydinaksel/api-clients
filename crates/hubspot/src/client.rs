use std::sync::Arc;
use std::time::Duration;

use reqwest::header::RETRY_AFTER;
use reqwest::{Method, RequestBuilder, Response, StatusCode, Url};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use tracing::{Level, event};

use crate::error::{Error, ErrorKind};

const DEFAULT_API_URL: &str = "https://api.hubapi.com/";
const MAXIMUM_RATE_LIMIT_RETRIES: u32 = 3;
const DEFAULT_RATE_LIMIT_WAIT: Duration = Duration::from_secs(10);
const MAXIMUM_RATE_LIMIT_WAIT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone)]
pub struct HubSpot {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    http: reqwest::Client,
    api_url: Url,
    access_token: SecretString,
}

#[derive(Deserialize)]
struct ErrorBody {
    message: Option<String>,
    category: Option<String>,
}

impl HubSpot {
    pub fn new(access_token: impl Into<String>) -> Result<Self, Error> {
        Self::with_api_url(DEFAULT_API_URL, access_token)
    }

    pub fn with_api_url(api_url: &str, access_token: impl Into<String>) -> Result<Self, Error> {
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
                http: reqwest::Client::new(),
                api_url,
                access_token: SecretString::from(access_token.into()),
            }),
        })
    }

    pub(crate) fn request(&self, method: Method, path: &str) -> Result<RequestBuilder, Error> {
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
            .bearer_auth(self.inner.access_token.expose_secret()))
    }

    pub(crate) async fn send<T: DeserializeOwned>(
        &self,
        request: RequestBuilder,
    ) -> Result<T, Error> {
        let response = self.send_raw(request).await?;
        let body = response.bytes().await?;
        Ok(serde_json::from_slice(&body)?)
    }

    pub(crate) async fn send_raw(&self, request: RequestBuilder) -> Result<Response, Error> {
        let mut retries: u32 = 0;
        loop {
            let Some(attempt) = request.try_clone() else {
                return successful(request.send().await?).await;
            };
            let response = attempt.send().await?;
            let status = response.status();
            if status.is_success() {
                return Ok(response);
            }
            if status == StatusCode::TOO_MANY_REQUESTS && retries < MAXIMUM_RATE_LIMIT_RETRIES {
                let wait = retry_after(&response);
                event!(
                    name: "hubspot.request.rate_limited",
                    Level::DEBUG,
                    retry.wait_milliseconds = wait.as_millis(),
                    "HubSpot rate limited the request, retrying in {{retry.wait_milliseconds}} ms",
                );
                tokio::time::sleep(wait).await;
                retries = retries.saturating_add(1);
                continue;
            }
            return Err(status_error(response).await);
        }
    }

    pub(crate) async fn send_optional<T: DeserializeOwned>(
        &self,
        request: RequestBuilder,
    ) -> Result<Option<T>, Error> {
        match self.send(request).await {
            Ok(found) => Ok(Some(found)),
            Err(error) if error.is_not_found() => Ok(None),
            Err(error) => Err(error),
        }
    }
}

async fn successful(response: Response) -> Result<Response, Error> {
    if response.status().is_success() {
        return Ok(response);
    }
    Err(status_error(response).await)
}

fn retry_after(response: &Response) -> Duration {
    response
        .headers()
        .get(RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok())
        .map_or(DEFAULT_RATE_LIMIT_WAIT, Duration::from_secs)
        .min(MAXIMUM_RATE_LIMIT_WAIT)
}

async fn status_error(response: Response) -> Error {
    let status = response.status().as_u16();
    let body = match response.bytes().await {
        Ok(body) => body,
        Err(error) => return Error::from(error),
    };
    let parsed = serde_json::from_slice::<ErrorBody>(&body).ok();
    let category = parsed.as_ref().and_then(|error| error.category.clone());
    let message = parsed
        .and_then(|error| error.message)
        .unwrap_or_else(|| String::from_utf8_lossy(&body).into_owned());
    Error::new(ErrorKind::Status {
        status,
        category,
        message,
    })
}
