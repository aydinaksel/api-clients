use std::time::{Duration, Instant};

use reqwest::header::HeaderMap;
use reqwest::{RequestBuilder, StatusCode};
use tracing::{Level, event};

pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone)]
pub struct ReceivedResponse {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

pub fn client(request_timeout: Duration) -> Result<reqwest::Client, reqwest::Error> {
    reqwest::Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(request_timeout)
        .build()
}

pub async fn receive(request: RequestBuilder) -> Result<ReceivedResponse, reqwest::Error> {
    let (client, request) = request.build_split();
    let request = request?;
    let method = request.method().clone();
    let server_address = request.url().host_str().unwrap_or_default().to_owned();
    let path = request.url().path().to_owned();
    let started = Instant::now();
    let outcome = read_response(client.execute(request).await).await;
    let duration_milliseconds = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    match &outcome {
        Ok(response) => event!(
            name: "http.client.request.success",
            Level::DEBUG,
            http.request.method = %method,
            server.address = server_address,
            url.path = path,
            http.response.status_code = response.status.as_u16(),
            http.response.body.size = response.body.len(),
            duration_milliseconds,
            "{{http.request.method}} {{server.address}}{{url.path}} answered {{http.response.status_code}} in {{duration_milliseconds}} ms",
        ),
        Err(error) => event!(
            name: "http.client.request.failure",
            Level::DEBUG,
            http.request.method = %method,
            server.address = server_address,
            url.path = path,
            error.type = failure_type(error),
            error.message = %error,
            duration_milliseconds,
            "{{http.request.method}} {{server.address}}{{url.path}} failed after {{duration_milliseconds}} ms: {{error.message}}",
        ),
    }
    outcome
}

async fn read_response(
    response: Result<reqwest::Response, reqwest::Error>,
) -> Result<ReceivedResponse, reqwest::Error> {
    let response = response?;
    let status = response.status();
    let headers = response.headers().clone();
    let body = response.bytes().await?.to_vec();
    Ok(ReceivedResponse {
        status,
        headers,
        body,
    })
}

fn failure_type(error: &reqwest::Error) -> &'static str {
    if error.is_timeout() {
        "timeout"
    } else if error.is_connect() {
        "connect"
    } else if error.is_body() || error.is_decode() {
        "body"
    } else {
        "request"
    }
}
