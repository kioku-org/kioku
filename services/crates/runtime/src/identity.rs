use std::{
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use async_trait::async_trait;
use jsonwebtoken::{decode, jwk::JwkSet, Algorithm, DecodingKey, Validation};
use reqwest::Url;
use serde::Deserialize;
use thiserror::Error;
use tokio::sync::Mutex;

const GOOGLE_JWKS_URL: &str = "https://www.googleapis.com/oauth2/v3/certs";
const GOOGLE_ISSUERS: [&str; 2] = ["https://accounts.google.com", "accounts.google.com"];

#[derive(Debug, Error)]
pub enum IdentityError {
    #[error("identity token is invalid")]
    InvalidToken,
    #[error("identity token audience does not match")]
    InvalidAudience,
    #[error("identity token issuer is not Google")]
    InvalidIssuer,
    #[error("Google identity key request failed: {0}")]
    KeyFetch(String),
    #[error("Google identity token claims are incomplete")]
    InvalidClaims,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct GoogleIdentityClaims {
    pub iss: String,
    pub aud: serde_json::Value,
    pub exp: u64,
    pub iat: u64,
    pub sub: String,
    pub email: String,
    #[serde(default)]
    pub email_verified: bool,
    pub google: GoogleTokenData,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct GoogleTokenData {
    pub compute_engine: ComputeEngineClaims,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct ComputeEngineClaims {
    pub project_id: String,
    pub zone: String,
    pub instance_name: String,
    pub instance_id: String,
}

impl GoogleIdentityClaims {
    pub fn matches_instance(
        &self,
        service_account: &str,
        project: &str,
        zone: &str,
        instance_name: &str,
        instance_id: &str,
    ) -> bool {
        self.email_verified
            && self.email == service_account
            && self.google.compute_engine.project_id == project
            && self.google.compute_engine.zone == zone
            && self.google.compute_engine.instance_name == instance_name
            && self.google.compute_engine.instance_id == instance_id
    }
}

#[async_trait]
pub trait IdentityTokenVerifier: Send + Sync {
    async fn verify(
        &self,
        token: &str,
        expected_audience: &str,
    ) -> Result<GoogleIdentityClaims, IdentityError>;
}

struct CachedKeys {
    expires_at: Instant,
    keys: JwkSet,
}

pub struct GoogleJwkVerifier {
    http: reqwest::Client,
    jwks_url: Url,
    cached_keys: Mutex<Option<CachedKeys>>,
}

impl GoogleJwkVerifier {
    pub fn new() -> Self {
        Self::with_url(
            reqwest::Client::new(),
            Url::parse(GOOGLE_JWKS_URL).expect("static Google JWK URL is valid"),
        )
    }

    pub fn with_url(http: reqwest::Client, jwks_url: Url) -> Self {
        Self {
            http,
            jwks_url,
            cached_keys: Mutex::new(None),
        }
    }

    async fn key_set(&self) -> Result<Arc<JwkSet>, IdentityError> {
        let mut cache = self.cached_keys.lock().await;
        if let Some(cached) = cache
            .as_ref()
            .filter(|cached| cached.expires_at > Instant::now())
        {
            return Ok(Arc::new(cached.keys.clone()));
        }
        let response = self
            .http
            .get(self.jwks_url.clone())
            .send()
            .await
            .map_err(|error| IdentityError::KeyFetch(error.to_string()))?;
        if !response.status().is_success() {
            return Err(IdentityError::KeyFetch(format!(
                "HTTP {}",
                response.status()
            )));
        }
        let ttl = response
            .headers()
            .get(reqwest::header::CACHE_CONTROL)
            .and_then(|value| value.to_str().ok())
            .and_then(cache_max_age)
            .unwrap_or(Duration::from_secs(3600));
        let keys = response
            .json::<JwkSet>()
            .await
            .map_err(|error| IdentityError::KeyFetch(error.to_string()))?;
        *cache = Some(CachedKeys {
            expires_at: Instant::now() + ttl,
            keys: keys.clone(),
        });
        Ok(Arc::new(keys))
    }
}

impl Default for GoogleJwkVerifier {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl IdentityTokenVerifier for GoogleJwkVerifier {
    async fn verify(
        &self,
        token: &str,
        expected_audience: &str,
    ) -> Result<GoogleIdentityClaims, IdentityError> {
        let header = jsonwebtoken::decode_header(token).map_err(|_| IdentityError::InvalidToken)?;
        let kid = header.kid.ok_or(IdentityError::InvalidToken)?;
        if header.alg != Algorithm::RS256 {
            return Err(IdentityError::InvalidToken);
        }
        let keys = self.key_set().await?;
        let jwk = keys.find(&kid).ok_or(IdentityError::InvalidToken)?;
        let decoding_key = DecodingKey::from_jwk(jwk).map_err(|_| IdentityError::InvalidToken)?;

        let mut validation = Validation::new(Algorithm::RS256);
        validation.set_audience(&[expected_audience]);
        validation.set_issuer(&GOOGLE_ISSUERS);
        let claims = decode::<GoogleIdentityClaims>(token, &decoding_key, &validation)
            .map_err(|_| IdentityError::InvalidToken)?
            .claims;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| IdentityError::InvalidClaims)?
            .as_secs();
        if claims.iat > now.saturating_add(60)
            || claims.exp <= claims.iat
            || claims.email.is_empty()
            || claims.sub.is_empty()
            || claims.google.compute_engine.project_id.is_empty()
            || claims.google.compute_engine.zone.is_empty()
            || claims.google.compute_engine.instance_name.is_empty()
            || claims.google.compute_engine.instance_id.is_empty()
        {
            return Err(IdentityError::InvalidClaims);
        }
        Ok(claims)
    }
}

fn cache_max_age(value: &str) -> Option<Duration> {
    value.split(',').map(str::trim).find_map(|directive| {
        directive
            .strip_prefix("max-age=")?
            .parse::<u64>()
            .ok()
            .map(Duration::from_secs)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claims() -> GoogleIdentityClaims {
        GoogleIdentityClaims {
            iss: "https://accounts.google.com".into(),
            aud: serde_json::json!("https://kioku.example/gce/bootstrap"),
            exp: 2_000_000_000,
            iat: 1_900_000_000,
            sub: "1234567890".into(),
            email: "bot@example.test".into(),
            email_verified: true,
            google: GoogleTokenData {
                compute_engine: ComputeEngineClaims {
                    project_id: "kioku-prod".into(),
                    zone: "asia-southeast1-a".into(),
                    instance_name: "kioku-bot-0123456789abcdef01234567".into(),
                    instance_id: "123456789".into(),
                },
            },
        }
    }

    #[test]
    fn identity_claims_are_scoped_to_one_expected_instance() {
        let claims = claims();
        assert!(claims.matches_instance(
            "bot@example.test",
            "kioku-prod",
            "asia-southeast1-a",
            "kioku-bot-0123456789abcdef01234567",
            "123456789"
        ));
        assert!(!claims.matches_instance(
            "other@example.test",
            "kioku-prod",
            "asia-southeast1-a",
            "kioku-bot-0123456789abcdef01234567",
            "123456789"
        ));
        assert!(!claims.matches_instance(
            "bot@example.test",
            "kioku-prod",
            "asia-southeast1-a",
            "kioku-bot-0123456789abcdef01234567",
            "different-id"
        ));
    }

    #[test]
    fn cache_control_max_age_is_parsed() {
        assert_eq!(
            cache_max_age("public, max-age=3600"),
            Some(Duration::from_secs(3600))
        );
        assert_eq!(cache_max_age("no-cache"), None);
    }
}
