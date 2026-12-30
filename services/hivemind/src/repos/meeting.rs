use sqlx::PgPool;
use uuid::Uuid;

use crate::errors::AppError;
use crate::services::knowledge::{KnowledgeService, Source};
use crate::types::MeetingOut;

pub struct MeetingRepo {
    db: PgPool,
}

impl MeetingRepo {
    pub fn new(db: PgPool) -> Self {
        Self { db }
    }

    /// Insert a meeting, idempotently for kioku-linked ones: post-meeting
    /// ingestion in meeting-api can fire more than once per meeting, so a
    /// second ingest with the same (workspace, kioku_meeting_id) returns the
    /// existing row with `created == false` instead of inserting a duplicate.
    /// Backed by the partial unique index from migration 013.
    pub async fn create(
        &self,
        workspace_id: Uuid,
        req: crate::types::MeetingIngestRequest,
        now: i64,
    ) -> Result<(MeetingOut, bool), AppError> {
        let id = Uuid::new_v4();
        let participants_json =
            serde_json::to_value(&req.participants).map_err(|e| AppError::Internal(e.into()))?;
        let kioku_meeting_id = req.kioku_meeting_id;
        let kioku_platform = req.kioku_platform.clone();
        let kioku_native_meeting_id = req.kioku_native_meeting_id.clone();

        let mut tx = self.db.begin().await?;
        let inserted = sqlx::query(
            r#"
            INSERT INTO meetings (id, workspace_id, title, date, duration_seconds, participants, summary, created_at,
                                  kioku_meeting_id, kioku_platform, kioku_native_meeting_id)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
            ON CONFLICT (workspace_id, kioku_meeting_id) WHERE kioku_meeting_id IS NOT NULL DO NOTHING
            "#,
        )
        .bind(id)
        .bind(workspace_id)
        .bind(&req.title)
        .bind(req.date)
        .bind(req.duration_seconds)
        .bind(&participants_json)
        .bind(Option::<String>::None)
        .bind(now)
        .bind(kioku_meeting_id)
        .bind(&kioku_platform)
        .bind(&kioku_native_meeting_id)
        .execute(&mut *tx)
        .await
        .map_err(AppError::from)?
        .rows_affected();

        if inserted == 0 {
            let existing = sqlx::query(
                r#"SELECT id, workspace_id, title, date, duration_seconds, participants, summary, created_at,
                          kioku_meeting_id, kioku_platform, kioku_native_meeting_id
                   FROM meetings WHERE workspace_id = $1 AND kioku_meeting_id = $2"#,
            )
            .bind(workspace_id)
            .bind(kioku_meeting_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(AppError::from)?;
            tx.commit().await?;
            return Ok((row_to_meeting_out(existing), false));
        }

        let docs = KnowledgeService::chunk_transcript(&req.transcript, id, req.date);
        KnowledgeService::persist(&mut tx, Source::Meeting(id), &docs, now).await?;
        tx.commit().await?;
        Ok((
            MeetingOut {
                id,
                workspace_id,
                title: req.title,
                date: req.date,
                duration_seconds: req.duration_seconds,
                participants: participants_json,
                summary: None,
                created_at: now,
                vexa_meeting_id: kioku_meeting_id,
                vexa_platform: kioku_platform.clone(),
                vexa_native_meeting_id: kioku_native_meeting_id.clone(),
                kioku_meeting_id,
                kioku_platform,
                kioku_native_meeting_id,
            },
            true,
        ))
    }

    pub async fn list(&self, workspace_id: Uuid) -> Result<Vec<MeetingOut>, AppError> {
        let rows = sqlx::query(
            r#"SELECT id, workspace_id, title, date, duration_seconds, participants, summary, created_at,
                      kioku_meeting_id, kioku_platform, kioku_native_meeting_id
               FROM meetings WHERE workspace_id = $1 ORDER BY date DESC"#,
        )
        .bind(workspace_id)
        .fetch_all(&self.db)
        .await
        .map_err(AppError::from)?;

        Ok(rows.into_iter().map(row_to_meeting_out).collect())
    }

    pub async fn get(&self, id: Uuid, workspace_id: Uuid) -> Result<Option<MeetingOut>, AppError> {
        let row = sqlx::query(
            r#"SELECT id, workspace_id, title, date, duration_seconds, participants, summary, created_at,
                      kioku_meeting_id, kioku_platform, kioku_native_meeting_id
               FROM meetings WHERE id = $1 AND workspace_id = $2"#,
        )
        .bind(id)
        .bind(workspace_id)
        .fetch_optional(&self.db)
        .await
        .map_err(AppError::from)?;

        Ok(row.map(row_to_meeting_out))
    }
}

pub fn row_to_meeting_out(row: sqlx::postgres::PgRow) -> MeetingOut {
    use sqlx::Row;
    MeetingOut {
        id: row.get("id"),
        workspace_id: row.get("workspace_id"),
        title: row.get("title"),
        date: row.get("date"),
        duration_seconds: row.get("duration_seconds"),
        participants: row.get("participants"),
        summary: row.get("summary"),
        created_at: row.get("created_at"),
        vexa_meeting_id: row.get("kioku_meeting_id"),
        vexa_platform: row.get("kioku_platform"),
        vexa_native_meeting_id: row.get("kioku_native_meeting_id"),
        kioku_meeting_id: row.get("kioku_meeting_id"),
        kioku_platform: row.get("kioku_platform"),
        kioku_native_meeting_id: row.get("kioku_native_meeting_id"),
    }
}
