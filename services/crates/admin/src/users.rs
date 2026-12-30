use axum::{extract::State as ExtractState, http::StatusCode, Extension, Json};
use chrono::{NaiveDateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Map, Value};
use sqlx::{FromRow, PgPool, Postgres, Transaction};

use crate::{
    auth::{self, AuthenticatedUser, Token},
    error::{ApiError, Body, Params, Resource, Result},
    webhook, State,
};

#[derive(Deserialize, FromRow, Serialize)]
pub(crate) struct UserSummary {
    id: i32,
    email: String,
    name: Option<String>,
    image_url: Option<String>,
    #[sqlx(default)]
    created_at: Option<NaiveDateTime>,
    max_concurrent_bots: i32,
}

#[derive(Deserialize, FromRow, Serialize)]
pub(crate) struct User {
    #[sqlx(flatten)]
    #[serde(flatten)]
    pub(crate) summary: UserSummary,
    tier: String,
    data: Option<Value>,
}

impl User {
    pub(crate) fn public(mut self) -> Self {
        self.summary.ensure_created_at();
        if let Some(Value::Object(data)) = &mut self.data {
            data.remove("webhook_secret");
        }
        self
    }
}

impl UserSummary {
    pub(crate) fn ensure_created_at(&mut self) {
        self.created_at
            .get_or_insert_with(|| Utc::now().naive_utc());
    }
}

#[derive(Serialize)]
pub(crate) struct UserDetail {
    #[serde(flatten)]
    user: User,
    pub(crate) api_tokens: Vec<Token>,
}

pub(crate) async fn detail(pool: &PgPool, id: i32) -> Result<UserDetail> {
    let user: User = sqlx::query_as("SELECT * FROM kioku.users WHERE id = $1")
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| ApiError::not_found("User not found"))?;
    let api_tokens = auth::for_user(pool, id).await?;
    Ok(UserDetail {
        user: user.public(),
        api_tokens,
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum UserTier {
    Free,
    Pro,
    Team,
}

impl UserTier {
    fn as_str(&self) -> &'static str {
        match self {
            Self::Free => "free",
            Self::Pro => "pro",
            Self::Team => "team",
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct NewUser {
    email: String,
    name: Option<String>,
    image_url: Option<String>,
    max_concurrent_bots: Option<i32>,
    tier: Option<UserTier>,
    #[serde(rename = "data")]
    _data: Option<Map<String, Value>>,
}

fn email_address(value: &str) -> Result<String> {
    let value = value.trim();
    let Some((local, domain)) = value.rsplit_once('@') else {
        return Err(ApiError::invalid("Invalid email address"));
    };
    if value.len() > 254
        || local.is_empty()
        || local.len() > 64
        || value
            .chars()
            .any(|character| character.is_whitespace() || character.is_control())
        || local.contains(['@', '<', '>', '(', ')', ',', ';', ':', '"', '[', ']', '\\'])
        || local.starts_with('.')
        || local.ends_with('.')
        || local.contains("..")
    {
        return Err(ApiError::invalid("Invalid email address"));
    }
    let domain = url::Host::parse(domain)
        .ok()
        .and_then(|host| match host {
            url::Host::Domain(domain) => Some(domain),
            _ => None,
        })
        .filter(|domain| {
            domain.contains('.')
                && domain.split('.').all(|label| {
                    !label.is_empty()
                        && label.len() <= 63
                        && !label.starts_with('-')
                        && !label.ends_with('-')
                        && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                })
        })
        .ok_or_else(|| ApiError::invalid("Invalid email address"))?;
    Ok(format!("{local}@{domain}"))
}

fn check_name(name: Option<&str>) -> Result<()> {
    if name.is_some_and(|value| value.chars().count() > 100) {
        return Err(ApiError::invalid(
            "User name must be at most 100 characters",
        ));
    }
    Ok(())
}

pub(crate) async fn create(
    ExtractState(state): ExtractState<State>,
    Body(input): Body<NewUser>,
) -> Result<(StatusCode, Json<User>)> {
    let email = email_address(&input.email)?;
    check_name(input.name.as_deref())?;
    let mut transaction = state.pool.begin().await?;
    let inserted: Option<User> = sqlx::query_as(
        "INSERT INTO kioku.users (email, name, image_url, max_concurrent_bots, tier)
         VALUES ($1, $2, $3, $4, $5) ON CONFLICT (email) DO NOTHING RETURNING *",
    )
    .bind(&email)
    .bind(input.name)
    .bind(input.image_url)
    .bind(
        input
            .max_concurrent_bots
            .filter(|value| *value != 0)
            .unwrap_or(1),
    )
    .bind(input.tier.as_ref().map_or("free", UserTier::as_str))
    .fetch_optional(&mut *transaction)
    .await?;
    let response = match inserted {
        Some(user) => (StatusCode::CREATED, user),
        None => {
            let existing = sqlx::query_as("SELECT * FROM kioku.users WHERE email = $1")
                .bind(email)
                .fetch_one(&mut *transaction)
                .await?;
            (StatusCode::OK, existing)
        }
    };
    transaction.commit().await?;
    Ok((response.0, Json(response.1.public())))
}

pub(crate) async fn get(
    ExtractState(state): ExtractState<State>,
    Resource(id): Resource<i32>,
) -> Result<Json<UserDetail>> {
    Ok(Json(detail(&state.pool, id).await?))
}

pub(crate) async fn by_email(
    ExtractState(state): ExtractState<State>,
    Resource(email): Resource<String>,
) -> Result<Json<User>> {
    let user: User = sqlx::query_as("SELECT * FROM kioku.users WHERE email = $1")
        .bind(email)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| ApiError::not_found("User not found"))?;
    Ok(Json(user.public()))
}

#[derive(Default, Deserialize)]
pub(crate) struct Page {
    skip: Option<i64>,
    limit: Option<i64>,
}

impl Page {
    pub(crate) fn bounds(self, default_limit: i64) -> Result<(i64, i64)> {
        let skip = self.skip.unwrap_or(0);
        let limit = self.limit.unwrap_or(default_limit);
        if skip < 0 || limit < 0 {
            return Err(ApiError::invalid("skip and limit must be non-negative"));
        }
        Ok((skip, limit))
    }
}

pub(crate) async fn list(
    ExtractState(state): ExtractState<State>,
    Params(page): Params<Page>,
) -> Result<Json<Vec<User>>> {
    let (skip, limit) = page.bounds(100)?;
    let users: Vec<User> =
        sqlx::query_as("SELECT * FROM kioku.users ORDER BY id OFFSET $1 LIMIT $2")
            .bind(skip)
            .bind(limit)
            .fetch_all(&state.pool)
            .await?;
    Ok(Json(users.into_iter().map(User::public).collect()))
}

fn nullable<'de, D, T>(deserializer: D) -> std::result::Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::deserialize(deserializer).map(Some)
}

#[derive(Deserialize)]
pub(crate) struct UserPatch {
    #[serde(default, deserialize_with = "nullable")]
    email: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    name: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    image_url: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    max_concurrent_bots: Option<Option<i32>>,
    #[serde(default, deserialize_with = "nullable")]
    tier: Option<Option<UserTier>>,
    data: Option<Map<String, Value>>,
}

async fn locked_user(transaction: &mut Transaction<'_, Postgres>, id: i32) -> Result<User> {
    sqlx::query_as("SELECT * FROM kioku.users WHERE id = $1 FOR UPDATE")
        .bind(id)
        .fetch_optional(&mut **transaction)
        .await?
        .ok_or_else(|| ApiError::not_found("User not found"))
}

pub(crate) async fn update(
    ExtractState(state): ExtractState<State>,
    Resource(id): Resource<i32>,
    Body(input): Body<UserPatch>,
) -> Result<Json<User>> {
    let mut transaction = state.pool.begin().await?;
    let mut user = locked_user(&mut transaction, id).await?;
    if let Some(email) = input.email {
        let email = email.as_deref().map(email_address).transpose()?;
        if email.as_deref() != Some(user.summary.email.as_str()) {
            return Err(ApiError::bad_request(
                "Cannot change user email via this endpoint.",
            ));
        }
    }
    if let Some(name) = input.name {
        check_name(name.as_deref())?;
        user.summary.name = name;
    }
    if let Some(image_url) = input.image_url {
        user.summary.image_url = image_url;
    }
    if let Some(max_concurrent_bots) = input.max_concurrent_bots {
        user.summary.max_concurrent_bots = max_concurrent_bots.ok_or_else(|| {
            ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Failed to update user.")
        })?;
    }
    if let Some(tier) = input.tier {
        user.tier = tier
            .as_ref()
            .map(UserTier::as_str)
            .map(str::to_owned)
            .ok_or_else(|| {
                ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Failed to update user.")
            })?;
    }
    if let Some(patch) = input.data {
        let mut data = take_data(&mut user);
        data.extend(patch);
        user.data = Some(Value::Object(data));
    }
    user.summary.ensure_created_at();
    sqlx::query(
        "UPDATE kioku.users SET name = $2, image_url = $3, max_concurrent_bots = $4,
         tier = $5, data = $6, created_at = $7 WHERE id = $1",
    )
    .bind(id)
    .bind(&user.summary.name)
    .bind(&user.summary.image_url)
    .bind(user.summary.max_concurrent_bots)
    .bind(&user.tier)
    .bind(&user.data)
    .bind(user.summary.created_at)
    .execute(&mut *transaction)
    .await
    .map_err(|error| {
        let _ = ApiError::from(error);
        ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Failed to update user.")
    })?;
    transaction.commit().await?;
    Ok(Json(user.public()))
}

fn take_data(user: &mut User) -> Map<String, Value> {
    match user.data.take() {
        Some(Value::Object(data)) => data,
        _ => Map::new(),
    }
}

async fn update_settings(
    pool: &PgPool,
    id: i32,
    update: impl FnOnce(&mut Map<String, Value>),
) -> Result<Json<User>> {
    let mut transaction = pool.begin().await?;
    let mut user = locked_user(&mut transaction, id).await?;
    let mut data = take_data(&mut user);
    update(&mut data);
    user.data = Some(Value::Object(data));
    user.summary.ensure_created_at();
    sqlx::query("UPDATE kioku.users SET data = $2, created_at = $3 WHERE id = $1")
        .bind(id)
        .bind(&user.data)
        .bind(user.summary.created_at)
        .execute(&mut *transaction)
        .await?;
    transaction.commit().await?;
    Ok(Json(user.public()))
}

#[derive(Deserialize)]
pub(crate) struct WebhookUpdate {
    webhook_url: String,
    #[serde(default, deserialize_with = "nullable")]
    webhook_secret: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    webhook_events: Option<Option<Map<String, Value>>>,
}

pub(crate) async fn set_webhook(
    ExtractState(state): ExtractState<State>,
    Extension(AuthenticatedUser(id)): Extension<AuthenticatedUser>,
    Body(input): Body<WebhookUpdate>,
) -> Result<Json<User>> {
    if input
        .webhook_secret
        .as_ref()
        .and_then(Option::as_ref)
        .is_some_and(|value| value.chars().count() > 512)
    {
        return Err(ApiError::invalid(
            "Webhook secret must be at most 512 characters",
        ));
    }
    let webhook_events: Option<Option<Value>> = input
        .webhook_events
        .map(|events| -> Result<Option<Value>> {
            events
                .map(|mut events| -> Result<Value> {
                    for value in events.values_mut() {
                        let enabled = parse_flag_value(value).ok_or_else(|| {
                            ApiError::invalid("Webhook events must contain boolean values")
                        })?;
                        *value = Value::Bool(enabled);
                    }
                    Ok(Value::Object(events))
                })
                .transpose()
        })
        .transpose()?;
    let url = webhook::validate_url(&input.webhook_url).await?;
    update_settings(&state.pool, id, move |data| {
        data.insert("webhook_url".to_owned(), Value::String(url));
        if let Some(secret) = input.webhook_secret {
            let secret = secret
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty());
            replace_value(
                data,
                "webhook_secret",
                secret.map(|value| Value::String(value.to_owned())),
            );
        }
        if let Some(events) = webhook_events {
            replace_value(data, "webhook_events", events);
        }
    })
    .await
}

#[derive(Deserialize)]
pub(crate) struct WorkspaceUpdate {
    repo: Option<String>,
    token: Option<String>,
    branch: Option<String>,
}

pub(crate) async fn set_workspace(
    ExtractState(state): ExtractState<State>,
    Extension(AuthenticatedUser(id)): Extension<AuthenticatedUser>,
    Body(input): Body<WorkspaceUpdate>,
) -> Result<Json<User>> {
    let workspace = input.repo.filter(|repo| !repo.is_empty()).map(|repo| json!({
        "repo": repo,
        "token": input.token.unwrap_or_default(),
        "branch": input.branch.filter(|branch| !branch.is_empty()).unwrap_or_else(|| "main".to_owned()),
    }));
    update_settings(&state.pool, id, move |data| {
        replace_value(data, "workspace_git", workspace)
    })
    .await
}

pub(crate) async fn delete_workspace(
    ExtractState(state): ExtractState<State>,
    Extension(AuthenticatedUser(id)): Extension<AuthenticatedUser>,
) -> Result<Json<User>> {
    update_settings(&state.pool, id, |data| {
        replace_value(data, "workspace_git", None)
    })
    .await
}

fn replace_value(data: &mut Map<String, Value>, key: &str, value: Option<Value>) {
    if let Some(value) = value {
        data.insert(key.to_owned(), value);
    } else {
        data.remove(key);
    }
}

pub(crate) fn parse_flag(value: &str) -> Option<bool> {
    match value.to_ascii_lowercase().as_str() {
        "1" | "true" | "on" | "yes" | "y" | "t" => Some(true),
        "0" | "false" | "off" | "no" | "n" | "f" => Some(false),
        _ => None,
    }
}

fn parse_flag_value(value: &Value) -> Option<bool> {
    value
        .as_bool()
        .or_else(|| value.as_str().and_then(parse_flag))
        .or_else(|| match value.as_f64() {
            Some(0.0) => Some(false),
            Some(1.0) => Some(true),
            _ => None,
        })
}
