use axum::{
    body::{to_bytes, Body},
    http::{Method, Request, StatusCode},
    Router,
};
use kioku_admin::{migrate, router_with_config, Config};
use serde_json::{json, Value};
use sqlx::{postgres::PgPoolOptions, PgPool};
use tower::ServiceExt;

const ADMIN: (&str, &str) = ("x-admin-api-key", "test-admin");
const ANALYTICS: (&str, &str) = ("x-admin-api-key", "test-analytics");
const INTERNAL: (&str, &str) = ("x-internal-secret", "test-internal");

fn test_config() -> Config {
    Config {
        admin_token: Some(ADMIN.1.to_owned()),
        analytics_token: Some(ANALYTICS.1.to_owned()),
        internal_secret: Some(INTERNAL.1.to_owned()),
        dev_mode: false,
    }
}

async fn request(
    app: &Router,
    method: Method,
    uri: &str,
    credentials: Option<(&str, &str)>,
    body: Value,
) -> (StatusCode, Value) {
    let mut request = Request::builder().method(method).uri(uri);
    if let Some((header, value)) = credentials {
        request = request.header(header, value);
    }
    let body = if body.is_null() {
        Body::empty()
    } else {
        request = request.header("content-type", "application/json");
        Body::from(body.to_string())
    };
    let response = app
        .clone()
        .oneshot(request.body(body).unwrap())
        .await
        .unwrap();
    let status = response.status();
    assert_eq!(
        response.headers().get("x-content-type-options").unwrap(),
        "nosniff"
    );
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (status, body)
}

#[tokio::test]
async fn fails_closed_before_parsing_request_bodies() {
    let pool = PgPoolOptions::new()
        .connect_lazy("postgresql://invalid@localhost/test")
        .unwrap();
    let unconfigured = router_with_config(pool.clone(), Config::default());
    let configured = router_with_config(pool, test_config());

    assert_eq!(
        request(
            &unconfigured,
            Method::POST,
            "/internal/validate",
            None,
            Value::Null
        )
        .await,
        (
            StatusCode::SERVICE_UNAVAILABLE,
            json!({"detail": "INTERNAL_API_SECRET not configured"})
        )
    );
    assert_eq!(
        request(
            &configured,
            Method::POST,
            "/internal/validate",
            Some(ADMIN),
            Value::Null
        )
        .await,
        (
            StatusCode::FORBIDDEN,
            json!({"detail": "Invalid internal secret"})
        )
    );
    assert_eq!(
        request(
            &unconfigured,
            Method::POST,
            "/admin/users",
            None,
            Value::Null
        )
        .await
        .0,
        StatusCode::INTERNAL_SERVER_ERROR
    );
    assert_eq!(
        request(
            &configured,
            Method::POST,
            "/admin/users",
            Some(ANALYTICS),
            Value::Null
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        request(&configured, Method::GET, "/admin/users", None, Value::Null).await,
        (StatusCode::FORBIDDEN, json!({"detail": "Missing API key"}))
    );
    assert_eq!(
        request(&configured, Method::PUT, "/user/webhook", None, Value::Null).await,
        (
            StatusCode::UNAUTHORIZED,
            json!({"detail": "Missing API Key"})
        )
    );
}

async fn fixtures(pool: &PgPool) {
    sqlx::raw_sql(include_str!("fixtures/meetings.sql"))
        .execute(pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn postgres_contracts() {
    let Ok(url) = std::env::var("KIOKU_ADMIN_TEST_DATABASE_URL") else {
        eprintln!("Set KIOKU_ADMIN_TEST_DATABASE_URL to run Admin PostgreSQL contracts");
        return;
    };
    let pool = PgPoolOptions::new()
        .max_connections(5)
        .connect(&url)
        .await
        .unwrap();
    migrate(&pool).await.unwrap();
    fixtures(&pool).await;
    let app = router_with_config(pool.clone(), test_config());
    let email = format!("admin-contract-{}@example.com", rand::random::<u64>());
    let another_email = format!("admin-contract-{}@example.com", rand::random::<u64>());

    let first = request(
        &app,
        Method::POST,
        "/admin/users",
        Some(ADMIN),
        json!({"email": email, "tier": "team"}),
    );
    let retry = request(
        &app,
        Method::POST,
        "/admin/users",
        Some(ADMIN),
        json!({"email": email, "tier": "team"}),
    );
    let (first, retry) = tokio::join!(first, retry);
    assert!([first.0, retry.0].contains(&StatusCode::CREATED));
    assert!([first.0, retry.0].contains(&StatusCode::OK));
    assert_eq!(first.1, retry.1);
    assert_eq!(first.1["tier"], "team");
    let user_id = first.1["id"].as_i64().unwrap() as i32;
    let user_uri = format!("/admin/users/{user_id}");
    let (_, other) = request(
        &app,
        Method::POST,
        "/admin/users",
        Some(ADMIN),
        json!({"email": another_email}),
    )
    .await;
    let other_id = other["id"].as_i64().unwrap() as i32;

    let initial = request(
        &app,
        Method::PATCH,
        &user_uri,
        Some(ADMIN),
        json!({"data": {"existing": true}, "name": "A Name"}),
    );
    assert_eq!(initial.await.0, StatusCode::OK);
    let patch_one = request(
        &app,
        Method::PATCH,
        &user_uri,
        Some(ADMIN),
        json!({"data": {"one": 1}}),
    );
    let patch_two = request(
        &app,
        Method::PATCH,
        &user_uri,
        Some(ADMIN),
        json!({"data": {"two": 2}, "name": null}),
    );
    let (one, two) = tokio::join!(patch_one, patch_two);
    assert_eq!((one.0, two.0), (StatusCode::OK, StatusCode::OK));
    let (status, user) = request(
        &app,
        Method::GET,
        &format!("/admin/users/email/{email}"),
        Some(ADMIN),
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(user["data"], json!({"existing": true, "one": 1, "two": 2}));
    assert!(user["name"].is_null());
    assert_eq!(
        request(
            &app,
            Method::PATCH,
            &user_uri,
            Some(ADMIN),
            json!({"email": another_email})
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );

    let scoped_uri =
        format!("{user_uri}/tokens?scope=invalid&scopes=tx%2Cbot&name=Browser&expires_in=3600");
    let (status, token) = request(&app, Method::POST, &scoped_uri, Some(ADMIN), Value::Null).await;
    assert_eq!(status, StatusCode::CREATED, "{token}");
    assert_eq!(token["scopes"], json!(["tx", "bot"]));
    let value = token["token"].as_str().unwrap();
    assert!(value.starts_with("kioku_tx_"));
    let token_id = token["id"].as_i64().unwrap();
    let user_header = Some(("x-api-key", value));
    assert_eq!(
        request(
            &app,
            Method::POST,
            &format!("{user_uri}/tokens?scopes=,&name=Empty"),
            Some(ADMIN),
            Value::Null
        )
        .await
        .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );

    let (status, webhook) = request(&app, Method::PUT, "/user/webhook", user_header,
        json!({"webhook_url": "https://8.8.8.8", "webhook_secret": " private ", "webhook_events": {"meeting.completed": true}})).await;
    assert_eq!(status, StatusCode::OK, "{webhook}");
    assert_eq!(webhook["data"]["webhook_url"], "https://8.8.8.8/");
    assert!(webhook["data"].get("webhook_secret").is_none());
    assert_eq!(
        request(
            &app,
            Method::PUT,
            "/user/webhook",
            user_header,
            json!({"webhook_url": "http://127.0.0.1"})
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        request(
            &app,
            Method::PUT,
            "/user/webhook",
            user_header,
            json!({"webhook_url": "https://1.1.1.1"})
        )
        .await
        .0,
        StatusCode::OK
    );
    let (status, validation) = request(
        &app,
        Method::POST,
        "/internal/validate",
        Some(INTERNAL),
        json!({"token": value}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{validation}");
    assert_eq!(validation["user_id"], user_id);
    assert_eq!(validation["webhook_secret"], "private");
    assert_eq!(
        validation["webhook_events"],
        json!({"meeting.completed": true})
    );
    assert_eq!(request(&app, Method::PUT, "/user/webhook", user_header,
        json!({"webhook_url": "https://1.1.1.1", "webhook_secret": null, "webhook_events": null})).await.0, StatusCode::OK);
    let (_, validation) = request(
        &app,
        Method::POST,
        "/internal/validate",
        Some(INTERNAL),
        json!({"token": value}),
    )
    .await;
    assert!(validation.get("webhook_secret").is_none());
    assert!(validation.get("webhook_events").is_none());

    let (_, workspace) = request(
        &app,
        Method::PUT,
        "/user/workspace-git",
        user_header,
        json!({"repo": "org/project"}),
    )
    .await;
    assert_eq!(workspace["data"]["workspace_git"]["branch"], "main");
    let (status, workspace) = request(
        &app,
        Method::DELETE,
        "/user/workspace-git",
        user_header,
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(workspace["data"].get("workspace_git").is_none());
    let (_, other_user) = request(
        &app,
        Method::GET,
        &format!("/admin/users/{other_id}"),
        Some(ADMIN),
        Value::Null,
    )
    .await;
    assert_eq!(other_user["data"], json!({}));

    let (status, details) = request(&app, Method::GET, &user_uri, Some(ADMIN), Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert!(details["api_tokens"][0]["last_used_at"].is_string());
    assert_eq!(
        request(&app, Method::GET, &user_uri, Some(ANALYTICS), Value::Null)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        request(
            &app,
            Method::GET,
            "/admin/users?skip=0&limit=1",
            Some(ANALYTICS),
            Value::Null
        )
        .await
        .1
        .as_array()
        .unwrap()
        .len(),
        1
    );

    let meeting_id: i32 = sqlx::query_scalar("INSERT INTO kioku.meetings
        (user_id, platform, platform_specific_id, status, start_time, end_time, data)
        VALUES ($1, 'google_meet', 'abc-defg-hij', 'completed', '2025-03-01T08:00:00', '2025-03-01T08:05:30',
          '{\"completion_reason\": \"stopped\", \"join_time\": 5, \"webhook_secret\": \"private\"}') RETURNING id")
        .bind(user_id).fetch_one(&pool).await.unwrap();
    sqlx::query(
        "INSERT INTO kioku.meeting_sessions (meeting_id, session_uid) VALUES ($1, 'test-session')",
    )
    .bind(meeting_id)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO kioku.transcriptions (meeting_id, start_time, end_time, text, speaker, language)
        VALUES ($1, 0, 1.5, 'Hello', 'A', 'en'), ($1, 1.5, 3, 'Halo', 'B', 'id')").bind(meeting_id).execute(&pool).await.unwrap();

    let telematics_uri =
        format!("/admin/analytics/meetings/{meeting_id}/telematics?include_transcriptions=yes");
    let (status, telematics) =
        request(&app, Method::GET, &telematics_uri, Some(ADMIN), Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{telematics}");
    assert_eq!(
        telematics["meeting"]["constructed_meeting_url"],
        "https://meet.google.com/abc-defg-hij"
    );
    assert_eq!(telematics["meeting"]["completion_reason"], "stopped");
    assert!(telematics["meeting"]["data"]
        .get("webhook_secret")
        .is_none());
    assert_eq!(telematics["sessions"][0]["session_uid"], "test-session");
    assert_eq!(
        telematics["transcription_stats"],
        json!({"total_transcriptions": 2, "total_duration": 3.0,
        "unique_speakers": 2, "languages_detected": ["en", "id"]})
    );
    assert_eq!(telematics["performance_metrics"]["total_duration"], 330.0);

    let detail_uri = format!("/admin/analytics/users/{user_id}/details?include_tokens=true");
    let (status, analytics) =
        request(&app, Method::GET, &detail_uri, Some(ADMIN), Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{analytics}");
    assert_eq!(analytics["meeting_stats"]["average_duration"], 330.0);
    assert_eq!(
        analytics["usage_patterns"]["most_used_platform"],
        "google_meet"
    );
    assert_eq!(analytics["api_tokens"][0]["token"], value);

    for uri in ["/admin/analytics/users", "/admin/analytics/meetings"] {
        let (status, rows) = request(&app, Method::GET, uri, Some(ANALYTICS), Value::Null).await;
        assert_eq!(status, StatusCode::OK, "{rows}");
        assert!(rows
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row.get("data").is_none()));
    }
    let (status, stats) = request(
        &app,
        Method::GET,
        "/admin/stats/meetings-users?limit=1",
        Some(ANALYTICS),
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{stats}");
    assert_eq!(stats["items"][0]["user"]["id"], user_id);

    let legacy = format!("vxa_browser_contract_{}", rand::random::<u64>());
    sqlx::query("INSERT INTO kioku.api_tokens (token, user_id) VALUES ($1, $2)")
        .bind(&legacy)
        .bind(user_id)
        .execute(&pool)
        .await
        .unwrap();
    migrate(&pool).await.unwrap();
    migrate(&pool).await.unwrap();
    let (_, backfilled) = request(
        &app,
        Method::POST,
        "/internal/validate",
        Some(INTERNAL),
        json!({"token": legacy}),
    )
    .await;
    assert_eq!(backfilled["scopes"], json!(["browser"]));

    sqlx::query("UPDATE kioku.api_tokens SET expires_at = '2000-01-01' WHERE token = $1")
        .bind(value)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        request(
            &app,
            Method::POST,
            "/internal/validate",
            Some(INTERNAL),
            json!({"token": value})
        )
        .await,
        (StatusCode::UNAUTHORIZED, json!({"detail": "Token expired"}))
    );
    assert_eq!(
        request(
            &app,
            Method::DELETE,
            "/user/workspace-git",
            user_header,
            Value::Null
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        request(
            &app,
            Method::DELETE,
            &format!("/admin/tokens/{token_id}"),
            Some(ADMIN),
            Value::Null
        )
        .await,
        (StatusCode::NO_CONTENT, Value::Null)
    );
    assert_eq!(
        request(
            &app,
            Method::POST,
            "/internal/validate",
            Some(INTERNAL),
            json!({"token": value})
        )
        .await,
        (StatusCode::UNAUTHORIZED, json!({"detail": "Invalid token"}))
    );
}
