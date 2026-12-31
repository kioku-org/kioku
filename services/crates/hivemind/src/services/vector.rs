use crate::services::embedding::HivemindEmbedder;
use crate::types::KnowledgeSearchResult;
use anyhow::ensure;
use sqlx::PgPool;
use std::time::Duration;
use tokio::sync::OnceCell;
use uuid::Uuid;

pub struct HivemindVectorStore {
    db: PgPool,
    embedder: HivemindEmbedder,
    model: OnceCell<Model>,
}

#[derive(sqlx::FromRow)]
struct Model {
    id: Uuid,
    dimensions: i32,
}

#[derive(sqlx::FromRow)]
struct Job {
    chunk_id: Uuid,
    text: String,
}

impl HivemindVectorStore {
    pub fn new(db: PgPool, embedder: HivemindEmbedder) -> Self {
        Self {
            db,
            embedder,
            model: OnceCell::new(),
        }
    }

    // Lazy initialization keeps sign-in and SQL-only endpoints available
    // during an embedding-provider outage. Never guess a default vector length.
    async fn model(&self) -> anyhow::Result<&Model> {
        self.model.get_or_try_init(|| async {
            let probe = self.embedder.embed(&["dimension probe"], None).await?;
            let dimensions = i32::try_from(probe[0].len())?;
            let mut tx = self.db.begin().await?;
            let find = || sqlx::query_as::<_, Model>(
                "SELECT id, dimensions FROM embedding_models WHERE model = $1 AND version = $2 AND enqueue"
            ).bind(&self.embedder.model).bind(&self.embedder.version);
            let model = match find().fetch_optional(&mut *tx).await? {
                Some(model) => model,
                None => {
                    // Serialize first registration with outstanding inserts. After
                    // commit, every new chunk is covered by the enqueue trigger.
                    sqlx::query("LOCK TABLE knowledge_chunks IN SHARE ROW EXCLUSIVE MODE")
                        .execute(&mut *tx).await?;
                    sqlx::query("INSERT INTO embedding_models(model, version, dimensions) VALUES ($1,$2,$3)
                                 ON CONFLICT (model, version) DO NOTHING")
                        .bind(&self.embedder.model).bind(&self.embedder.version).bind(dimensions)
                        .execute(&mut *tx).await?;
                    find().fetch_one(&mut *tx).await?
                }
            };
            ensure!(model.dimensions == dimensions, "embedding dimension changed, configure a new EMBEDDING_VERSION");
            tx.commit().await?;
            Ok(model)
        }).await
    }

    // Checkpoint the cursor and jobs together. New UUIDs below the cursor
    // are covered by the trigger. Existing versions remain available.
    async fn backfill_page(&self, model: Uuid) -> anyhow::Result<bool> {
        let mut tx = self.db.begin().await?;
        let Some(cursor) = sqlx::query_scalar::<_, Option<Uuid>>(
            "SELECT backfill_cursor FROM embedding_models WHERE id = $1 AND NOT backfill_complete FOR UPDATE SKIP LOCKED"
        ).bind(model).fetch_optional(&mut *tx).await? else {
            return Ok(false);
        };
        let ids = sqlx::query_scalar::<_, Uuid>(
            "SELECT id FROM knowledge_chunks WHERE $1::uuid IS NULL OR id > $1 ORDER BY id LIMIT 256"
        ).bind(cursor).fetch_all(&mut *tx).await?;
        sqlx::query(
            "INSERT INTO embedding_jobs(chunk_id, model_id)
             SELECT c.id, $1 FROM knowledge_sources c
             WHERE c.id = ANY($2) AND NOT EXISTS (
               SELECT 1 FROM chunk_embeddings e WHERE e.chunk_id = c.id AND e.model_id = $1
               AND e.content_hash = sha256(convert_to(c.text, 'UTF8')))
             ON CONFLICT DO NOTHING",
        )
        .bind(model)
        .bind(&ids)
        .execute(&mut *tx)
        .await?;
        sqlx::query("UPDATE embedding_models SET backfill_cursor = coalesce($2, backfill_cursor), backfill_complete = $3 WHERE id = $1")
            .bind(model).bind(ids.last()).bind(ids.len() < 256).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(true)
    }

    async fn index_batch(&self) -> anyhow::Result<bool> {
        let model = self.model().await?;
        let backfilled = self.backfill_page(model.id).await?;
        let lease = Uuid::new_v4();
        let jobs = sqlx::query_as::<_, Job>(
            "WITH due AS (
                SELECT j.chunk_id, c.text FROM embedding_jobs j
                JOIN knowledge_sources c ON c.id = j.chunk_id
                WHERE j.model_id = $1 AND j.available_at <= now()
                ORDER BY j.available_at, j.chunk_id LIMIT 16 FOR UPDATE OF j SKIP LOCKED
             )
             UPDATE embedding_jobs j SET lease = $2, attempts = attempts + 1,
                 available_at = now() + interval '2 minutes'
             FROM due WHERE j.model_id = $1 AND j.chunk_id = due.chunk_id
             RETURNING j.chunk_id, due.text",
        )
        .bind(model.id)
        .bind(lease)
        .fetch_all(&self.db)
        .await?;
        if jobs.is_empty() {
            return Ok(backfilled);
        }
        let texts: Vec<_> = jobs.iter().map(|j| j.text.as_str()).collect();
        let vectors = match self
            .embedder
            .embed(&texts, Some(model.dimensions as usize))
            .await
        {
            Ok(vectors) => vectors,
            Err(error) => {
                sqlx::query(
                    "UPDATE embedding_jobs SET lease = NULL,
                    available_at = now() + make_interval(secs => power(2, least(attempts, 10)))
                    WHERE model_id = $1 AND lease = $2",
                )
                .bind(model.id)
                .bind(lease)
                .execute(&self.db)
                .await?;
                return Err(error);
            }
        };

        // No DB transaction spans a network request. A deleted/edited chunk
        // or expired and reclaimed lease cannot publish a stale vector.
        let mut tx = self.db.begin().await?;
        for (job, vector) in jobs.iter().zip(vectors) {
            sqlx::query(
                "WITH done AS (
                    DELETE FROM embedding_jobs WHERE chunk_id = $1 AND model_id = $2 AND lease = $3
                    RETURNING chunk_id, model_id
                 )
                 INSERT INTO chunk_embeddings (chunk_id, model_id, dimensions, content_hash, embedding)
                 SELECT chunk_id, model_id, $4, sha256(convert_to($5, 'UTF8')), $6::real[]::public.vector FROM done
                 ON CONFLICT (chunk_id, model_id) DO UPDATE SET
                    content_hash = excluded.content_hash, embedding = excluded.embedding, indexed_at = now()"
            ).bind(job.chunk_id).bind(model.id).bind(lease).bind(model.dimensions)
                .bind(&job.text).bind(vector).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(true)
    }

    pub async fn run(&self) {
        loop {
            let delay = match self.index_batch().await {
                Ok(true) => continue,
                Ok(false) => Duration::from_secs(1),
                Err(error) => {
                    tracing::warn!(%error, "embedding worker retrying");
                    Duration::from_secs(5)
                }
            };
            tokio::time::sleep(delay).await;
        }
    }

    pub async fn search_for_workspace(
        &self,
        workspace: Uuid,
        query: &str,
        limit: usize,
    ) -> anyhow::Result<Vec<KnowledgeSearchResult>> {
        let has_chunks: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM knowledge_sources WHERE workspace_id = $1)",
        )
        .bind(workspace)
        .fetch_one(&self.db)
        .await?;
        if !has_chunks {
            return Ok(Vec::new());
        }

        let model = self.model().await?;
        let vectors = self
            .embedder
            .embed(&[query], Some(model.dimensions as usize))
            .await?;
        // Materialize only this workspace and model before computing distances.
        // The prefilter also excludes obsolete embeddings while a job is pending.
        let results = sqlx::query_as::<_, KnowledgeSearchResult>(include_str!("search.sql"))
            .bind(workspace)
            .bind(model.id)
            .bind(&vectors[0])
            .bind(i64::try_from(limit)?)
            .fetch_all(&self.db)
            .await?;
        Ok(results)
    }
}

#[cfg(test)]
mod tests;
