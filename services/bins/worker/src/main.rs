//! Persistent worker: owns scheduled HTTP callbacks and periodic reconciliation.
use std::{collections::HashMap, time::Duration};

use anyhow::Context;
use redis::AsyncCommands;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

const JOBS_KEY: &str = "scheduler:jobs";
const EXECUTING_KEY: &str = "scheduler:executing";
const HISTORY_KEY: &str = "scheduler:history";
const HISTORY_TTL_SECONDS: i64 = 7 * 24 * 60 * 60;
const POLL_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Clone, Debug, Deserialize, Serialize)]
struct ScheduledJob {
    job_id: String,
    execute_at: f64,
    #[serde(default)]
    status: String,
    request: ScheduledRequest,
    #[serde(default)]
    retry: RetrySpec,
    #[serde(default)]
    metadata: Value,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct ScheduledRequest {
    #[serde(default = "default_method")]
    method: String,
    url: String,
    #[serde(default)]
    headers: HashMap<String, String>,
    #[serde(default)]
    body: Option<Value>,
    #[serde(default = "default_timeout")]
    timeout: u64,
}

fn default_method() -> String {
    "POST".into()
}

fn default_timeout() -> u64 {
    30
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct RetrySpec {
    #[serde(default = "default_max_attempts")]
    max_attempts: u32,
    #[serde(default)]
    backoff: Vec<u64>,
    #[serde(default)]
    attempt: u32,
}

impl Default for RetrySpec {
    fn default() -> Self {
        Self {
            max_attempts: default_max_attempts(),
            backoff: Vec::new(),
            attempt: 0,
        }
    }
}

fn default_max_attempts() -> u32 {
    3
}

#[derive(Debug, Error)]
enum JobError {
    #[error("request failed: {0}")]
    Http(#[from] reqwest::Error),
    #[error("unsupported HTTP method: {0}")]
    Method(String),
    #[error("http status {0}")]
    Status(reqwest::StatusCode),
}

async fn execute(http: &reqwest::Client, job: &ScheduledJob) -> Result<Value, JobError> {
    let method = reqwest::Method::from_bytes(job.request.method.as_bytes())
        .map_err(|_| JobError::Method(job.request.method.clone()))?;
    let mut builder = http
        .request(method, &job.request.url)
        .timeout(Duration::from_secs(job.request.timeout.max(1)));
    for (name, value) in &job.request.headers {
        builder = builder.header(name, value);
    }
    if let Some(body) = &job.request.body {
        builder = builder.json(body);
    }
    let response = builder.send().await?;
    let status = response.status();
    let text = response.text().await?;
    if !status.is_success() {
        return Err(JobError::Status(status));
    }
    Ok(serde_json::from_str(&text).unwrap_or(Value::String(text)))
}

fn backoff_seconds(spec: &RetrySpec, attempt: u32) -> u64 {
    spec.backoff
        .get(attempt.saturating_sub(1) as usize)
        .copied()
        .unwrap_or(300)
}

async fn run_due_jobs(
    http: &reqwest::Client,
    redis: &mut redis::aio::ConnectionManager,
) -> anyhow::Result<usize> {
    let now: f64 = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64();
    let raw_jobs: Vec<String> = redis
        .zrangebyscore_limit(JOBS_KEY, "-inf", now, 0, 16)
        .await
        .context("read scheduled jobs")?;
    let mut processed = 0;
    for raw in raw_jobs {
        // Only one worker may own a job: ZREM is the lease.
        let removed: i64 = redis.zrem(JOBS_KEY, &raw).await?;
        if removed == 0 {
            continue;
        }
        let mut job: ScheduledJob = match serde_json::from_str(&raw) {
            Ok(job) => job,
            Err(error) => {
                tracing::warn!(%error, "discarding malformed scheduled job");
                continue;
            }
        };
        let _: () = redis.hset(EXECUTING_KEY, &job.job_id, &raw).await?;
        let result = execute(http, &job).await;
        let _: () = redis.hdel(EXECUTING_KEY, &job.job_id).await?;
        match result {
            Ok(body) => {
                job.status = "completed".into();
                let finished = serde_json::json!({
                    "job": job,
                    "response": body,
                });
                let _: () = redis
                    .hset(HISTORY_KEY, &job.job_id, finished.to_string())
                    .await?;
                let _: () = redis.expire(HISTORY_KEY, HISTORY_TTL_SECONDS).await?;
            }
            Err(error) => {
                job.retry.attempt += 1;
                if job.retry.attempt >= job.retry.max_attempts {
                    job.status = "failed".into();
                    let finished = serde_json::json!({
                        "job": job,
                        "error": error.to_string(),
                    });
                    let _: () = redis
                        .hset(HISTORY_KEY, &job.job_id, finished.to_string())
                        .await?;
                    let _: () = redis.expire(HISTORY_KEY, HISTORY_TTL_SECONDS).await?;
                } else {
                    job.status = "pending".into();
                    let delay = backoff_seconds(&job.retry, job.retry.attempt);
                    job.execute_at = now + delay as f64;
                    let raw = serde_json::to_string(&job)?;
                    let _: () = redis.zadd(JOBS_KEY, &raw, job.execute_at).await?;
                }
            }
        }
        processed += 1;
    }
    Ok(processed)
}

async fn worker_loop(
    http: &reqwest::Client,
    redis: &mut redis::aio::ConnectionManager,
) -> anyhow::Result<()> {
    loop {
        match run_due_jobs(http, redis).await {
            Ok(count) if count > 0 => tracing::debug!(count, "processed scheduled jobs"),
            Ok(_) => {}
            Err(error) => tracing::warn!(%error, "scheduler pass failed"),
        }
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();
    let pool = kioku_storage::connect().await?;
    kioku_storage::migrate(&pool).await?;
    kioku_admin::migrate(&pool).await?;
    let client = redis::Client::open(std::env::var("REDIS_URL")?)?;
    let mut redis = client.get_connection_manager().await?;
    let http = reqwest::Client::builder()
        .user_agent("kioku-worker/0.1")
        .build()?;
    tracing::info!("kioku-worker ready");
    tokio::select! {
        _ = kioku_storage::shutdown() => Ok(()),
        result = worker_loop(&http, &mut redis) => result,
    }
}
