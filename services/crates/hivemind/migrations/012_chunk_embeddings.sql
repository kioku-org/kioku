-- Keep the legacy JSON column and the external index intact for rollback.
CREATE EXTENSION IF NOT EXISTS vector WITH SCHEMA public;

CREATE TABLE embedding_models (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    model text NOT NULL CHECK (model <> ''),
    version text NOT NULL CHECK (version <> ''),
    dimensions integer NOT NULL CHECK (dimensions BETWEEN 1 AND 16000),
    backfill_cursor uuid,
    backfill_complete boolean NOT NULL DEFAULT false,
    enqueue boolean NOT NULL DEFAULT true,
    UNIQUE (model, version),
    UNIQUE (id, dimensions)
);

CREATE TABLE chunk_embeddings (
    chunk_id uuid REFERENCES knowledge_chunks ON DELETE CASCADE,
    model_id uuid NOT NULL,
    dimensions integer NOT NULL,
    content_hash bytea NOT NULL CHECK (octet_length(content_hash) = 32),
    embedding public.vector NOT NULL CHECK (public.vector_dims(embedding) = dimensions),
    indexed_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (chunk_id, model_id),
    FOREIGN KEY (model_id, dimensions) REFERENCES embedding_models(id, dimensions)
);

CREATE TABLE embedding_jobs (
    chunk_id uuid REFERENCES knowledge_chunks ON DELETE CASCADE,
    model_id uuid REFERENCES embedding_models,
    available_at timestamptz NOT NULL DEFAULT now(),
    attempts integer NOT NULL DEFAULT 0,
    lease uuid,
    PRIMARY KEY (chunk_id, model_id)
);
CREATE INDEX embedding_jobs_due ON embedding_jobs (model_id, available_at, chunk_id);

-- A chunk without exactly one live owner is never eligible for retrieval.
-- Keep ownership dynamic so a move doesn't require re-embedding.
CREATE VIEW knowledge_sources AS
SELECT c.*, w.id AS workspace_id,
       coalesce(m.title, d.filename, s.title) AS source_title,
       coalesce(m.date, s.date, 0) AS source_date, d.status AS document_status
FROM knowledge_chunks c
LEFT JOIN meetings m ON c.meeting_id = m.id
LEFT JOIN knowledge_documents d ON c.document_id = d.id
LEFT JOIN coding_sessions s ON c.session_id = s.id
JOIN workspaces w ON w.id = coalesce(m.workspace_id, d.workspace_id, s.workspace_id)
WHERE num_nonnulls(c.meeting_id, c.document_id, c.session_id) = 1;

-- Cover writes from older binaries during the overlap too. Changing text
-- invalidates any outstanding lease. Cascades handle parent/chunk deletion.
CREATE FUNCTION queue_chunk_embeddings() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog, hivemind AS $$
BEGIN
    IF TG_OP = 'UPDATE' AND OLD.text = NEW.text THEN RETURN NEW; END IF;
    INSERT INTO embedding_jobs (chunk_id, model_id)
        SELECT NEW.id, id FROM embedding_models WHERE enqueue
    ON CONFLICT (chunk_id, model_id) DO UPDATE
        SET available_at = now(), attempts = 0, lease = NULL;
    RETURN NEW;
END
$$;

CREATE TRIGGER queue_chunk_embeddings
    AFTER INSERT OR UPDATE OF text ON knowledge_chunks
    FOR EACH ROW EXECUTE FUNCTION queue_chunk_embeddings();
