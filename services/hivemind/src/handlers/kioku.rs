use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Json;

use crate::errors::AppError;
use crate::middleware::AuthContext;
use crate::repos::auth::AuthRepo;
use crate::AppState;

/// Exchange a current Kioku session or workspace API key for its
/// per-user credential on the meeting gateway.
pub async fn get_kioku_token(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, AppError> {
    let token = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .ok_or_else(|| AppError::Unauthorized("Missing Authorization header".into()))?;

    let (workspace_id, user_id) = if token.starts_with("kioku_") || token.starts_with("cmp_") {
        let key = super::workspace_api_key::verify_api_key(&state, token).await?;
        (key.workspace_id, key.user_id)
    } else {
        sqlx::query_as(
            "SELECT workspace_id, user_id FROM auth_tokens WHERE token = $1 AND expires_at > $2",
        )
        .bind(token)
        .bind(crate::util::now_ms())
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::Unauthorized("Invalid or expired token".into()))?
    };
    if AuthRepo::new(state.db.clone())
        .find_user_context(user_id, workspace_id)
        .await?
        .is_none()
    {
        return Err(AppError::Unauthorized("Membership revoked".into()));
    }

    let auth = AuthContext {
        user_id,
        workspace_id,
        role: "member".into(),
        memberships: Vec::new(),
    };
    let kioku_api_key = resolve_kioku_api_key(&state, &auth).await?;
    Ok(Json(
        serde_json::json!({ "kioku_api_key": kioku_api_key, "kioku_api_key": kioku_api_key }),
    ))
}

/// A missing link must fail closed. Never substitute the service admin credential.
async fn resolve_kioku_api_key(state: &AppState, auth: &AuthContext) -> Result<String, AppError> {
    let repo = AuthRepo::new(state.db.clone());
    if let Some(token) = repo.find_kioku_link(auth.user_id).await? {
        return Ok(token);
    }
    if state.settings.kioku_admin_token.is_empty() {
        return Err(AppError::Internal(anyhow::anyhow!(
            "gateway credential provisioning is disabled"
        )));
    }
    provision_kioku_token(state, &repo, auth).await
}

async fn provision_kioku_token(
    state: &AppState,
    repo: &AuthRepo,
    auth: &AuthContext,
) -> Result<String, AppError> {
    let ctx = repo
        .find_user_context(auth.user_id, auth.workspace_id)
        .await?
        .ok_or_else(|| {
            AppError::Internal(anyhow::anyhow!(
                "user context not found for token provisioning"
            ))
        })?;

    let client = reqwest::Client::new();

    let user_resp = client
        .post(format!(
            "{}/admin/users",
            state.settings.kioku_admin_api_url
        ))
        .header("X-Admin-API-Key", &state.settings.kioku_admin_token)
        .json(&serde_json::json!({ "email": ctx.email, "name": ctx.name }))
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| AppError::Internal(e.without_url().into()))?;

    let user_json: serde_json::Value = user_resp
        .json()
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let kioku_user_id = user_json
        .get("id")
        .and_then(|v| v.as_i64())
        .ok_or_else(|| AppError::Internal(anyhow::anyhow!("Kioku user response missing id")))?
        as i32;

    let token_resp = client
        .post(format!(
            "{}/admin/users/{}/tokens",
            state.settings.kioku_admin_api_url, kioku_user_id
        ))
        .header("X-Admin-API-Key", &state.settings.kioku_admin_token)
        // bot: manage bots (/bots); tx: read transcripts + meetings
        // (/transcripts, /meetings) — the CLI's --follow and transcript
        // fetches go through this key, so it needs both.
        .query(&[("scopes", "bot,tx"), ("name", "hivemind-cli")])
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| AppError::Internal(e.without_url().into()))?;

    let token_json: serde_json::Value = token_resp
        .json()
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let kioku_token_id = token_json
        .get("id")
        .and_then(|v| v.as_i64())
        .ok_or_else(|| AppError::Internal(anyhow::anyhow!("Kioku token response missing id")))?
        as i32;
    let kioku_token = token_json
        .get("token")
        .and_then(|v| v.as_str())
        .ok_or_else(|| AppError::Internal(anyhow::anyhow!("Kioku token response missing token")))?
        .to_string();

    repo.set_kioku_link(auth.user_id, kioku_user_id, kioku_token_id, &kioku_token)
        .await?;

    Ok(kioku_token)
}

pub async fn request_bot(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(mut body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, AppError> {
    if body.get("bot_name").is_none() {
        let workspace_name =
            sqlx::query_scalar::<_, String>("SELECT name FROM hivemind.workspaces WHERE id = $1")
                .bind(auth.workspace_id)
                .fetch_one(&state.db)
                .await
                .unwrap_or_else(|_| "Kioku".to_string());
        body["bot_name"] = serde_json::Value::String(format!("{}'s assistant", workspace_name));
    }

    let api_key = resolve_kioku_api_key(&state, &auth).await?;
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("{}/bots", state.settings.kioku_gateway_url))
        .header("X-API-Key", &api_key)
        .json(&body)
        .send()
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let status = resp.status();
    let json = resp
        .json::<serde_json::Value>()
        .await
        .map_err(|_| AppError::Internal(anyhow::anyhow!("Kioku request failed: {}", status)))?;

    Ok(Json(json))
}

pub async fn get_meetings(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<serde_json::Value>, AppError> {
    let api_key = resolve_kioku_api_key(&state, &auth).await?;
    let client = reqwest::Client::new();
    let resp = client
        .get(format!("{}/meetings", state.settings.kioku_gateway_url))
        .header("X-API-Key", &api_key)
        .send()
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let json = resp
        .json::<serde_json::Value>()
        .await
        .map_err(|_| AppError::Internal(anyhow::anyhow!("Failed to parse Kioku response")))?;

    Ok(Json(json))
}

pub async fn get_bots_status(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<serde_json::Value>, AppError> {
    let api_key = resolve_kioku_api_key(&state, &auth).await?;
    let client = reqwest::Client::new();
    let resp = client
        .get(format!("{}/bots/status", state.settings.kioku_gateway_url))
        .header("X-API-Key", &api_key)
        .send()
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let json = resp
        .json::<serde_json::Value>()
        .await
        .map_err(|_| AppError::Internal(anyhow::anyhow!("Failed to parse Kioku response")))?;

    Ok(Json(json))
}

pub async fn stop_bot(
    State(state): State<AppState>,
    auth: AuthContext,
    axum::extract::Path((platform, native_meeting_id)): axum::extract::Path<(String, String)>,
) -> Result<Json<serde_json::Value>, AppError> {
    let api_key = resolve_kioku_api_key(&state, &auth).await?;
    let client = reqwest::Client::new();
    let resp = client
        .delete(format!(
            "{}/bots/{}/{}",
            state.settings.kioku_gateway_url, platform, native_meeting_id
        ))
        .header("X-API-Key", &api_key)
        .send()
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let status = resp.status();
    let json = resp
        .json::<serde_json::Value>()
        .await
        .unwrap_or_else(|_| serde_json::json!({ "status": status.as_u16() }));

    Ok(Json(json))
}
