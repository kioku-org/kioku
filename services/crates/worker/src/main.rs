//! Persistent worker: owns scheduled HTTP callbacks and periodic reconciliation.
#[cfg(test)]
mod tests;
use std::{collections::HashMap, time::Duration};

use redis::AsyncCommands;
use serde::{Deserialize, Serialize};
use serde_json::json;
use serde_json::Value;
use thiserror::Error;

const JOBS_KEY: &str = "scheduler:jobs";
const EXECUTING_KEY: &str = "scheduler:executing";
const LEASES_KEY: &str = "scheduler:leases";
const OWNERS_KEY: &str = "scheduler:owners";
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
    #[serde(flatten)]
    extra: serde_json::Map<String, Value>,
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
    #[serde(default = "default_backoff")]
    backoff: Vec<u64>,
    #[serde(default)]
    attempt: u32,
}

impl Default for RetrySpec {
    fn default() -> Self {
        Self {
            max_attempts: default_max_attempts(),
            backoff: default_backoff(),
            attempt: 0,
        }
    }
}

fn default_backoff() -> Vec<u64> {
    vec![30, 120, 300]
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
        builder = if let Some(text) = body.as_str() {
            if !job
                .request
                .headers
                .keys()
                .any(|k| k.eq_ignore_ascii_case("content-type"))
            {
                builder = builder.header("Content-Type", "application/json");
            }
            builder.body(text.to_owned())
        } else {
            builder.json(body)
        };
    }
    let start = std::time::Instant::now();
    let mut response = builder.send().await.map_err(reqwest::Error::without_url)?;
    let status = response.status();
    if status.is_server_error() || status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err(JobError::Status(status));
    }
    let mut preview = Vec::new();
    while preview.len() < 800 {
        let Some(chunk) = response
            .chunk()
            .await
            .map_err(reqwest::Error::without_url)?
        else {
            break;
        };
        preview.extend_from_slice(&chunk[..chunk.len().min(800 - preview.len())]);
    }
    Ok(json!({
        "status_code": status.as_u16(),
        "response_time_ms": start.elapsed().as_millis(),
        "body_preview": (!preview.is_empty()).then(|| String::from_utf8_lossy(&preview).chars().take(200).collect::<String>())
    }))
}

fn backoff_seconds(spec: &RetrySpec, attempt: u32) -> u64 {
    spec.backoff
        .get(attempt.saturating_sub(1) as usize)
        .or_else(|| spec.backoff.last())
        .copied()
        .unwrap_or(300)
}

type Connection = redis::aio::ConnectionManager;

// Keep the original member verbatim for recovery. Re-encoding via Lua can
// change JSON arrays and large integer IDs. Delivery is at least once.
const ORIGINAL_KEY: &str = "scheduler:original";

async fn recover(redis: &mut Connection) -> redis::RedisResult<usize> {
    redis::Script::new(r#"
        local ids = redis.call('ZRANGEBYSCORE', KEYS[1], '-inf', redis.call('TIME')[1], 'LIMIT', 0, 16)
        for _, id in ipairs(ids) do
            local raw = redis.call('HGET', KEYS[2], id)
            if raw then redis.call('ZADD', KEYS[3], 0, raw) end
            redis.call('ZREM', KEYS[1], id)
            redis.call('HDEL', KEYS[2], id)
            redis.call('HDEL', KEYS[4], id)
            redis.call('HDEL', KEYS[5], id)
        end
        return #ids
    "#).key(LEASES_KEY).key(ORIGINAL_KEY).key(JOBS_KEY).key(EXECUTING_KEY).key(OWNERS_KEY)
        .invoke_async(redis).await
}

async fn claim(
    redis: &mut Connection,
    raw: &str,
    job: &ScheduledJob,
    owner: &str,
) -> anyhow::Result<bool> {
    let mut executing = serde_json::to_value(job)?;
    executing["status"] = json!("executing");
    Ok(redis::Script::new(
        r#"
        local score = redis.call('ZSCORE', KEYS[1], ARGV[1])
        local now = redis.call('TIME')
        if not score or tonumber(score) > tonumber(now[1]) + tonumber(now[2])/1000000
            or redis.call('HEXISTS', KEYS[2], ARGV[2]) == 1 then return 0 end
        redis.call('HSET', KEYS[2], ARGV[2], ARGV[3])
        redis.call('HSET', KEYS[3], ARGV[2], ARGV[4])
        redis.call('HSET', KEYS[4], ARGV[2], ARGV[1])
        redis.call('ZADD', KEYS[5], tonumber(now[1]) + tonumber(ARGV[5]) + 30, ARGV[2])
        return redis.call('ZREM', KEYS[1], ARGV[1])
    "#,
    )
    .key(JOBS_KEY)
    .key(EXECUTING_KEY)
    .key(OWNERS_KEY)
    .key(ORIGINAL_KEY)
    .key(LEASES_KEY)
    .arg(raw)
    .arg(&job.job_id)
    .arg(executing.to_string())
    .arg(owner)
    .arg(job.request.timeout)
    .invoke_async(redis)
    .await?)
}

async fn finish(redis: &mut Connection, job: &ScheduledJob, owner: &str) -> anyhow::Result<bool> {
    Ok(redis::Script::new(
        r#"
        if redis.call('HGET', KEYS[1], ARGV[1]) ~= ARGV[2] then return 0 end
        if ARGV[4] == 'pending' then
            redis.call('ZADD', KEYS[2], ARGV[5], ARGV[3])
        else
            redis.call('HSET', KEYS[3], ARGV[1], ARGV[3])
            redis.call('EXPIRE', KEYS[3], ARGV[6])
        end
        redis.call('HDEL', KEYS[1], ARGV[1])
        redis.call('HDEL', KEYS[4], ARGV[1])
        redis.call('HDEL', KEYS[5], ARGV[1])
        redis.call('ZREM', KEYS[6], ARGV[1])
        return 1
    "#,
    )
    .key(OWNERS_KEY)
    .key(JOBS_KEY)
    .key(HISTORY_KEY)
    .key(EXECUTING_KEY)
    .key(ORIGINAL_KEY)
    .key(LEASES_KEY)
    .arg(&job.job_id)
    .arg(owner)
    .arg(serde_json::to_string(job)?)
    .arg(&job.status)
    .arg(job.execute_at)
    .arg(HISTORY_TTL_SECONDS)
    .invoke_async(redis)
    .await?)
}

async fn notify(http: &reqwest::Client, job: &ScheduledJob) {
    let key = match job.status.as_str() {
        "completed" => "on_success",
        "failed" => "on_failure",
        _ => return,
    };
    let Some(url) = job.extra.get("callback").and_then(|c| c[key].as_str()) else {
        return;
    };
    let payload = json!({
        "job_id": job.job_id, "status": job.status, "metadata": job.metadata,
        "result": job.extra.get("result"), "error": job.extra.get("error")
    });
    if http
        .post(url)
        .timeout(Duration::from_secs(10))
        .json(&payload)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .is_err()
    {
        tracing::warn!("scheduled job callback failed");
    }
}

async fn run_due_jobs(http: &reqwest::Client, redis: &mut Connection) -> anyhow::Result<usize> {
    recover(redis).await?;
    let (secs, micros): (u64, u64) = redis::cmd("TIME").query_async(redis).await?;
    let now = secs as f64 + micros as f64 / 1e6;
    let raw_jobs: Vec<String> = redis
        .zrangebyscore_limit(JOBS_KEY, "-inf", now, 0, 16)
        .await?;
    let mut processed = 0;
    for raw in raw_jobs {
        let Ok(mut job) = serde_json::from_str::<ScheduledJob>(&raw) else {
            redis::pipe()
                .atomic()
                .zrem(JOBS_KEY, &raw)
                .ignore()
                .sadd("scheduler:malformed", &raw)
                .ignore()
                .query_async::<()>(redis)
                .await?;
            tracing::warn!("quarantined malformed scheduled job");
            continue;
        };
        let owner = uuid::Uuid::new_v4().to_string();
        if !claim(redis, &raw, &job, &owner).await? {
            continue;
        }
        let result = execute(http, &job).await;
        let (secs, micros): (u64, u64) = redis::cmd("TIME").query_async(redis).await?;
        let finished = secs as f64 + micros as f64 / 1e6;
        match result {
            Ok(body) => {
                job.status = "completed".into();
                job.extra.insert("result".into(), body);
                job.extra.insert("completed_at".into(), json!(finished));
            }
            Err(error) => {
                job.retry.attempt = job.retry.attempt.saturating_add(1);
                if job.retry.attempt >= job.retry.max_attempts {
                    job.status = "failed".into();
                    job.extra.insert("error".into(), json!(error.to_string()));
                    job.extra.insert("failed_at".into(), json!(finished));
                } else {
                    job.status = "pending".into();
                    job.execute_at =
                        finished + backoff_seconds(&job.retry, job.retry.attempt) as f64;
                }
            }
        }
        if finish(redis, &job, &owner).await? {
            notify(http, &job).await;
            processed += 1;
        }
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
