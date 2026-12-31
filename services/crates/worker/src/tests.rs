use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[test]
fn retry_defaults_and_custom_tail() {
    let mut spec = RetrySpec::default();
    assert_eq!(backoff_seconds(&spec, 1), 30);
    assert_eq!(backoff_seconds(&spec, 2), 120);
    spec.backoff = vec![3, 7];
    assert_eq!(backoff_seconds(&spec, 4), 7);
    spec.backoff.clear();
    assert_eq!(backoff_seconds(&spec, 1), 300);
}

#[tokio::test]
#[ignore = "requires an empty disposable TEST_REDIS_URL"]
async fn lease_recovery_retry_and_completion() -> anyhow::Result<()> {
    let mut db = redis::Client::open(std::env::var("TEST_REDIS_URL")?)?
        .get_connection_manager()
        .await?;
    let count: usize = redis::cmd("DBSIZE").query_async(&mut db).await?;
    anyhow::ensure!(count == 0, "expected empty Redis database");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}", listener.local_addr()?);
    let raw = json!({
        "job_id":"test", "execute_at":0, "status":"pending",
        "request":{"url":url}, "retry":{"backoff":[0]},
        "metadata":{"tags":[]}, "idempotency_key":"stable",
        "callback":{"on_success":format!("{url}/done")}
    })
    .to_string();
    let mut job: ScheduledJob = serde_json::from_str(&raw)?;
    let _: () = db.zadd(JOBS_KEY, &raw, 0).await?;
    assert!(claim(&mut db, &raw, &job, "old").await?);
    assert!(!claim(&mut db, &raw, &job, "racer").await?);
    assert_eq!(recover(&mut db).await?, 0);
    let _: () = db.zadd(LEASES_KEY, "test", 0).await?;
    assert_eq!(recover(&mut db).await?, 1);
    assert!(claim(&mut db, &raw, &job, "new").await?);
    job.status = "failed".into();
    assert!(!finish(&mut db, &job, "old").await?);
    let _: () = db.zadd(LEASES_KEY, "test", 0).await?;

    let server = tokio::spawn(async move {
        for status in ["503 Unavailable", "200 OK", "200 OK"] {
            let (mut socket, _) = listener.accept().await?;
            let mut request = Vec::new();
            loop {
                let mut buf = [0; 1024];
                let n = socket.read(&mut buf).await?;
                anyhow::ensure!(n > 0);
                request.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&request);
                if let Some((headers, body)) = text.split_once("\r\n\r\n") {
                    if headers.starts_with("POST /done ") {
                        let Ok(payload) = serde_json::from_str::<Value>(body) else {
                            continue;
                        };
                        assert_eq!(payload["status"], "completed");
                        assert_eq!(payload["result"]["body_preview"], "ok");
                        assert!(payload.get("request").is_none());
                    }
                    break;
                }
            }
            socket
                .write_all(
                    format!(
                        "HTTP/1.1 {status}\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok"
                    )
                    .as_bytes(),
                )
                .await?;
        }
        Ok::<_, anyhow::Error>(())
    });
    let http = reqwest::Client::builder().no_proxy().build()?;
    assert_eq!(run_due_jobs(&http, &mut db).await?, 1);
    assert_eq!(db.zcard::<_, usize>(JOBS_KEY).await?, 1);
    assert_eq!(run_due_jobs(&http, &mut db).await?, 1);
    tokio::time::timeout(Duration::from_secs(2), server).await???;
    let record: String = db.hget(HISTORY_KEY, "test").await?;
    let history: Value = serde_json::from_str(&record)?;
    assert_eq!(history["status"], "completed");
    assert_eq!(history["retry"]["attempt"], 1);
    assert_eq!(history["idempotency_key"], "stable");
    assert_eq!(history["metadata"]["tags"], json!([]));
    for key in [
        JOBS_KEY,
        EXECUTING_KEY,
        LEASES_KEY,
        OWNERS_KEY,
        ORIGINAL_KEY,
    ] {
        assert!(!db.exists::<_, bool>(key).await?);
    }
    Ok(())
}
