use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Json;
use uuid::Uuid;

use crate::errors::AppError;
use crate::middleware::AuthContext;
use crate::repos::auth::AuthRepo;
use crate::repos::workspace_api_key::{WorkspaceApiKeyRecord, WorkspaceApiKeyRepo};
use crate::types::{AuthSession, WorkspaceApiKeyCreate, WorkspaceApiKeyOut};
use crate::AppState;

fn extract_api_key(headers: &HeaderMap) -> Result<&str, AppError> {
    headers
        .get("X-API-Key")
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| AppError::Unauthorized("Missing X-API-Key header".into()))
}

/// Keys are minted as `kioku_<hex>`. Older `cmp_<hex>` keys (pre-rename) keep
/// working — same bcrypt-hash lookup, just a shorter prefix.
fn key_lookup_prefix(raw_key: &str) -> Result<&str, AppError> {
    if !raw_key.is_ascii() {
        return Err(AppError::Unauthorized("Invalid API key format".into()));
    }
    if raw_key.starts_with("kioku_") {
        Ok(&raw_key[..raw_key.len().min(14)])
    } else if raw_key.starts_with("cmp_") {
        Ok(&raw_key[..raw_key.len().min(12)])
    } else {
        Err(AppError::Unauthorized("Invalid API key format".into()))
    }
}

pub async fn exchange_api_key(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<AuthSession>, AppError> {
    let raw_key = extract_api_key(&headers)?;
    let key_record = verify_api_key(&state, raw_key).await?;
    let key_repo = WorkspaceApiKeyRepo::new(state.db.clone());
    let now = crate::util::now_ms();
    let _ = key_repo.update_last_used(key_record.id, now).await;

    let auth_repo = AuthRepo::new(state.db.clone());
    let ctx = auth_repo
        .find_user_context(key_record.user_id, key_record.workspace_id)
        .await?
        .ok_or_else(|| AppError::Unauthorized("User not found".into()))?;

    let memberships = [crate::repos::auth::MembershipRecord {
        workspace_id: key_record.workspace_id,
        role: ctx.role.clone(),
    }];
    let token = crate::repos::auth::create_token(
        &state.settings.jwt_secret,
        key_record.user_id,
        key_record.workspace_id,
        &ctx.role,
        &memberships,
        state.settings.jwt_ttl_seconds,
    )?;

    let expires_at = now + (state.settings.jwt_ttl_seconds * 1000);
    auth_repo
        .create_auth_token(
            &token,
            key_record.user_id,
            key_record.workspace_id,
            now,
            expires_at,
        )
        .await?;

    Ok(Json(AuthSession::new(
        key_record.user_id,
        ctx.email,
        ctx.name,
        key_record.workspace_id,
        ctx.workspace_name,
        ctx.workspace_slug,
        ctx.role,
        token,
    )))
}

pub async fn create_api_key(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(req): Json<WorkspaceApiKeyCreate>,
) -> Result<Json<serde_json::Value>, AppError> {
    if auth.role != "admin" {
        return Err(AppError::Forbidden(
            "Only admins can create API keys".into(),
        ));
    }

    let raw_key = format!("kioku_{}", Uuid::new_v4().simple());
    let key_prefix = &raw_key[..14];
    let key_hash =
        bcrypt::hash(&raw_key, bcrypt::DEFAULT_COST).map_err(|e| AppError::Internal(e.into()))?;

    let id = Uuid::new_v4();
    let now = crate::util::now_ms();

    let repo = WorkspaceApiKeyRepo::new(state.db.clone());
    repo.create(
        id,
        auth.workspace_id,
        auth.user_id,
        &req.name,
        key_prefix,
        &key_hash,
        now,
    )
    .await?;

    Ok(Json(serde_json::json!({
        "id": id,
        "name": req.name,
        "key": raw_key,
        "key_prefix": key_prefix,
        "created_at": now,
    })))
}

pub async fn list_api_keys(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<Vec<WorkspaceApiKeyOut>>, AppError> {
    let repo = WorkspaceApiKeyRepo::new(state.db.clone());
    let keys = repo.list_by_workspace(auth.workspace_id).await?;

    let out: Vec<WorkspaceApiKeyOut> = keys
        .into_iter()
        .map(|k| WorkspaceApiKeyOut {
            id: k.id,
            user_id: k.user_id,
            name: k.name,
            key_prefix: k.key_prefix,
            created_at: k.created_at,
            last_used_at: k.last_used_at,
        })
        .collect();

    Ok(Json(out))
}

pub async fn delete_api_key(
    State(state): State<AppState>,
    auth: AuthContext,
    axum::extract::Path(key_id): axum::extract::Path<Uuid>,
) -> Result<Json<()>, AppError> {
    if auth.role != "admin" {
        return Err(AppError::Forbidden(
            "Only admins can delete API keys".into(),
        ));
    }

    let repo = WorkspaceApiKeyRepo::new(state.db.clone());
    repo.delete(key_id, auth.workspace_id).await?;
    Ok(Json(()))
}

pub(super) async fn verify_api_key(
    state: &AppState,
    raw_key: &str,
) -> Result<WorkspaceApiKeyRecord, AppError> {
    let prefix = key_lookup_prefix(raw_key)?;
    let record = WorkspaceApiKeyRepo::new(state.db.clone())
        .find_by_key_prefix(prefix)
        .await?
        .ok_or_else(|| AppError::Unauthorized("Invalid API key".into()))?;
    let raw = raw_key.to_owned();
    let hash = record.key_hash.clone();
    let valid = tokio::task::spawn_blocking(move || bcrypt::verify(raw, &hash))
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .map_err(|e| AppError::Internal(e.into()))?;
    if !valid {
        return Err(AppError::Unauthorized("Invalid API key".into()));
    }
    Ok(record)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_lookup_prefix_accepts_new_kioku_format() {
        let raw = "kioku_1234567890abcdef";
        assert_eq!(key_lookup_prefix(raw).unwrap(), "kioku_12345678");
    }

    #[test]
    fn key_lookup_prefix_accepts_legacy_cmp_format() {
        let raw = "cmp_1234567890abcdef";
        assert_eq!(key_lookup_prefix(raw).unwrap(), "cmp_12345678");
    }

    #[test]
    fn key_lookup_prefix_rejects_unknown_format() {
        assert!(key_lookup_prefix("sk_1234567890abcdef").is_err());
    }

    #[test]
    fn key_lookup_prefix_handles_short_keys_without_panicking() {
        assert_eq!(key_lookup_prefix("kioku_ab").unwrap(), "kioku_ab");
        assert_eq!(key_lookup_prefix("cmp_ab").unwrap(), "cmp_ab");
    }
}
