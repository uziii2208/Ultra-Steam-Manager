//! Shared HTTP client with consistent user agent, timeout, and error mapping.

use std::time::Duration;

use reqwest::header::COOKIE;
use serde_json::Value;

/// Default user agent sent with every request.
pub const USER_AGENT_VALUE: &str = "UltraSteamManager/1.1 (+https://github.com/uziii2208)";
/// Default timeout applied when building the underlying client.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(25);

#[derive(Debug, Clone, thiserror::Error)]
pub enum HttpError {
    #[error("timeout")]
    Timeout,
    #[error("http status {0}")]
    Status(u16),
    #[error("network: {0}")]
    Network(String),
    #[error("decode: {0}")]
    Decode(String),
}

/// Cheap-to-clone wrapper around `reqwest::Client`.
#[derive(Debug, Clone)]
pub struct HttpClient {
    client: reqwest::Client,
}

impl Default for HttpClient {
    fn default() -> Self {
        Self::new()
    }
}

impl HttpClient {
    pub fn new() -> Self {
        let client = reqwest::Client::builder()
            .user_agent(USER_AGENT_VALUE)
            .timeout(DEFAULT_TIMEOUT)
            .build()
            .expect("failed to build HTTP client");
        Self { client }
    }

    pub async fn get_text(&self, url: &str, timeout: Duration) -> Result<String, HttpError> {
        let response = self
            .client
            .get(url)
            .timeout(timeout)
            .send()
            .await
            .map_err(map_send_error)?;
        let response = ensure_success(response)?;
        response.text().await.map_err(map_send_error)
    }

    pub async fn get_json(&self, url: &str, timeout: Duration) -> Result<Value, HttpError> {
        let response = self
            .client
            .get(url)
            .timeout(timeout)
            .send()
            .await
            .map_err(map_send_error)?;
        let response = ensure_success(response)?;
        response.json::<Value>().await.map_err(|err| {
            if err.is_timeout() {
                HttpError::Timeout
            } else if let Some(status) = err.status() {
                HttpError::Status(status.as_u16())
            } else {
                HttpError::Decode(err.to_string())
            }
        })
    }

    pub async fn head_ok(&self, url: &str, timeout: Duration) -> bool {
        match self.client.head(url).timeout(timeout).send().await {
            Ok(response) => response.status().is_success(),
            Err(_) => false,
        }
    }

    pub async fn get_text_with_cookie(
        &self,
        url: &str,
        cookie_header: &str,
        timeout: Duration,
    ) -> Result<String, HttpError> {
        let response = self
            .client
            .get(url)
            .header(COOKIE, cookie_header)
            .timeout(timeout)
            .send()
            .await
            .map_err(map_send_error)?;
        let response = ensure_success(response)?;
        response.text().await.map_err(map_send_error)
    }
}

fn ensure_success(response: reqwest::Response) -> Result<reqwest::Response, HttpError> {
    if response.status().is_success() {
        Ok(response)
    } else {
        Err(HttpError::Status(response.status().as_u16()))
    }
}

fn map_send_error(err: reqwest::Error) -> HttpError {
    if err.is_timeout() {
        HttpError::Timeout
    } else if let Some(status) = err.status() {
        HttpError::Status(status.as_u16())
    } else {
        HttpError::Network(err.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn get_text_and_user_agent_and_json() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/hello"))
            .and(header(
                "user-agent",
                "UltraSteamManager/1.1 (+https://github.com/uziii2208)",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_string("xin chào"))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/data"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({"ok": true, "n": 3})),
            )
            .mount(&server)
            .await;
        let http = HttpClient::new();
        let text = http
            .get_text(&format!("{}/hello", server.uri()), Duration::from_secs(2))
            .await
            .unwrap();
        assert_eq!(text, "xin chào");
        let json = http
            .get_json(&format!("{}/data", server.uri()), Duration::from_secs(2))
            .await
            .unwrap();
        assert_eq!(json["n"], 3);
    }

    #[tokio::test]
    async fn errors_map_to_status_timeout_and_decode() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/missing"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/slow"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_delay(Duration::from_millis(300))
                    .set_body_string("x"),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/bad-json"))
            .respond_with(ResponseTemplate::new(200).set_body_string("not json"))
            .mount(&server)
            .await;
        let http = HttpClient::new();
        assert!(matches!(
            http.get_text(&format!("{}/missing", server.uri()), Duration::from_secs(2))
                .await,
            Err(HttpError::Status(404))
        ));
        assert!(matches!(
            http.get_text(&format!("{}/slow", server.uri()), Duration::from_millis(50))
                .await,
            Err(HttpError::Timeout)
        ));
        assert!(matches!(
            http.get_json(
                &format!("{}/bad-json", server.uri()),
                Duration::from_secs(2)
            )
            .await,
            Err(HttpError::Decode(_))
        ));
    }

    #[tokio::test]
    async fn head_ok_and_cookie_header() {
        let server = MockServer::start().await;
        Mock::given(method("HEAD"))
            .and(path("/exists"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        Mock::given(method("HEAD"))
            .and(path("/gone"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/cookie"))
            .and(header("cookie", "sessionid=abc; steamLoginSecure=xyz"))
            .respond_with(ResponseTemplate::new(200).set_body_string("ok"))
            .mount(&server)
            .await;
        let http = HttpClient::new();
        assert!(
            http.head_ok(&format!("{}/exists", server.uri()), Duration::from_secs(2))
                .await
        );
        assert!(
            !http
                .head_ok(&format!("{}/gone", server.uri()), Duration::from_secs(2))
                .await
        );
        let body = http
            .get_text_with_cookie(
                &format!("{}/cookie", server.uri()),
                "sessionid=abc; steamLoginSecure=xyz",
                Duration::from_secs(2),
            )
            .await
            .unwrap();
        assert_eq!(body, "ok");
    }
}
