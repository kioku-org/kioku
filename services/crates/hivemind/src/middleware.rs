use axum::http::StatusCode;
use axum::response::Json;
use serde::Serialize;
use uuid::Uuid;

use crate::repos::auth;
use crate::types::MembershipClaim;
use crate::AppState;

/// Request header a client sends to select which workspace it's
/// operating against, when the token holds more than one membership. Falls
/// back to the token's default `workspace_id` when absent.
pub const WORKSPACE_HEADER: &str = "x-workspace-id";

#[derive(Debug, Clone)]
pub struct AuthContext {
    pub user_id: Uuid,
    pub workspace_id: Uuid,
    pub role: String,
    /// Every workspace this user belongs to, per their token.
    pub memberships: Vec<MembershipClaim>,
}

#[derive(Debug, Serialize)]
pub struct ApiError {
    ok: bool,
    error: String,
}

#[axum::async_trait]
impl axum::extract::FromRequestParts<AppState> for AuthContext {
    type Rejection = (StatusCode, Json<ApiError>);

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let auth_header = parts
            .headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .ok_or((
                StatusCode::UNAUTHORIZED,
                Json(ApiError {
                    ok: false,
                    error: "Missing Authorization header".into(),
                }),
            ))?;

        let token = auth_header.strip_prefix("Bearer ").ok_or((
            StatusCode::UNAUTHORIZED,
            Json(ApiError {
                ok: false,
                error: "Invalid Authorization format".into(),
            }),
        ))?;

        let claims = auth::validate_token(&state.settings.jwt_secret, token).map_err(|_| {
            (
                StatusCode::UNAUTHORIZED,
                Json(ApiError {
                    ok: false,
                    error: "Invalid or expired token".into(),
                }),
            )
        })?;

        // `memberships` is empty for tokens issued before workspaces existed
        // (see #[serde(default)] on Claims::memberships) — treat those as a
        // single-membership token so nothing breaks for already-signed-in
        // clients.
        let memberships = if claims.memberships.is_empty() {
            vec![MembershipClaim {
                workspace_id: claims.workspace_id,
                role: claims.role.clone(),
            }]
        } else {
            claims.memberships.clone()
        };

        // Resolve which workspace this request operates against: the
        // X-Workspace-Id header if the client sent one (must be one of the
        // token's memberships), otherwise the token's default workspace.
        let workspace_id = match parts.headers.get(WORKSPACE_HEADER) {
            Some(header_value) => {
                let requested: Uuid = header_value
                    .to_str()
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .ok_or((
                        StatusCode::BAD_REQUEST,
                        Json(ApiError {
                            ok: false,
                            error: "Invalid X-Workspace-Id header".into(),
                        }),
                    ))?;
                let membership = memberships
                    .iter()
                    .find(|m| m.workspace_id == requested)
                    .ok_or((
                    StatusCode::FORBIDDEN,
                    Json(ApiError {
                        ok: false,
                        error:
                            "Not a member of that workspace — run `kioku ws` to see your workspaces"
                                .into(),
                    }),
                ))?;
                membership.workspace_id
            }
            None => claims.workspace_id,
        };

        // Token membership claims can outlive access or a role change.
        let role = sqlx::query_scalar::<_, String>(
            "SELECT m.role FROM workspace_members m
             JOIN auth_tokens t ON t.user_id = m.user_id
             WHERE m.workspace_id = $1 AND m.user_id = $2 AND t.token = $3 AND t.expires_at > $4",
        )
        .bind(workspace_id)
        .bind(claims.user_id)
        .bind(token)
        .bind(crate::util::now_ms())
        .fetch_optional(&state.db)
        .await
        .map_err(|e| {
            tracing::error!(error = %e, "Failed to validate workspace membership");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ApiError {
                    ok: false,
                    error: "Internal server error".into(),
                }),
            )
        })?
        .ok_or_else(|| {
            (
                StatusCode::UNAUTHORIZED,
                Json(ApiError {
                    ok: false,
                    error: "Token expired or membership revoked. Please re-authenticate.".into(),
                }),
            )
        })?;

        Ok(AuthContext {
            user_id: claims.user_id,
            workspace_id,
            role,
            memberships,
        })
    }
}
