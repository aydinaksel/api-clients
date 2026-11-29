use std::time::{Duration, Instant};

use wiremock::matchers::method;
use wiremock::{Mock, MockServer, ResponseTemplate};

const REQUEST_TIMEOUT: Duration = Duration::from_millis(200);
const SLOW_RESPONSE_DELAY: Duration = Duration::from_secs(5);

#[tokio::test]
async fn a_response_slower_than_the_request_timeout_fails_as_a_timeout() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_delay(SLOW_RESPONSE_DELAY))
        .mount(&server)
        .await;
    let client = http_transport::client(REQUEST_TIMEOUT).unwrap();

    let started = Instant::now();
    let error = http_transport::receive(client.get(server.uri()))
        .await
        .unwrap_err();

    assert!(error.is_timeout());
    assert!(started.elapsed() < SLOW_RESPONSE_DELAY);
}

#[tokio::test]
async fn reads_the_status_headers_and_body() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(
            ResponseTemplate::new(201)
                .insert_header("X-Example", "value")
                .set_body_string("created"),
        )
        .mount(&server)
        .await;
    let client = http_transport::client(REQUEST_TIMEOUT).unwrap();

    let response = http_transport::receive(client.get(server.uri()))
        .await
        .unwrap();

    assert_eq!(response.status.as_u16(), 201);
    assert_eq!(response.headers["x-example"], "value");
    assert_eq!(response.body, b"created");
}
