use crate::config::Settings;
use anyhow::{ensure, Context};
use reqwest::{Client, Url};
use serde::Deserialize;
use std::time::Duration;
use tokio::sync::Semaphore;

pub struct HivemindEmbedder {
    client: Client,
    endpoint: Url,
    key: String,
    pub model: String,
    pub version: String,
    requests: Semaphore,
}

#[derive(Deserialize)]
struct Response {
    embeddings: Vec<Vec<f32>>,
}

impl HivemindEmbedder {
    pub fn new(settings: &Settings) -> anyhow::Result<Self> {
        let base = settings.embedding_api_url.trim_end_matches('/');
        let endpoint = if base.contains("://") {
            Url::parse(&format!("{base}/api/embed"))?
        } else {
            Url::parse(&format!("http://{base}/api/embed"))?
        };
        ensure!(
            matches!(endpoint.scheme(), "http" | "https"),
            "invalid embedding endpoint"
        );
        Ok(Self {
            client: Client::builder()
                .connect_timeout(Duration::from_secs(5))
                .timeout(Duration::from_secs(45))
                .redirect(reqwest::redirect::Policy::none())
                .build()?,
            endpoint,
            key: settings.embedding_api_key.clone(),
            model: settings.embedding_model.clone(),
            version: settings.embedding_version.clone(),
            requests: Semaphore::new(4),
        })
    }

    pub async fn embed(
        &self,
        texts: &[&str],
        expected: Option<usize>,
    ) -> anyhow::Result<Vec<Vec<f32>>> {
        let _permit = self
            .requests
            .try_acquire()
            .context("embedding queue full")?;
        let mut request = self
            .client
            .post(self.endpoint.clone())
            .json(&serde_json::json!({"model": self.model, "input": texts, "truncate": false}));
        if !self.key.is_empty() {
            request = request.bearer_auth(&self.key);
        }
        let response = request
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(reqwest::Error::without_url)?
            .json::<Response>()
            .await
            .map_err(reqwest::Error::without_url)?;
        ensure!(
            !texts.is_empty() && response.embeddings.len() == texts.len(),
            "unexpected embedding count"
        );
        for vector in &response.embeddings {
            validate(vector, expected)?;
        }
        Ok(response.embeddings)
    }
}

fn validate(vector: &[f32], expected: Option<usize>) -> anyhow::Result<()> {
    ensure!(
        (1..=16000).contains(&vector.len()) && expected.is_none_or(|n| n == vector.len()),
        "invalid embedding dimension"
    );
    let norm: f32 = vector.iter().map(|x| x * x).sum();
    ensure!(
        norm.is_finite() && norm > 0.0,
        "invalid embedding magnitude"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_vectors() {
        for vector in [&[][..], &[0.0], &[f32::INFINITY], &[f32::NAN], &[1.0, 2.0]] {
            assert!(validate(vector, Some(1)).is_err());
        }
        assert!(validate(&[1.0], Some(1)).is_ok());
    }
}
