use axum::{
    extract::{Request, State as ExtractState},
    http::{HeaderMap, StatusCode},
    middleware::Next,
    response::Response,
    Json,
};
use chrono::{NaiveDateTime, TimeDelta, Utc};
use rand::{distributions::Alphanumeric, rngs::OsRng, Rng};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::{FromRow, PgPool};
use subtle::ConstantTimeEq;

use crate::{
    error::{ApiError, Body, Params, Resource, Result},
    State,
};

const VALID_SCOPES: [&str; 3] = ["bot", "browser", "tx"];

#[derive(Clone, FromRow, Serialize)]
pub(crate) struct Token {
    id: i32,
    user_id: i32,
    token: String,
    scopes: Option<Vec<String>>,
    name: Option<String>,
    created_at: NaiveDateTime,
    last_used_at: Option<NaiveDateTime>,
    expires_at: Option<NaiveDateTime>,
}

pub(crate) async fn for_user(pool: &PgPool, user_id: i32) -> Result<Vec<Token>> {
    let tokens = sqlx::query_as(
        "SELECT id, user_id, token, scopes, name, created_at, last_used_at, expires_at
         FROM kioku.api_tokens WHERE user_id = $1 ORDER BY id",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?;
    Ok(tokens)
}

fn configured(secret: &Option<String>) -> Option<&str> {
    secret.as_deref().filter(|value| !value.is_empty())
}

fn header<'a>(headers: &'a HeaderMap, name: &'static str) -> Option<&'a [u8]> {
    headers
        .get(name)
        .map(|value| value.as_bytes())
        .filter(|value| !value.is_empty())
}

fn matches_secret(provided: &[u8], secret: &Option<String>) -> bool {
    configured(secret).is_some_and(|value| provided.ct_eq(value.as_bytes()).into())
}

pub(crate) async fn require_admin(
    ExtractState(state): ExtractState<State>,
    request: Request,
    next: Next,
) -> Result<Response> {
    if configured(&state.config.admin_token).is_none() {
        tracing::error!("Admin authentication is not configured");
        return Err(ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Admin authentication is not configured on the server.",
        ));
    }
    if !header(request.headers(), "x-admin-api-key")
        .is_some_and(|provided| matches_secret(provided, &state.config.admin_token))
    {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "Invalid or missing admin token.",
        ));
    }
    Ok(next.run(request).await)
}

pub(crate) async fn require_analytics(
    ExtractState(state): ExtractState<State>,
    request: Request,
    next: Next,
) -> Result<Response> {
    let provided = header(request.headers(), "x-admin-api-key")
        .ok_or_else(|| ApiError::new(StatusCode::FORBIDDEN, "Missing API key"))?;
    if !matches_secret(provided, &state.config.admin_token)
        && !matches_secret(provided, &state.config.analytics_token)
    {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "Invalid API key"));
    }
    Ok(next.run(request).await)
}

pub(crate) async fn require_internal(
    ExtractState(state): ExtractState<State>,
    request: Request,
    next: Next,
) -> Result<Response> {
    if configured(&state.config.internal_secret).is_some() {
        if !header(request.headers(), "x-internal-secret")
            .is_some_and(|provided| matches_secret(provided, &state.config.internal_secret))
        {
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                "Invalid internal secret",
            ));
        }
    } else if !state.config.dev_mode {
        return Err(ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "INTERNAL_API_SECRET not configured",
        ));
    }
    Ok(next.run(request).await)
}

#[derive(Clone, Copy)]
pub(crate) struct AuthenticatedUser(pub i32);

pub(crate) async fn require_user(
    ExtractState(state): ExtractState<State>,
    mut request: Request,
    next: Next,
) -> Result<Response> {
    let value = header(request.headers(), "x-api-key")
        .ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "Missing API Key"))?;
    let invalid = || ApiError::new(StatusCode::FORBIDDEN, "Invalid API Key");
    let value = std::str::from_utf8(value).map_err(|_| invalid())?;
    let (user_id, scopes): (i32, Option<Vec<String>>) = sqlx::query_as(
        "SELECT users.id, tokens.scopes FROM kioku.api_tokens AS tokens
         JOIN kioku.users AS users ON users.id = tokens.user_id
         WHERE tokens.token = $1 AND (tokens.expires_at IS NULL OR tokens.expires_at >= $2)",
    )
    .bind(value)
    .bind(Utc::now().naive_utc())
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(invalid)?;
    if !scopes
        .unwrap_or_default()
        .iter()
        .any(|scope| VALID_SCOPES.contains(&scope.as_str()))
    {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "Token scope not authorized for this endpoint",
        ));
    }
    request.extensions_mut().insert(AuthenticatedUser(user_id));
    Ok(next.run(request).await)
}

#[derive(Deserialize)]
pub(crate) struct NewToken {
    scope: Option<String>,
    scopes: Option<String>,
    name: Option<String>,
    expires_in: Option<i64>,
}

pub(crate) async fn create_token(
    ExtractState(state): ExtractState<State>,
    Resource(user_id): Resource<i32>,
    Params(request): Params<NewToken>,
) -> Result<(StatusCode, Json<Token>)> {
    let user_exists: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT FROM kioku.users WHERE id = $1)")
            .bind(user_id)
            .fetch_one(&state.pool)
            .await?;
    if !user_exists {
        return Err(ApiError::not_found("User not found"));
    }
    let scopes = match request.scopes {
        Some(value) => value
            .split(',')
            .map(str::trim)
            .filter(|scope| !scope.is_empty())
            .map(str::to_owned)
            .collect(),
        None => vec![request.scope.unwrap_or_else(|| "bot".to_owned())],
    };
    let invalid: Vec<&str> = scopes
        .iter()
        .map(String::as_str)
        .filter(|scope| !VALID_SCOPES.contains(scope))
        .collect();
    if !invalid.is_empty() {
        let names = invalid
            .iter()
            .map(|name| format!("'{name}'"))
            .collect::<Vec<_>>()
            .join(", ");
        return Err(ApiError::invalid(format!(
            "Invalid scope(s): [{names}]. Valid: ['bot', 'browser', 'tx']"
        )));
    }
    let first_scope = scopes
        .first()
        .ok_or_else(|| ApiError::invalid("At least one scope is required"))?;
    if request
        .name
        .as_ref()
        .is_some_and(|name| name.chars().count() > 255)
    {
        return Err(ApiError::invalid(
            "Token name must be at most 255 characters",
        ));
    }
    let now = Utc::now().naive_utc();
    let expires_at = request
        .expires_in
        .filter(|seconds| *seconds > 0)
        .map(|seconds| {
            TimeDelta::try_seconds(seconds)
                .and_then(|duration| now.checked_add_signed(duration))
                .ok_or_else(|| ApiError::invalid("Token expiration is out of range"))
        })
        .transpose()?;
    let random: String = OsRng
        .sample_iter(Alphanumeric)
        .take(40)
        .map(char::from)
        .collect();
    let value = format!("kioku_{first_scope}_{random}");
    let token = sqlx::query_as(
        "INSERT INTO kioku.api_tokens (token, user_id, scopes, name, created_at, expires_at)
         SELECT $1, id, $3, $4, $5, $6 FROM kioku.users WHERE id = $2
         RETURNING id, user_id, token, scopes, name, created_at, last_used_at, expires_at",
    )
    .bind(value)
    .bind(user_id)
    .bind(scopes)
    .bind(request.name)
    .bind(now)
    .bind(expires_at)
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(|| ApiError::not_found("User not found"))?;
    Ok((StatusCode::CREATED, Json(token)))
}

pub(crate) async fn delete_token(
    ExtractState(state): ExtractState<State>,
    Resource(token_id): Resource<i32>,
) -> Result<StatusCode> {
    let deleted = sqlx::query("DELETE FROM kioku.api_tokens WHERE id = $1")
        .bind(token_id)
        .execute(&state.pool)
        .await?;
    if deleted.rows_affected() == 0 {
        return Err(ApiError::not_found("Token not found"));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub(crate) struct ValidationRequest {
    token: Option<String>,
}

#[derive(FromRow)]
struct ValidationRow {
    token_id: i32,
    user_id: i32,
    scopes: Option<Vec<String>>,
    expires_at: Option<NaiveDateTime>,
    max_concurrent_bots: i32,
    email: String,
    data: Option<Value>,
}

pub(crate) async fn validate(
    ExtractState(state): ExtractState<State>,
    Body(request): Body<ValidationRequest>,
) -> Result<Json<Value>> {
    let value = request
        .token
        .filter(|value| !value.is_empty())
        .ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "Missing token"))?;
    let mut transaction = state.pool.begin().await?;
    let token: ValidationRow = sqlx::query_as(
        "SELECT t.id AS token_id, t.user_id, t.scopes, t.expires_at, u.max_concurrent_bots, u.email, u.data
         FROM kioku.api_tokens AS t JOIN kioku.users AS u ON u.id = t.user_id
         WHERE t.token = $1 FOR UPDATE OF t",
    )
    .bind(value)
    .fetch_optional(&mut *transaction)
    .await?
    .ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "Invalid token"))?;
    let now = Utc::now().naive_utc();
    if token.expires_at.is_some_and(|expiry| expiry < now) {
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "Token expired"));
    }
    sqlx::query("UPDATE kioku.api_tokens SET last_used_at = $2 WHERE id = $1")
        .bind(token.token_id)
        .bind(now)
        .execute(&mut *transaction)
        .await?;
    transaction.commit().await?;

    let scopes = token
        .scopes
        .filter(|scopes| !scopes.is_empty())
        .unwrap_or_else(|| vec!["legacy".to_owned()]);
    let mut response = json!({
        "user_id": token.user_id,
        "scopes": scopes,
        "max_concurrent": token.max_concurrent_bots,
        "email": token.email,
    });
    if let Some(data) = token.data {
        if let Some(url) = data.get("webhook_url").filter(|value| json_truthy(value)) {
            response["webhook_url"] = url.clone();
            for key in ["webhook_secret", "webhook_events"] {
                if let Some(value) = data.get(key).filter(|value| json_truthy(value)) {
                    response[key] = value.clone();
                }
            }
        }
    }
    Ok(Json(response))
}

fn json_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(value) => value.as_f64().is_some_and(|number| number != 0.0),
        Value::String(value) => !value.is_empty(),
        Value::Array(value) => !value.is_empty(),
        Value::Object(value) => !value.is_empty(),
    }
}
