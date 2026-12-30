use axum::{extract::State as ExtractState, Json};
use chrono::{DateTime, NaiveDateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::{types::Json as SqlJson, FromRow};

use crate::{
    error::{ApiError, Params, Resource, Result},
    users::{self, Page, User, UserSummary},
    State,
};

pub(crate) async fn users(
    ExtractState(state): ExtractState<State>,
    Params(page): Params<Page>,
) -> Result<Json<Vec<UserSummary>>> {
    let (skip, limit) = page.bounds(1000)?;
    let mut rows: Vec<UserSummary> = sqlx::query_as(
        "SELECT id, email, name, image_url, created_at, max_concurrent_bots
         FROM kioku.users ORDER BY id OFFSET $1 LIMIT $2",
    )
    .bind(skip)
    .bind(limit)
    .fetch_all(&state.pool)
    .await?;
    for row in &mut rows {
        row.ensure_created_at();
    }
    Ok(Json(rows))
}

#[derive(FromRow, Serialize)]
pub(crate) struct MeetingSummary {
    id: i32,
    user_id: i32,
    platform: String,
    #[sqlx(rename = "platform_specific_id")]
    native_meeting_id: Option<String>,
    status: String,
    start_time: Option<NaiveDateTime>,
    end_time: Option<NaiveDateTime>,
    created_at: NaiveDateTime,
    updated_at: NaiveDateTime,
}

impl MeetingSummary {
    fn normalize(&mut self) {
        if !matches!(
            self.status.as_str(),
            "requested"
                | "joining"
                | "awaiting_admission"
                | "active"
                | "needs_human_help"
                | "stopping"
                | "completed"
                | "failed"
        ) {
            self.status = "completed".to_owned();
        }
    }
}

pub(crate) async fn meetings(
    ExtractState(state): ExtractState<State>,
    Params(page): Params<Page>,
) -> Result<Json<Vec<MeetingSummary>>> {
    let (skip, limit) = page.bounds(1000)?;
    let mut rows: Vec<MeetingSummary> = sqlx::query_as(
        "SELECT id, user_id, platform, platform_specific_id, status, start_time, end_time, created_at, updated_at
         FROM kioku.meetings ORDER BY id OFFSET $1 LIMIT $2",
    )
    .bind(skip)
    .bind(limit)
    .fetch_all(&state.pool)
    .await?;
    for row in &mut rows {
        row.normalize();
    }
    Ok(Json(rows))
}

#[derive(FromRow)]
struct Meeting {
    #[sqlx(flatten)]
    summary: MeetingSummary,
    bot_container_id: Option<String>,
    data: Option<Value>,
}

#[derive(Serialize)]
struct MeetingResponse {
    #[serde(flatten)]
    summary: MeetingSummary,
    constructed_meeting_url: Option<String>,
    bot_container_id: Option<String>,
    completion_reason: Option<String>,
    failure_stage: Option<String>,
    data: Option<Value>,
}

const COMPLETION_REASONS: &[&str] = &[
    "stopped",
    "validation_error",
    "awaiting_admission_timeout",
    "awaiting_admission_rejected",
    "left_alone",
    "evicted",
    "max_bot_time_exceeded",
    "stopped_before_admission",
    "stopped_with_no_audio",
    "join_failure",
];
const FAILURE_STAGES: &[&str] = &["requested", "joining", "awaiting_admission", "active"];

impl Meeting {
    fn response(mut self) -> MeetingResponse {
        self.summary.normalize();
        let data = self.data.as_mut().and_then(Value::as_object_mut);
        let (completion_reason, failure_stage, passcode) = match data {
            Some(data) => {
                data.remove("webhook_secret");
                let completion_reason = data
                    .get("completion_reason")
                    .and_then(Value::as_str)
                    .filter(|reason| COMPLETION_REASONS.contains(reason))
                    .map(str::to_owned);
                let failure_stage = data
                    .get("failure_stage")
                    .and_then(Value::as_str)
                    .filter(|stage| FAILURE_STAGES.contains(stage))
                    .map(str::to_owned);
                if self.summary.status == "failed"
                    && failure_stage.is_none()
                    && data
                        .get("failure_stage")
                        .and_then(Value::as_str)
                        .is_some_and(|value| !value.is_empty())
                {
                    data.insert("failure_stage".to_owned(), Value::Null);
                }
                let passcode = data
                    .get("passcode")
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty());
                (completion_reason, failure_stage, passcode)
            }
            None => (None, None, None),
        };
        let constructed_meeting_url = self
            .summary
            .native_meeting_id
            .as_deref()
            .and_then(|id| meeting_url(&self.summary.platform, id, passcode));
        MeetingResponse {
            summary: self.summary,
            constructed_meeting_url,
            bot_container_id: self.bot_container_id,
            completion_reason,
            failure_stage,
            data: self.data,
        }
    }
}

fn meeting_url(platform: &str, id: &str, passcode: Option<&str>) -> Option<String> {
    let digits = id.bytes().all(|c| c.is_ascii_digit());
    match platform {
        "google_meet"
            if (5..=40).contains(&id.len())
                && !id.starts_with('-')
                && !id.ends_with('-')
                && id
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-') =>
        {
            Some(format!("https://meet.google.com/{id}"))
        }
        "zoom" if digits && (9..=11).contains(&id.len()) => {
            let mut url = format!("https://zoom.us/j/{id}");
            if let Some(passcode) = passcode {
                url.push_str("?pwd=");
                url.push_str(passcode);
            }
            Some(url)
        }
        "teams" if digits && (10..=15).contains(&id.len()) => {
            let mut url = format!("https://teams.live.com/meet/{id}");
            if let Some(passcode) = passcode {
                url.push_str("?p=");
                url.push_str(passcode);
            }
            Some(url)
        }
        "browser_session" if !id.is_empty() => Some(format!("browser_session://{id}")),
        _ => None,
    }
}

#[derive(FromRow)]
struct MeetingUser {
    #[sqlx(flatten)]
    meeting: Meeting,
    user: SqlJson<User>,
}

#[derive(Serialize)]
struct MeetingUserResponse {
    #[serde(flatten)]
    meeting: MeetingResponse,
    user: User,
}

pub(crate) async fn meetings_with_users(
    ExtractState(state): ExtractState<State>,
    Params(page): Params<Page>,
) -> Result<Json<Value>> {
    let (skip, limit) = page.bounds(100)?;
    let mut transaction = state.pool.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .execute(&mut *transaction)
        .await?;
    let total: i64 = sqlx::query_scalar("SELECT count(*) FROM kioku.meetings")
        .fetch_one(&mut *transaction)
        .await?;
    let rows: Vec<MeetingUser> = sqlx::query_as(
        "SELECT m.*, to_jsonb(u) AS user FROM (
             SELECT * FROM kioku.meetings ORDER BY created_at DESC, id DESC OFFSET $1 LIMIT $2
         ) AS m JOIN kioku.users AS u ON u.id = m.user_id ORDER BY m.created_at DESC, m.id DESC",
    )
    .bind(skip)
    .bind(limit)
    .fetch_all(&mut *transaction)
    .await?;
    transaction.commit().await?;
    let items: Vec<_> = rows
        .into_iter()
        .map(|row| MeetingUserResponse {
            meeting: row.meeting.response(),
            user: row.user.0.public(),
        })
        .collect();
    Ok(Json(json!({ "total": total, "items": items })))
}

#[derive(FromRow, Serialize)]
struct Session {
    id: i32,
    meeting_id: i32,
    session_uid: String,
    session_start_time: DateTime<Utc>,
}

#[derive(FromRow, Serialize)]
struct TranscriptionStats {
    total_transcriptions: i64,
    total_duration: f64,
    unique_speakers: i64,
    languages_detected: Vec<String>,
}

#[derive(Deserialize)]
pub(crate) struct TelematicsQuery {
    include_transcriptions: Option<String>,
    include_sessions: Option<String>,
}

fn flag(value: Option<&str>, default: bool) -> Result<bool> {
    match value {
        Some(value) => users::parse_flag(value)
            .ok_or_else(|| ApiError::invalid("Invalid boolean query parameter")),
        None => Ok(default),
    }
}

pub(crate) async fn telematics(
    ExtractState(state): ExtractState<State>,
    Resource(id): Resource<i32>,
    Params(query): Params<TelematicsQuery>,
) -> Result<Json<Value>> {
    let include_sessions = flag(query.include_sessions.as_deref(), true)?;
    let include_transcriptions = flag(query.include_transcriptions.as_deref(), false)?;
    let meeting: Meeting = sqlx::query_as("SELECT * FROM kioku.meetings WHERE id = $1")
        .bind(id)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| ApiError::not_found("Meeting not found"))?;
    let sessions: Vec<Session> = if include_sessions {
        sqlx::query_as(
            "SELECT id, meeting_id, session_uid, session_start_time
             FROM kioku.meeting_sessions WHERE meeting_id = $1 ORDER BY id",
        )
        .bind(id)
        .fetch_all(&state.pool)
        .await?
    } else {
        Vec::new()
    };
    let transcription_stats: Option<TranscriptionStats> = if include_transcriptions {
        sqlx::query_as(
            "SELECT count(*) AS total_transcriptions, sum(end_time - start_time)::float8 AS total_duration,
                    count(DISTINCT nullif(speaker, '')) AS unique_speakers,
                    coalesce(array_agg(DISTINCT language ORDER BY language)
                        FILTER (WHERE language IS NOT NULL AND language <> ''), '{}'::text[]) AS languages_detected
             FROM kioku.transcriptions WHERE meeting_id = $1 HAVING count(*) > 0",
        )
        .bind(id)
        .fetch_optional(&state.pool)
        .await?
    } else {
        None
    };
    let performance_metrics = meeting
        .summary
        .start_time
        .zip(meeting.summary.end_time)
        .map(|(start, end)| {
            let metric = |name| {
                meeting
                    .data
                    .as_ref()
                    .and_then(|data| data.get(name))
                    .and_then(|value| value.as_f64().or_else(|| value.as_str()?.parse().ok()))
            };
            json!({
                "total_duration": (end - start).as_seconds_f64(),
                "join_time": metric("join_time"),
                "admission_time": metric("admission_time"),
                "bot_uptime": metric("bot_uptime"),
            })
        });
    Ok(Json(json!({
        "meeting": meeting.response(), "sessions": sessions,
        "transcription_stats": transcription_stats, "performance_metrics": performance_metrics,
    })))
}

#[derive(Deserialize)]
pub(crate) struct UserDetailsQuery {
    include_meetings: Option<String>,
    include_tokens: Option<String>,
}

#[derive(FromRow, Serialize)]
struct UserMeetingStats {
    total_meetings: i64,
    completed_meetings: i64,
    failed_meetings: i64,
    active_meetings: i64,
    total_duration: Option<f64>,
    average_duration: Option<f64>,
}

#[derive(FromRow, Serialize)]
struct UsagePatterns {
    most_used_platform: Option<String>,
    meetings_per_day: f64,
    peak_usage_hours: Vec<i32>,
    last_activity: Option<NaiveDateTime>,
}

pub(crate) async fn user_details(
    ExtractState(state): ExtractState<State>,
    Resource(id): Resource<i32>,
    Params(query): Params<UserDetailsQuery>,
) -> Result<Json<Value>> {
    // The existing endpoint accepts include_meetings but always returns aggregated stats.
    flag(query.include_meetings.as_deref(), true)?;
    let include_tokens = flag(query.include_tokens.as_deref(), false)?;
    let user = users::detail(&state.pool, id).await?;
    let meeting_stats: UserMeetingStats = sqlx::query_as(
        "SELECT count(*) AS total_meetings,
                count(*) FILTER (WHERE status = 'completed') AS completed_meetings,
                count(*) FILTER (WHERE status = 'failed') AS failed_meetings,
                count(*) FILTER (WHERE status IN ('requested', 'joining', 'awaiting_admission', 'active')) AS active_meetings,
                sum(extract(epoch FROM end_time - start_time)) FILTER (WHERE status = 'completed')::float8 AS total_duration,
                avg(extract(epoch FROM end_time - start_time)) FILTER (WHERE status = 'completed')::float8 AS average_duration
         FROM kioku.meetings WHERE user_id = $1",
    )
    .bind(id)
    .fetch_one(&state.pool)
    .await?;
    let usage_patterns: UsagePatterns = sqlx::query_as(
        "WITH meetings AS (
            SELECT id, platform, created_at, extract(hour FROM created_at)::int AS hour
            FROM kioku.meetings WHERE user_id = $1
         )
         SELECT (SELECT platform FROM meetings GROUP BY platform ORDER BY count(*) DESC, min(id) LIMIT 1) AS most_used_platform,
                CASE WHEN min(created_at) <= $2
                     THEN count(*)::float8 / (1 + floor(extract(epoch FROM $2 - min(created_at)) / 86400))::float8
                     ELSE 0.0 END AS meetings_per_day,
                ARRAY(SELECT hour FROM meetings WHERE hour IS NOT NULL GROUP BY hour ORDER BY count(*) DESC, min(id) LIMIT 3) AS peak_usage_hours,
                max(created_at) AS last_activity FROM meetings",
    )
    .bind(id)
    .bind(Utc::now().naive_utc())
    .fetch_one(&state.pool)
    .await?;
    let api_tokens = include_tokens.then_some(&user.api_tokens);
    Ok(Json(json!({
        "user": user, "meeting_stats": meeting_stats, "usage_patterns": usage_patterns, "api_tokens": api_tokens,
    })))
}
