use sqlx::PgPool;
use uuid::Uuid;

use crate::errors::AppError;
use crate::types::KnowledgeDocumentOut;

pub struct KnowledgeRepo {
    db: PgPool,
}

impl KnowledgeRepo {
    pub fn new(db: PgPool) -> Self {
        Self { db }
    }

    /// Get a single document by ID, scoped to workspace.
    pub async fn get_document(
        &self,
        id: Uuid,
        workspace_id: Uuid,
    ) -> Result<Option<KnowledgeDocumentOut>, AppError> {
        let row = sqlx::query(
            "SELECT id, workspace_id, user_id, filename, content_type, file_size, status, chunk_count, metadata, created_at, updated_at FROM knowledge_documents WHERE id = $1 AND workspace_id = $2",
        )
        .bind(id)
        .bind(workspace_id)
        .fetch_optional(&self.db)
        .await
        .map_err(AppError::from)?;

        match row {
            Some(row) => Ok(Some(self.map_document_row(row))),
            None => Ok(None),
        }
    }

    /// List all knowledge documents for a workspace.
    pub async fn list_documents(
        &self,
        workspace_id: Uuid,
    ) -> Result<Vec<KnowledgeDocumentOut>, AppError> {
        let rows = sqlx::query(
            "SELECT id, workspace_id, user_id, filename, content_type, file_size, status, chunk_count, metadata, created_at, updated_at FROM knowledge_documents WHERE workspace_id = $1 ORDER BY created_at DESC",
        )
        .bind(workspace_id)
        .fetch_all(&self.db)
        .await
        .map_err(AppError::from)?;

        Ok(rows.into_iter().map(|r| self.map_document_row(r)).collect())
    }

    /// Delete a knowledge document (cascades to chunks).
    pub async fn delete_document(&self, id: Uuid, workspace_id: Uuid) -> Result<(), AppError> {
        sqlx::query("DELETE FROM knowledge_documents WHERE id = $1 AND workspace_id = $2")
            .bind(id)
            .bind(workspace_id)
            .execute(&self.db)
            .await
            .map_err(AppError::from)?;

        Ok(())
    }

    fn map_document_row(&self, row: sqlx::postgres::PgRow) -> KnowledgeDocumentOut {
        use sqlx::Row;
        KnowledgeDocumentOut {
            id: row.get("id"),
            workspace_id: row.get("workspace_id"),
            user_id: row.get("user_id"),
            filename: row.get("filename"),
            content_type: row.get("content_type"),
            file_size: row.get("file_size"),
            status: row.get("status"),
            chunk_count: row.get("chunk_count"),
            metadata: row.get("metadata"),
            created_at: row.get("created_at"),
            updated_at: row.get("updated_at"),
        }
    }

    /// Get all knowledge chunks for a specific meeting, scoped to workspace.
    pub async fn get_meeting_chunks(
        &self,
        meeting_id: Uuid,
        workspace_id: Uuid,
    ) -> Result<Vec<serde_json::Value>, AppError> {
        let rows = sqlx::query(
            r#"SELECT id, meeting_id, text, speaker, timestamp, chunk_type, metadata
               FROM knowledge_chunks
               WHERE meeting_id = $1
               AND EXISTS (SELECT 1 FROM meetings WHERE meetings.id = $1 AND meetings.workspace_id = $2)
               ORDER BY timestamp ASC NULLS LAST, id ASC"#,
        )
        .bind(meeting_id)
        .bind(workspace_id)
        .fetch_all(&self.db)
        .await
        .map_err(AppError::from)?;

        Ok(rows
            .into_iter()
            .map(|row| {
                use sqlx::Row;
                serde_json::json!({
                    "id": row.get::<Uuid, _>("id").to_string(),
                    "meeting_id": row.get::<Option<Uuid>, _>("meeting_id").map(|u| u.to_string()),
                    "text": row.get::<Option<String>, _>("text"),
                    "speaker": row.get::<Option<String>, _>("speaker"),
                    "timestamp": row.get::<Option<i64>, _>("timestamp"),
                    "chunk_type": row.get::<Option<String>, _>("chunk_type"),
                    "metadata": row.get::<Option<serde_json::Value>, _>("metadata"),
                })
            })
            .collect())
    }
}
