mod analytics;
mod auth;
mod error;
mod users;
mod webhook;

use std::env;

use axum::{
    http::{HeaderValue, Request},
    middleware::{self, Next},
    response::Response,
    routing::{delete, get, post, put},
    Json, Router,
};
use serde_json::json;
use sqlx::PgPool;

#[derive(Clone)]
struct State {
    pool: PgPool,
    config: Config,
}

/// Credentials accepted by the Admin API and gateway validation endpoint.
#[derive(Clone, Default)]
pub struct Config {
    pub admin_token: Option<String>,
    pub analytics_token: Option<String>,
    pub internal_secret: Option<String>,
    pub dev_mode: bool,
}

impl Config {
    pub fn from_env() -> Self {
        Self {
            admin_token: setting("KIOKU_ADMIN_API_TOKEN", "ADMIN_API_TOKEN"),
            analytics_token: setting("KIOKU_ANALYTICS_API_TOKEN", "ANALYTICS_API_TOKEN"),
            internal_secret: setting("KIOKU_INTERNAL_API_SECRET", "INTERNAL_API_SECRET"),
            dev_mode: setting("KIOKU_DEV_MODE", "DEV_MODE")
                .is_some_and(|value| value.eq_ignore_ascii_case("true")),
        }
    }
}

fn setting(preferred: &str, legacy: &str) -> Option<String> {
    env::var(preferred)
        .ok()
        .filter(|value| !value.is_empty())
        .or_else(|| env::var(legacy).ok().filter(|value| !value.is_empty()))
}

/// Install the account and token schema and upgrade old token scopes in place.
pub async fn migrate(pool: &PgPool) -> anyhow::Result<()> {
    let mut transaction = pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('kioku.admin.migrations', 0))")
        .execute(&mut *transaction)
        .await?;
    sqlx::raw_sql(include_str!("../migrations/schema.sql"))
        .execute(&mut *transaction)
        .await?;
    transaction.commit().await?;
    Ok(())
}

/// Serve Admin API endpoints with credentials from the environment.
pub fn router(pool: PgPool) -> Router {
    router_with_config(pool, Config::from_env())
}

/// Serve Admin API endpoints with explicitly supplied credentials.
pub fn router_with_config(pool: PgPool, config: Config) -> Router {
    let state = State { pool, config };

    let admin = Router::new()
        .route("/admin/users", post(users::create))
        .route("/admin/users/email/:email", get(users::by_email))
        .route("/admin/users/:id", get(users::get).patch(users::update))
        .route("/admin/users/:id/tokens", post(auth::create_token))
        .route("/admin/tokens/:id", delete(auth::delete_token))
        .route(
            "/admin/analytics/meetings/:id/telematics",
            get(analytics::telematics),
        )
        .route(
            "/admin/analytics/users/:id/details",
            get(analytics::user_details),
        )
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            auth::require_admin,
        ));

    let analytics = Router::new()
        .route("/admin/users", get(users::list))
        .route(
            "/admin/stats/meetings-users",
            get(analytics::meetings_with_users),
        )
        .route("/admin/analytics/users", get(analytics::users))
        .route("/admin/analytics/meetings", get(analytics::meetings))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            auth::require_analytics,
        ));

    let internal = Router::new()
        .route("/internal/validate", post(auth::validate))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            auth::require_internal,
        ));

    let user = Router::new()
        .route("/user/webhook", put(users::set_webhook))
        .route(
            "/user/workspace-git",
            put(users::set_workspace).delete(users::delete_workspace),
        )
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            auth::require_user,
        ));

    Router::new()
        .route(
            "/",
            get(|| async { Json(json!({ "message": "Kioku Admin API" })) }),
        )
        .merge(admin)
        .merge(analytics)
        .merge(internal)
        .merge(user)
        .layer(middleware::from_fn(security_headers))
        .with_state(state)
}

async fn security_headers(request: Request<axum::body::Body>, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        "x-xss-protection",
        HeaderValue::from_static("1; mode=block"),
    );
    headers.insert(
        "referrer-policy",
        HeaderValue::from_static("strict-origin-when-cross-origin"),
    );
    headers.insert("x-frame-options", HeaderValue::from_static("DENY"));
    response
}
