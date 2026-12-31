use super::*;
use crate::config::Settings;
use axum::{http::HeaderMap, routing::post, Json, Router};
use serde_json::{json, Value};
use sqlx::{postgres::PgPoolOptions, Executor};

async fn fake_embeddings(headers: HeaderMap, Json(body): Json<Value>) -> Json<Value> {
    assert_eq!(headers["authorization"], "Bearer test-only");
    assert_eq!(body["provider"]["zdr"], true);
    let inputs = body["input"].as_array().unwrap();
    let data: Vec<_> = inputs
        .iter()
        .enumerate()
        .map(|(index, input)| {
            let input = input.as_str().unwrap();
            let embedding = if input == "wrong dimension" {
                json!([1])
            } else if input.contains("anggaran") || input.contains("budget") {
                json!([1, 0, 0])
            } else {
                json!([0, 1, 0])
            };
            json!({"object": "embedding", "index": index, "embedding": embedding})
        })
        .collect();
    Json(json!({ "object": "list", "data": data }))
}

async fn drain(store: &HivemindVectorStore) -> anyhow::Result<()> {
    for _ in 0..50 {
        if !store.index_batch().await? {
            return Ok(());
        }
    }
    anyhow::bail!("indexing did not converge")
}

async fn count(pool: &PgPool, query: &str) -> sqlx::Result<i64> {
    sqlx::query_scalar(query).fetch_one(pool).await
}

#[tokio::test]
#[ignore = "requires an empty disposable PostgreSQL 16 database with pgvector installed"]
async fn upgrade_and_search() -> anyhow::Result<()> {
    let url = std::env::var("HIVEMIND_TEST_DATABASE_URL")?;
    let db = PgPoolOptions::new()
        .after_connect(|conn, _| {
            Box::pin(async move {
                conn.execute("SET search_path TO hivemind").await?;
                Ok(())
            })
        })
        .connect(&url)
        .await?;
    // Intentionally fail when pointed at an existing schema.
    db.execute("CREATE SCHEMA hivemind").await?;
    let mut previous = sqlx::migrate!("./migrations");
    previous.migrations.to_mut().retain(|m| m.version <= 11);
    previous.run(&db).await?;
    db.execute("SET search_path TO hivemind").await?;

    db.execute("
        INSERT INTO workspaces(name, slug, created_at, updated_at)
        VALUES ('A','a',1,1),('B','b',1,1),('Empty','empty',1,1);
        INSERT INTO users(email, name, password_hash, created_at) VALUES ('test@example.invalid','tester','-',1);
        INSERT INTO meetings (workspace_id, title, date, created_at)
            SELECT id, slug, 42, 1 FROM workspaces WHERE slug <> 'empty';
        UPDATE users SET vexa_user_id=77, vexa_token_id=42, vexa_token='test-credential';
        UPDATE meetings SET vexa_meeting_id=100 WHERE title='a';
        INSERT INTO knowledge_chunks(meeting_id, text, speaker, timestamp, metadata, created_at)
            SELECT id, CASE WHEN title = 'a' THEN 'roadmap' ELSE 'private budget' END,
                   'Rani', 123, '{\"start\":1.2,\"end\":2.3}', 1 FROM meetings;
        INSERT INTO knowledge_documents(workspace_id,user_id,filename,created_at,updated_at)
            SELECT w.id,u.id,'memo.txt',1,1 FROM workspaces w CROSS JOIN users u WHERE w.slug='a';
        INSERT INTO knowledge_chunks(document_id, text, chunk_type, metadata, created_at)
            SELECT id,'anggaran 2026','text_document','{\"workspace_id\":\"stale\",\"meeting_id\":\"fake\"}',1 FROM knowledge_documents;
        INSERT INTO coding_sessions(id,workspace_id,user_id,title,summary,date,created_at)
            SELECT gen_random_uuid(),w.id,u.id,'Code','notes',43,1 FROM workspaces w CROSS JOIN users u WHERE w.slug='a';
        INSERT INTO knowledge_chunks(session_id, text, chunk_type, created_at)
            SELECT id,'implementation','session',1 FROM coding_sessions;
        INSERT INTO knowledge_chunks(text,created_at) VALUES ('orphan',1);
        INSERT INTO knowledge_chunks(meeting_id, document_id, text,created_at)
            SELECT m.id, d.id, 'ambiguous', 1 FROM meetings m CROSS JOIN knowledge_documents d WHERE m.title='b';
    ").await?;
    sqlx::migrate!("./migrations").run(&db).await?;
    sqlx::migrate!("./migrations").run(&db).await?;
    assert_eq!(count(&db, "SELECT count(*) FROM users WHERE kioku_user_id=77 AND kioku_token_id=42 AND kioku_token='test-credential'").await?, 1);
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM meetings WHERE kioku_meeting_id=100"
        )
        .await?,
        1
    );
    db.execute("UPDATE users SET kioku_token=NULL").await?;
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM users WHERE kioku_token IS NOT NULL"
        )
        .await?,
        0
    );
    db.execute("UPDATE meetings SET kioku_platform='google_meet' WHERE kioku_meeting_id=100")
        .await?;
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM meetings WHERE kioku_platform='google_meet'"
        )
        .await?,
        1
    );
    let ids: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM workspaces ORDER BY slug")
        .fetch_all(&db)
        .await?;
    let (a, b, empty) = (ids[0], ids[1], ids[2]);

    let repeated = serde_json::from_value(json!({
        "title": "duplicate", "date": 1, "transcript": [], "kioku_meeting_id": 100
    }))?;
    let (existing, created) = crate::repos::meeting::MeetingRepo::new(db.clone())
        .create(a, repeated, 1)
        .await?;
    assert!(!created);
    assert_eq!(existing.title, "a");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let mut settings = Settings {
        embedding_api_url: format!("http://{}/v1", listener.local_addr()?),
        embedding_api_key: "test-only".into(),
        ..Settings::default()
    };
    let fake = tokio::spawn(async move {
        axum::serve(
            listener,
            Router::new().route("/v1/embeddings", post(fake_embeddings)),
        )
        .await
        .unwrap();
    });
    let store = HivemindVectorStore::new(db.clone(), HivemindEmbedder::new(&settings)?);
    assert!(store
        .search_for_workspace(empty, "budget", 10)
        .await?
        .is_empty());
    assert!(store.model.get().is_none());
    drain(&store).await?;
    assert_eq!(
        count(&db, "SELECT count(*) FROM chunk_embeddings").await?,
        4
    );
    let hits = store.search_for_workspace(a, "budget", 1).await?;
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].chunk["text"], "anggaran 2026");
    assert_eq!(hits[0].meeting["title"], "memo.txt");
    assert_eq!(hits[0].chunk["metadata"]["workspace_id"], a.to_string());
    assert!(hits[0].chunk["metadata"].get("meeting_id").is_none());
    assert_eq!(hits[0].score, 1.0);

    sqlx::query("UPDATE knowledge_documents SET workspace_id = $1")
        .bind(b)
        .execute(&db)
        .await?;
    let after_move = store.search_for_workspace(a, "budget", 20).await?;
    assert_eq!(after_move.len(), 2);
    assert!(after_move.iter().any(|r| r.meeting["title"] == "Code"));
    let transcript = after_move
        .iter()
        .find(|r| r.chunk["text"] == "roadmap")
        .unwrap();
    assert_eq!(transcript.chunk["timestamp"], 123);
    assert_eq!(transcript.chunk["speaker"], "Rani");
    assert_eq!(transcript.chunk["metadata"]["start"], 1.2);
    let b_hits = store.search_for_workspace(b, "anggaran", 10).await?;
    assert_eq!(b_hits.len(), 2);
    assert!(b_hits.iter().any(|r| r.meeting["title"] == "memo.txt"));

    db.execute("UPDATE knowledge_chunks SET text = 'wrong dimension' WHERE text = 'roadmap'")
        .await?;
    assert_eq!(store.search_for_workspace(a, "roadmap", 10).await?.len(), 1);
    assert!(store.index_batch().await.is_err());
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM embedding_jobs WHERE attempts=1 AND lease IS NULL"
        )
        .await?,
        1
    );
    db.execute("UPDATE knowledge_chunks SET text = 'new budget' WHERE text = 'wrong dimension'")
        .await?;
    db.execute("UPDATE embedding_jobs SET lease = gen_random_uuid(), available_at = now() - interval '5 minutes'").await?;
    drain(&store).await?;
    assert_eq!(
        store.search_for_workspace(a, "anggaran", 1).await?[0].chunk["text"],
        "new budget"
    );

    // Backfill across multiple pages and a process restart, while a new
    // version is being prepared beside the original.
    db.execute("INSERT INTO knowledge_chunks(session_id, text, chunk_type, created_at)
        SELECT id, 'code ' || n, 'session', 1 FROM coding_sessions CROSS JOIN generate_series(1,260) n").await?;
    settings.embedding_version = "v2".into();
    let next = HivemindVectorStore::new(db.clone(), HivemindEmbedder::new(&settings)?);
    let next_id = next.model().await?.id;
    next.backfill_page(next_id).await?;
    drop(next);
    let restarted = HivemindVectorStore::new(db.clone(), HivemindEmbedder::new(&settings)?);
    drain(&restarted).await?;
    assert_eq!(
        restarted
            .search_for_workspace(a, "budget", 500)
            .await?
            .len(),
        262
    );
    assert_eq!(store.search_for_workspace(a, "budget", 500).await?.len(), 2);
    drain(&store).await?;
    assert_eq!(
        count(&db, "SELECT count(*) FROM chunk_embeddings").await?,
        528
    );
    db.execute("DELETE FROM knowledge_documents").await?;
    assert_eq!(store.search_for_workspace(b, "budget", 10).await?.len(), 1);
    sqlx::query("DELETE FROM workspaces WHERE id = $1")
        .bind(b)
        .execute(&db)
        .await?;
    assert!(store
        .search_for_workspace(b, "budget", 10)
        .await?
        .is_empty());
    assert_eq!(
        count(&db, "SELECT count(*) FROM chunk_embeddings").await?,
        524
    );
    assert_eq!(count(&db, "SELECT count(*) FROM embedding_jobs").await?, 0);
    fake.abort();
    Ok(())
}
