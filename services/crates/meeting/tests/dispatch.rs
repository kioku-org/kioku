use axum::{
    body::{to_bytes, Body},
    http::Request,
    Router,
};
use serde_json::{json, Value};
use tower::ServiceExt;

async fn api(app: &Router, uid: i32, method: &str, path: &str, body: Value) -> (u16, Value) {
    let mut req = Request::builder()
        .uri(path)
        .method(method)
        .header("content-type", "application/json");
    if uid > 0 {
        req = req.header("x-user-id", uid);
    }
    let res = app
        .clone()
        .oneshot(req.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap();
    (
        res.status().as_u16(),
        serde_json::from_slice(&to_bytes(res.into_body(), 100000).await.unwrap()).unwrap(),
    )
}
#[tokio::test]
#[ignore = "needs dedicated empty TEST_DATABASE_URL and TEST_REDIS_URL"]
async fn dispatch() {
    let pool = sqlx::PgPool::connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await
        .unwrap();
    sqlx::raw_sql("CREATE SCHEMA kioku; CREATE TABLE kioku.marker AS SELECT 7 AS value")
        .execute(&pool)
        .await
        .unwrap();
    kioku_storage::migrate(&pool).await.unwrap();
    kioku_storage::migrate(&pool).await.unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, i32>("SELECT value FROM kioku.marker")
            .fetch_one(&pool)
            .await
            .unwrap(),
        7
    );
    let client = redis::Client::open(std::env::var("TEST_REDIS_URL").unwrap()).unwrap();
    let app = kioku_meeting::router(pool.clone(), client.get_connection_manager().await.unwrap());
    let join = json!({"meeting_url":"https://meet.google.com/abc-defg-hij","language":"id"});
    assert_eq!(api(&app, 0, "POST", "/bots", join.clone()).await.0, 401);
    for invalid in [
        json!({"meeting_url":"https://evilzoom.us/j/123456789"}),
        json!({"meeting_url":join["meeting_url"],"authenticated":true}),
        json!({"meeting_url":join["meeting_url"],"recording_enabled":true}),
    ] {
        assert_eq!(api(&app, 1, "POST", "/bots", invalid).await.0, 422);
    }
    let (x, y) = tokio::join!(
        api(&app, 1, "POST", "/bots", join.clone()),
        api(&app, 1, "POST", "/bots", join)
    );
    let mut codes = [x.0, y.0];
    codes.sort();
    assert_eq!(codes, [201, 409]);
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM kioku.bot_jobs")
            .fetch_one(&pool)
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        api(
            &app,
            1,
            "POST",
            "/bots",
            json!({"platform":"google_meet","native_meeting_id":"def-ghij-klm"})
        )
        .await
        .0,
        429
    );
    assert_eq!(api(&app, 2, "GET", "/bots/id/1", Value::Null).await.0, 404);
    assert_eq!(
        api(&app, 1, "GET", "/meetings?offset=1&limit=1", Value::Null)
            .await
            .1["meetings"],
        json!([])
    );
    let key = "/transcripts/google_meet/abc-defg-hij";
    assert_eq!(api(&app, 2, "GET", key, Value::Null).await.0, 404);
    sqlx::raw_sql("INSERT INTO kioku.meeting_sessions(meeting_id,session_uid) VALUES(1,'session'); INSERT INTO kioku.transcriptions(meeting_id,start_time,end_time,text,session_uid) VALUES(1,1,2,'selamat pagi','session')").execute(&pool).await.unwrap();
    let (_, t) = api(&app, 1, "GET", key, Value::Null).await;
    assert_eq!(t["segments"][0]["text"], "selamat pagi");
    assert!(t["segments"][0]["absolute_start_time"].is_string());
    for uid in [1, 2] {
        let response = api(
            &app,
            uid,
            "POST",
            "/ws/authorize-subscribe",
            json!({"meetings":[{"platform":"google_meet","native_meeting_id":"abc-defg-hij"}]}),
        )
        .await;
        assert_eq!(
            response.1["authorized"].as_array().unwrap().len(),
            usize::from(uid == 1)
        );
    }
    // A stale dashboard tab must never act on the newest meeting with the same URL.
    for (method, path) in [
        ("PATCH", "/meetings/google_meet/abc-defg-hij"),
        ("DELETE", "/meetings/google_meet/abc-defg-hij"),
        ("DELETE", "/bots/google_meet/abc-defg-hij"),
        ("GET", "/bots/google_meet/abc-defg-hij/chat"),
        ("POST", "/bots/google_meet/abc-defg-hij/chat"),
    ] {
        let response = api(&app, 1, method, &format!("{path}?meeting_id=0"), json!({})).await;
        assert_eq!(response.0, 404);
    }
    for _ in 0..2 {
        assert_eq!(
            api(
                &app,
                1,
                "DELETE",
                "/bots/google_meet/abc-defg-hij",
                Value::Null
            )
            .await
            .0,
            200
        );
    }
    assert_eq!(
        sqlx::query_scalar::<_, String>("SELECT state FROM kioku.bot_jobs")
            .fetch_one(&pool)
            .await
            .unwrap(),
        "stopping"
    );
}
