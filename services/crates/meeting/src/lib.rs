//! Private meeting handlers. Only mount on the server's loopback listener.
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    routing::{delete, get, patch, post, put},
    Json, Router,
};
use redis::{aio::ConnectionManager, AsyncCommands};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::PgPool;
use uuid::Uuid;

#[derive(Clone)]
struct App {
    pool: PgPool,
    redis: ConnectionManager,
}
type Error = (StatusCode, Json<Value>);
type Reply = Result<Json<Value>, Error>;
fn error(code: StatusCode, msg: &str) -> Error {
    (code, Json(json!({"detail":msg})))
}
fn bad() -> Error {
    error(StatusCode::UNPROCESSABLE_ENTITY, "Invalid meeting request")
}
fn missing() -> Error {
    error(StatusCode::NOT_FOUND, "Meeting not found")
}
fn db(e: sqlx::Error) -> Error {
    tracing::error!(code=?e.as_database_error().and_then(|e|e.code()),"meeting query failed");
    error(
        StatusCode::SERVICE_UNAVAILABLE,
        "Meeting storage unavailable",
    )
}
fn owner(h: &HeaderMap) -> Result<i32, Error> {
    h.get("x-user-id")
        .and_then(|v| v.to_str().ok()?.parse().ok())
        .filter(|i| *i > 0)
        .ok_or_else(|| error(StatusCode::UNAUTHORIZED, "Authentication required"))
}
pub fn router(pool: PgPool, redis: ConnectionManager) -> Router {
    Router::new()
        .route("/bots", get(list).post(create))
        .route("/bots/status", get(status))
        .route("/bots/id/:id", get(one))
        .route("/bots/:platform/:id", delete(stop))
        .route("/bots/:platform/:id/chat", get(chat).post(command))
        .route(
            "/bots/:platform/:id/speak",
            post(command).delete(cancel_audio),
        )
        .route("/bots/:platform/:id/config", put(command))
        .route("/meetings", get(list))
        .route("/meetings/:platform/:id", patch(edit).delete(erase))
        .route("/transcripts/:platform/:id", get(transcript))
        .route("/ws/authorize-subscribe", post(authorize))
        .with_state(App { pool, redis })
}
#[derive(Deserialize, Default)]
struct Filter {
    status: Option<String>,
    platform: Option<String>,
    offset: Option<u32>,
    limit: Option<u32>,
    meeting_id: Option<i32>,
    search: Option<String>,
}
fn present(mut m: Value) -> Value {
    m["native_meeting_id"] = m
        .as_object_mut()
        .unwrap()
        .remove("platform_specific_id")
        .unwrap_or_default();
    for key in [
        "completion_reason",
        "failure_stage",
        "constructed_meeting_url",
    ] {
        m[key] = m["data"][key].clone();
    }
    m
}
async fn list(State(a): State<App>, h: HeaderMap, Query(q): Query<Filter>) -> Reply {
    let n = q.limit.unwrap_or(50);
    if !(1..=100).contains(&n) {
        return Err(bad());
    }
    let rows=sqlx::query_scalar::<_,Value>("SELECT to_jsonb(m) FROM kioku.meetings m WHERE user_id=$1 AND ($2::text IS NULL OR status=$2) AND ($3::text IS NULL OR platform=$3) AND ($4::text IS NULL OR platform_specific_id ILIKE '%'||$4||'%' OR data->>'name' ILIKE '%'||$4||'%') ORDER BY created_at DESC,id DESC LIMIT $5 OFFSET $6")
 .bind(owner(&h)?).bind(q.status).bind(q.platform).bind(q.search).bind(i64::from(n)+1).bind(i64::from(q.offset.unwrap_or(0))).fetch_all(&a.pool).await.map_err(db)?;
    let more = rows.len() > n as usize;
    Ok(Json(
        json!({"meetings":rows.into_iter().take(n as usize).map(present).collect::<Vec<_>>(),"has_more":more}),
    ))
}
async fn one(State(a): State<App>, h: HeaderMap, Path(id): Path<i32>) -> Reply {
    let row =
        sqlx::query_scalar("SELECT to_jsonb(m) FROM kioku.meetings m WHERE user_id=$1 AND id=$2")
            .bind(owner(&h)?)
            .bind(id)
            .fetch_optional(&a.pool)
            .await
            .map_err(db)?
            .ok_or_else(missing)?;
    Ok(Json(present(row)))
}
async fn status(State(a): State<App>, h: HeaderMap) -> Reply {
    let rows=sqlx::query_scalar::<_,Value>("SELECT jsonb_build_object('container_name',j.name,'container_id',m.bot_container_id,'meeting_id_from_name',m.id::text,'platform',m.platform,'native_meeting_id',m.platform_specific_id,'meeting_status',m.status,'status',j.state,'normalized_status',CASE j.state WHEN 'running' THEN 'Up' WHEN 'queued' THEN 'Requested' ELSE initcap(j.state) END,'created_at',m.created_at,'start_time',m.start_time,'data',m.data) FROM kioku.meetings m JOIN kioku.bot_jobs j ON m.id=j.meeting_id WHERE user_id=$1 AND j.state <> 'done'").bind(owner(&h)?).fetch_all(&a.pool).await.map_err(db)?;
    Ok(Json(json!({"running_bots":rows})))
}

fn target(req: &Value) -> Result<(String, String, String), Error> {
    let mut url = if let Some(raw) = req["meeting_url"].as_str() {
        url::Url::parse(raw).map_err(|_| bad())?
    } else {
        let id = req["native_meeting_id"].as_str().ok_or_else(bad)?;
        if !id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-') {
            return Err(bad());
        }
        let base = match req["platform"].as_str() {
            Some("google_meet") => "https://meet.google.com/",
            Some("zoom") => "https://zoom.us/j/",
            Some("teams") => "https://teams.microsoft.com/meet/",
            _ => return Err(bad()),
        };
        url::Url::parse(&format!("{base}{id}")).map_err(|_| bad())?
    };
    let host = url.host_str().ok_or_else(bad)?;
    if url.scheme() != "https"
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || ![
            "meet.google.com",
            "zoom.us",
            "teams.microsoft.com",
            "teams.microsoft.us",
            "teams.live.com",
        ]
        .iter()
        .any(|base| host == *base || host.ends_with(&format!(".{base}")))
    {
        return Err(bad());
    }
    let link = kioku_mcp::parse_meeting_url(url.as_str()).map_err(|_| bad())?;
    if req["platform"].as_str().is_some_and(|p| p != link.platform)
        || req["native_meeting_id"]
            .as_str()
            .is_some_and(|i| i != link.native_meeting_id)
        || link.native_meeting_id.len() > 255
    {
        return Err(bad());
    }
    if let Some(code) = req["passcode"].as_str() {
        if link.passcode.is_none() {
            url.query_pairs_mut()
                .append_pair(if link.platform == "zoom" { "pwd" } else { "p" }, code);
        }
    }
    Ok((link.platform, link.native_meeting_id, url.to_string()))
}

async fn create(
    State(a): State<App>,
    h: HeaderMap,
    Json(req): Json<Value>,
) -> Result<(StatusCode, Json<Value>), Error> {
    let uid = owner(&h)?;
    if [
        "agent_enabled",
        "authenticated",
        "voice_agent_enabled",
        "browser_session",
        "recording_enabled",
        "video",
    ]
    .iter()
    .any(|k| !req[*k].is_null() && req[*k] != false)
        || req["transcribe_enabled"] == false
        || req["transcribe"] == false
        || req["capture_modes"]
            .as_array()
            .is_some_and(|m| m.iter().any(|v| v != "audio"))
    {
        return Err(error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Only guest audio transcription is available",
        ));
    }
    let (platform, native, url) = target(&req)?;
    let name = req["bot_name"].as_str().unwrap_or("Kioku");
    if name.trim().is_empty() || name.len() > 100 || name.chars().any(char::is_control) {
        return Err(bad());
    }
    let limit = h
        .get("x-user-limits")
        .and_then(|s| s.to_str().ok()?.parse::<i64>().ok())
        .unwrap_or(1);
    let mut tx = a.pool.begin().await.map_err(db)?;
    sqlx::query("SELECT pg_advisory_xact_lock(924501,$1)")
        .bind(uid)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    let (count,duplicate):(i64,bool)=sqlx::query_as("SELECT count(*),coalesce(bool_or(platform=$2 AND platform_specific_id=$3),false) FROM kioku.meetings WHERE user_id=$1 AND status IN ('requested','joining','awaiting_admission','active','stopping')").bind(uid).bind(&platform).bind(&native).fetch_one(&mut *tx).await.map_err(db)?;
    if duplicate {
        return Err(error(StatusCode::CONFLICT, "Meeting already running"));
    }
    if count >= limit {
        return Err(error(
            StatusCode::TOO_MANY_REQUESTS,
            "Concurrent meeting limit reached",
        ));
    }
    let data = json!({"bot_name":name,"language":req["language"],"constructed_meeting_url":url,"name":req["name"],"transcribe_enabled":true});
    let row:Value=sqlx::query_scalar("INSERT INTO kioku.meetings AS m(user_id,platform,platform_specific_id,status,data) VALUES($1,$2,$3,'requested',$4) RETURNING to_jsonb(m)").bind(uid).bind(&platform).bind(&native).bind(data).fetch_one(&mut *tx).await.map_err(db)?;
    let id = row["id"].as_i64().unwrap() as i32;
    let connection = Uuid::new_v4();
    let config = json!({"meeting_id":id,"platform":platform,"nativeMeetingId":native,"meetingUrl":url,"botName":name,"language":req["language"].as_str(),"connectionId":connection.to_string(),"transcriptionTier":"realtime","task":"transcribe","automaticLeave":{"waitingRoomTimeout":600,"noOneJoinedTimeout":600,"everyoneLeftTimeout":120},"recordingEnabled":false,"transcribeEnabled":true,"captureModes":["audio"]});
    sqlx::query(
        "INSERT INTO kioku.bot_jobs(meeting_id,name,connection_id,config) VALUES ($1,$2,$3,$4)",
    )
    .bind(id)
    .bind(format!("kioku-bot-{}", connection.simple()))
    .bind(connection.to_string())
    .bind(config)
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    tx.commit().await.map_err(db)?;
    Ok((StatusCode::CREATED, Json(present(row))))
}
type Key = (String, String);
async fn find(a: &App, user: i32, key: &Key, id: Option<i32>) -> Result<Value, Error> {
    sqlx::query_scalar("SELECT to_jsonb(m) FROM kioku.meetings m WHERE user_id=$1 AND platform=$2 AND platform_specific_id=$3 AND ($4::int IS NULL OR id=$4) ORDER BY id DESC LIMIT 1")
 .bind(user).bind(&key.0).bind(&key.1).bind(id).fetch_optional(&a.pool).await.map_err(db)?.ok_or_else(missing)
}
fn mid(m: &Value) -> i32 {
    m["id"].as_i64().unwrap() as i32
}
async fn transcript(
    State(a): State<App>,
    h: HeaderMap,
    Path(key): Path<Key>,
    Query(q): Query<Filter>,
) -> Reply {
    let mut m = present(find(&a, owner(&h)?, &key, q.meeting_id).await?);
    let segments=sqlx::query_scalar::<_,Value>("SELECT to_jsonb(t)||jsonb_build_object('absolute_start_time',s.session_start_time+t.start_time*interval '1 second','absolute_end_time',s.session_start_time+t.end_time*interval '1 second') FROM kioku.transcriptions t LEFT JOIN kioku.meeting_sessions s USING(meeting_id,session_uid) WHERE meeting_id=$1 ORDER BY s.session_start_time,t.start_time,t.id")
 .bind(mid(&m)).fetch_all(&a.pool).await.map_err(db)?;
    m["segments"] = Value::Array(segments);
    m["recordings"] = json!([]);
    m["notes"] = m["data"]["notes"].clone();
    Ok(Json(m))
}
async fn authorize(State(a): State<App>, h: HeaderMap, Json(body): Json<Value>) -> Reply {
    let uid = owner(&h)?;
    let refs = body["meetings"]
        .as_array()
        .filter(|v| !v.is_empty() && v.len() <= 100)
        .ok_or_else(bad)?;
    let mut authorized = vec![];
    let mut errors = vec![];
    for r in refs {
        let key = (
            r["platform"].as_str().ok_or_else(bad)?.to_owned(),
            r["native_meeting_id"].as_str().ok_or_else(bad)?.to_owned(),
        );
        match find(&a,uid,&key,None).await{
 Ok(m)=>authorized.push(json!({"user_id":uid.to_string(),"meeting_id":mid(&m).to_string(),"platform":key.0,"native_id":key.1})),
 Err((StatusCode::NOT_FOUND,_))=>errors.push("Meeting not found"),Err(e)=>return Err(e)
 }
    }
    Ok(Json(
        json!({"authorized":authorized,"errors":errors,"user_id":uid}),
    ))
}
async fn edit(
    State(a): State<App>,
    h: HeaderMap,
    Path(key): Path<Key>,
    Query(q): Query<Filter>,
    Json(mut changes): Json<Value>,
) -> Reply {
    let uid = owner(&h)?;
    let m = find(&a, uid, &key, q.meeting_id).await?;
    changes.as_object_mut().ok_or_else(bad)?.retain(|k, _| {
        matches!(
            k.as_str(),
            "name" | "notes" | "participants" | "languages" | "summary"
        )
    });
    let row=sqlx::query_scalar("UPDATE kioku.meetings AS m SET data=data||$1, updated_at=now() WHERE id=$2 AND user_id=$3 AND platform_specific_id=$4 RETURNING to_jsonb(m)").bind(changes).bind(mid(&m)).bind(uid).bind(key.1).fetch_optional(&a.pool).await.map_err(db)?.ok_or_else(missing)?;
    Ok(Json(present(row)))
}
async fn erase(
    State(a): State<App>,
    h: HeaderMap,
    Path(key): Path<Key>,
    Query(q): Query<Filter>,
) -> Reply {
    let uid = owner(&h)?;
    let id = mid(&find(&a, uid, &key, q.meeting_id).await?);
    let mut tx = a.pool.begin().await.map_err(db)?;
    if sqlx::query("UPDATE kioku.meetings SET data='{}',platform_specific_id=NULL,updated_at=now() WHERE id=$1 AND user_id=$2 AND status IN ('completed','failed') AND NOT EXISTS(SELECT FROM kioku.bot_jobs WHERE meeting_id=$1 AND state<>'done')").bind(id).bind(uid).execute(&mut *tx).await.map_err(db)?.rows_affected()==0{return Err(error(StatusCode::CONFLICT,"Wait for bot cleanup before deleting"))}
    for sql in [
        "DELETE FROM kioku.transcriptions WHERE meeting_id=$1",
        "DELETE FROM kioku.meeting_sessions WHERE meeting_id=$1",
        "DELETE FROM kioku.bot_jobs WHERE meeting_id=$1",
    ] {
        sqlx::query(sql)
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
    }
    tx.commit().await.map_err(db)?;
    let _: usize = a
        .redis
        .clone()
        .del((
            format!("meeting:{id}:segments"),
            format!("meeting:{id}:chat_messages"),
        ))
        .await
        .map_err(redis_error)?;
    Ok(Json(
        json!({"message":"Meeting anonymized","meeting_id":id}),
    ))
}
async fn stop(
    State(a): State<App>,
    h: HeaderMap,
    Path(key): Path<Key>,
    Query(q): Query<Filter>,
) -> Reply {
    let m = find(&a, owner(&h)?, &key, q.meeting_id).await?;
    let id = mid(&m);
    let mut tx = a.pool.begin().await.map_err(db)?;
    sqlx::query("UPDATE kioku.bot_jobs SET state='stopping',due_at=greatest(now(),CASE WHEN lease IS NOT NULL THEN due_at ELSE now() END) WHERE meeting_id=$1 AND state NOT IN ('stopping','done')").bind(id).execute(&mut *tx).await.map_err(db)?;
    sqlx::query("UPDATE kioku.meetings SET status='stopping',updated_at=now() WHERE id=$1 AND status NOT IN ('completed','failed')").bind(id).execute(&mut *tx).await.map_err(db)?;
    tx.commit().await.map_err(db)?;
    let _ = publish(&a, id, json!({"action":"leave"})).await;
    Ok(Json(json!({"message":"Stop requested","meeting_id":id})))
}
fn redis_error(_: redis::RedisError) -> Error {
    error(StatusCode::SERVICE_UNAVAILABLE, "Command queue unavailable")
}
async fn publish(a: &App, id: i32, mut payload: Value) -> Reply {
    payload["meeting_id"] = json!(id);
    let receivers: usize = a
        .redis
        .clone()
        .publish(format!("bot_commands:meeting:{id}"), payload.to_string())
        .await
        .map_err(redis_error)?;
    if receivers == 0 {
        return Err(error(StatusCode::CONFLICT, "Bot is offline"));
    }
    Ok(Json(json!({"message":"Command sent","meeting_id":id})))
}
async fn chat(
    State(a): State<App>,
    h: HeaderMap,
    Path(key): Path<Key>,
    Query(q): Query<Filter>,
) -> Reply {
    let m = find(&a, owner(&h)?, &key, q.meeting_id).await?;
    let id = mid(&m);
    let items: Vec<String> = a
        .redis
        .clone()
        .lrange(format!("meeting:{id}:chat_messages"), 0, -1)
        .await
        .map_err(redis_error)?;
    let mut messages: Vec<Value> = items
        .iter()
        .filter_map(|s| serde_json::from_str(s).ok())
        .collect();
    if messages.is_empty() {
        messages = m["data"]["chat_messages"]
            .as_array()
            .cloned()
            .unwrap_or_default()
    }
    Ok(Json(json!({"messages":messages,"meeting_id":id})))
}
async fn cancel_audio(State(a): State<App>, h: HeaderMap, Path(key): Path<Key>) -> Reply {
    let m = find(&a, owner(&h)?, &key, None).await?;
    publish(&a, mid(&m), json!({"action":"speak_stop"})).await
}
async fn command(
    State(a): State<App>,
    h: HeaderMap,
    Path(key): Path<Key>,
    uri: axum::http::Uri,
    Query(q): Query<Filter>,
    Json(body): Json<Value>,
) -> Reply {
    let m = find(&a, owner(&h)?, &key, q.meeting_id).await?;
    if m["status"] != "active" {
        return Err(error(StatusCode::CONFLICT, "Meeting is not active"));
    }
    let cmd = match uri.path().rsplit('/').next() {
        Some("chat") => {
            json!({"action":"chat_send","text":body["text"].as_str().filter(|s|!s.trim().is_empty()&&s.len()<=4096).ok_or_else(bad)?})
        }
        Some("config") => {
            json!({"action":"reconfigure","language":body["language"],"task":body["task"],"allowed_languages":body["allowed_languages"]})
        }
        Some("speak") => {
            json!({"action":"speak_audio","audio_base64":body["audio_base64"].as_str().filter(|s|!s.is_empty()).ok_or_else(bad)?,"format":body["format"].as_str().unwrap_or("wav"),"sample_rate":body["sample_rate"].as_u64().unwrap_or(24000)})
        }
        _ => return Err(bad()),
    };
    publish(&a, mid(&m), cmd).await
}
