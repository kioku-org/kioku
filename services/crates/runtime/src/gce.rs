use std::{sync::Arc, time::Duration};

use async_trait::async_trait;
use reqwest::{StatusCode, Url};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::sync::Mutex;
use uuid::Uuid;

const METADATA_TOKEN_URL: &str =
    "http://metadata.google.internal/computeMetadata/v1/instance/service-accounts/default/token";
const COMPUTE_API_URL: &str = "https://compute.googleapis.com/compute/v1/";

#[derive(Clone, Debug)]
pub struct GceConfig {
    pub project: String,
    pub zone: String,
    pub template: String,
    pub service_account: String,
    pub compute_api_url: Url,
    pub metadata_token_url: Url,
}

impl GceConfig {
    pub fn new(
        project: impl Into<String>,
        zone: impl Into<String>,
        template: impl Into<String>,
        service_account: impl Into<String>,
    ) -> Self {
        Self {
            project: project.into(),
            zone: zone.into(),
            template: template.into(),
            service_account: service_account.into(),
            compute_api_url: Url::parse(COMPUTE_API_URL).expect("static compute URL is valid"),
            metadata_token_url: Url::parse(METADATA_TOKEN_URL)
                .expect("static metadata URL is valid"),
        }
    }

    fn zone_url(&self) -> Result<Url, GceError> {
        let project = validate_segment("project", &self.project)?;
        let zone = validate_segment("zone", &self.zone)?;
        self.compute_api_url
            .join(&format!("projects/{project}/zones/{zone}/"))
            .map_err(GceError::Url)
    }
}

#[derive(Debug, Error)]
pub enum GceError {
    #[error("invalid {0}: {1}")]
    InvalidInput(&'static str, String),
    #[error("GCE metadata token request failed: {0}")]
    Metadata(String),
    #[error("GCE request failed: {0}")]
    Http(#[from] reqwest::Error),
    #[error("GCE URL is invalid: {0}")]
    Url(#[from] url::ParseError),
    #[error("GCE returned HTTP {status}: {body}")]
    Api { status: StatusCode, body: String },
    #[error("GCE response was invalid: {0}")]
    Decode(#[from] serde_json::Error),
}

#[async_trait]
pub trait AccessTokenProvider: Send + Sync {
    async fn access_token(&self) -> Result<String, GceError>;
}

pub struct MetadataTokenProvider {
    http: reqwest::Client,
    url: Url,
}

impl MetadataTokenProvider {
    pub fn new(http: reqwest::Client, url: Url) -> Self {
        Self { http, url }
    }
}

#[derive(Deserialize)]
struct MetadataTokenResponse {
    access_token: String,
}

#[async_trait]
impl AccessTokenProvider for MetadataTokenProvider {
    async fn access_token(&self) -> Result<String, GceError> {
        let response = self
            .http
            .get(self.url.clone())
            .header("Metadata-Flavor", "Google")
            .timeout(Duration::from_secs(3))
            .send()
            .await
            .map_err(|error| GceError::Metadata(error.to_string()))?;
        let response = response
            .error_for_status()
            .map_err(|error| GceError::Metadata(error.to_string()))?;
        let token: MetadataTokenResponse = response
            .json()
            .await
            .map_err(|error| GceError::Metadata(error.to_string()))?;
        if token.access_token.is_empty() {
            return Err(GceError::Metadata("empty access token".into()));
        }
        Ok(token.access_token)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct GceOperation {
    pub name: String,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default, rename = "targetId", deserialize_with = "optional_id")]
    pub target_id: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct GceInstance {
    pub name: String,
    #[serde(deserialize_with = "id_string")]
    pub id: String,
    pub status: String,
    #[serde(default)]
    pub labels: std::collections::HashMap<String, String>,
    #[serde(default, rename = "serviceAccounts")]
    pub service_accounts: Vec<GceServiceAccount>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct GceServiceAccount {
    pub email: String,
}

impl GceInstance {
    pub fn belongs_to_bot(&self, expected_id: Option<&str>, service_account: &str) -> bool {
        expected_id.is_none_or(|id| id == self.id)
            && self
                .labels
                .get("kioku_role")
                .is_some_and(|role| role == "bot")
            && self
                .service_accounts
                .iter()
                .any(|account| account.email == service_account)
    }
}

#[async_trait]
pub trait ComputeApi: Send + Sync {
    async fn insert_from_template(
        &self,
        name: &str,
        request_id: Uuid,
    ) -> Result<GceOperation, GceError>;
    async fn get_instance(&self, name: &str) -> Result<Option<GceInstance>, GceError>;
    async fn get_operation(&self, name: &str) -> Result<Option<GceOperation>, GceError>;
    async fn delete_instance(&self, name: &str) -> Result<bool, GceError>;
}

pub struct GceClient {
    config: GceConfig,
    http: reqwest::Client,
    token_provider: Arc<dyn AccessTokenProvider>,
    request_gate: Mutex<()>,
}

impl GceClient {
    pub fn new(config: GceConfig) -> Result<Self, GceError> {
        let http = reqwest::Client::builder().build()?;
        let token_provider = Arc::new(MetadataTokenProvider::new(
            http.clone(),
            config.metadata_token_url.clone(),
        ));
        Ok(Self::with_token_provider(config, http, token_provider))
    }

    pub fn with_token_provider(
        config: GceConfig,
        http: reqwest::Client,
        token_provider: Arc<dyn AccessTokenProvider>,
    ) -> Self {
        Self {
            config,
            http,
            token_provider,
            request_gate: Mutex::new(()),
        }
    }

    async fn api_request<T: for<'de> Deserialize<'de>>(
        &self,
        method: reqwest::Method,
        url: Url,
        body: Option<serde_json::Value>,
        missing_is_ok: bool,
    ) -> Result<Option<T>, GceError> {
        let _guard = self.request_gate.lock().await;
        let token = self.token_provider.access_token().await?;
        let mut request = self
            .http
            .request(method, url)
            .bearer_auth(token)
            .timeout(Duration::from_secs(8));
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await?;
        if response.status() == StatusCode::NOT_FOUND && missing_is_ok {
            return Ok(None);
        }
        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            return Err(GceError::Api { status, body });
        }
        Ok(Some(response.json().await?))
    }
}

#[async_trait]
impl ComputeApi for GceClient {
    async fn insert_from_template(
        &self,
        name: &str,
        request_id: Uuid,
    ) -> Result<GceOperation, GceError> {
        validate_instance_name(name)?;
        let mut url = self.config.zone_url()?;
        let base = url.to_string();
        url.path_segments_mut()
            .map_err(|_| GceError::InvalidInput("compute API URL", base))?
            .pop_if_empty()
            .push("instances");
        url.query_pairs_mut()
            .append_pair("sourceInstanceTemplate", &self.config.template)
            .append_pair("requestId", &request_id.to_string());
        self.api_request(
            reqwest::Method::POST,
            url,
            Some(serde_json::json!({"name": name})),
            false,
        )
        .await?
        .ok_or_else(|| GceError::InvalidInput("insert response", "empty response".into()))
    }

    async fn get_instance(&self, name: &str) -> Result<Option<GceInstance>, GceError> {
        validate_instance_name(name)?;
        let mut url = self.config.zone_url()?;
        let base = url.to_string();
        url.path_segments_mut()
            .map_err(|_| GceError::InvalidInput("compute API URL", base))?
            .pop_if_empty()
            .extend(["instances", name]);
        self.api_request(reqwest::Method::GET, url, None, true)
            .await
    }

    async fn get_operation(&self, name: &str) -> Result<Option<GceOperation>, GceError> {
        let name = validate_segment("operation name", name)?;
        let mut url = self.config.zone_url()?;
        let base = url.to_string();
        url.path_segments_mut()
            .map_err(|_| GceError::InvalidInput("compute API URL", base))?
            .pop_if_empty()
            .extend(["operations", name]);
        self.api_request(reqwest::Method::GET, url, None, true)
            .await
    }

    async fn delete_instance(&self, name: &str) -> Result<bool, GceError> {
        validate_instance_name(name)?;
        let mut url = self.config.zone_url()?;
        let base = url.to_string();
        url.path_segments_mut()
            .map_err(|_| GceError::InvalidInput("compute API URL", base))?
            .pop_if_empty()
            .extend(["instances", name]);
        let result: Option<GceOperation> = self
            .api_request(reqwest::Method::DELETE, url, None, true)
            .await?;
        Ok(result.is_some())
    }
}

fn validate_segment<'a>(field: &'static str, value: &'a str) -> Result<&'a str, GceError> {
    if value.is_empty()
        || value.len() > 128
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_./".contains(&byte))
    {
        return Err(GceError::InvalidInput(field, value.to_owned()));
    }
    Ok(value)
}

fn validate_instance_name(name: &str) -> Result<(), GceError> {
    if !name.starts_with("kioku-bot-")
        || name.len() != "kioku-bot-".len() + 24
        || !name["kioku-bot-".len()..]
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
    {
        return Err(GceError::InvalidInput("instance name", name.to_owned()));
    }
    Ok(())
}

fn id_string<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    value
        .as_str()
        .map(str::to_owned)
        .or_else(|| value.as_u64().map(|id| id.to_string()))
        .ok_or_else(|| serde::de::Error::custom("expected a numeric or string GCE id"))
}

fn optional_id<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    value
        .map(|id| {
            id.as_str()
                .map(str::to_owned)
                .or_else(|| id.as_u64().map(|id| id.to_string()))
                .ok_or_else(|| serde::de::Error::custom("expected a numeric or string GCE id"))
        })
        .transpose()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct FakeTokenProvider(AtomicUsize);

    #[async_trait]
    impl AccessTokenProvider for FakeTokenProvider {
        async fn access_token(&self) -> Result<String, GceError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok("test-access-token".into())
        }
    }

    async fn fake_server() -> (Url, tokio::task::JoinHandle<()>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let task = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = vec![0; 8192];
            let read = stream.read(&mut request).await.unwrap();
            let request = String::from_utf8_lossy(&request[..read]);
            assert!(request
                .contains("POST /compute/v1/projects/test-project/zones/us-test1-a/instances?"));
            assert!(request.contains(
                "sourceInstanceTemplate=projects%2Ftest-project%2Fglobal%2FinstanceTemplates%2Fbot"
            ));
            assert!(request
                .to_ascii_lowercase()
                .contains("authorization: bearer test-access-token"));
            let body = r#"{"name":"operation-1","status":"PENDING","targetId":"1234"}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                body.len(), body
            );
            stream.write_all(response.as_bytes()).await.unwrap();
        });
        (
            Url::parse(&format!("http://{address}/compute/v1/")).unwrap(),
            task,
        )
    }

    #[tokio::test]
    async fn insert_uses_template_and_caller_stable_request_id() {
        let (base, server) = fake_server().await;
        let tokens = Arc::new(FakeTokenProvider(AtomicUsize::new(0)));
        let mut config = GceConfig::new(
            "test-project",
            "us-test1-a",
            "projects/test-project/global/instanceTemplates/bot",
            "bot@example.test",
        );
        config.compute_api_url = base;
        let client = GceClient::with_token_provider(config, reqwest::Client::new(), tokens.clone());
        let operation = client
            .insert_from_template("kioku-bot-0123456789abcdef01234567", Uuid::nil())
            .await
            .unwrap();
        assert_eq!(operation.name, "operation-1");
        assert_eq!(operation.target_id.as_deref(), Some("1234"));
        assert_eq!(tokens.0.load(Ordering::SeqCst), 1);
        server.await.unwrap();
    }

    #[test]
    fn foreign_or_mismatched_instances_are_rejected() {
        let instance: GceInstance = serde_json::from_value(serde_json::json!({
            "name": "kioku-bot-0123456789abcdef01234567",
            "id": 1234,
            "status": "RUNNING",
            "labels": {"kioku_role": "bot"},
            "serviceAccounts": [{"email":"bot@example.test"}]
        }))
        .unwrap();
        assert!(instance.belongs_to_bot(Some("1234"), "bot@example.test"));
        assert!(!instance.belongs_to_bot(Some("999"), "bot@example.test"));
        assert!(!instance.belongs_to_bot(None, "other@example.test"));
        assert!(instance.belongs_to_bot(None, "bot@example.test"));
    }

    #[test]
    fn invalid_instance_names_are_rejected_before_request() {
        assert!(validate_instance_name("kioku-bot-0123456789abcdef01234567").is_ok());
        assert!(validate_instance_name("kioku-bot-../instances/other").is_err());
        assert!(validate_instance_name("other-bot-0123456789abcdef01234567").is_err());
    }
}
