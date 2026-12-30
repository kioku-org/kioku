WITH candidates AS MATERIALIZED (
    SELECT c.id, e.embedding
    FROM knowledge_sources c
    JOIN chunk_embeddings e ON e.chunk_id = c.id
    WHERE c.workspace_id = $1 AND e.model_id = $2
      AND e.content_hash = sha256(convert_to(c.text, 'UTF8'))
), ranked AS (
    SELECT id, embedding OPERATOR(public.<=>) $3::real[]::public.vector AS distance
    FROM candidates ORDER BY distance, id LIMIT $4
)
SELECT jsonb_strip_nulls(jsonb_build_object(
    'text', c.text, 'chunk_type', c.chunk_type, 'score', 1 - r.distance,
    'speaker', c.speaker, 'timestamp', coalesce(c.timestamp, (c.metadata->>'timestamp')::bigint),
    'meeting_id', c.meeting_id, 'document_id', c.document_id, 'session_id', c.session_id,
    'document_name', CASE WHEN c.document_id IS NOT NULL THEN c.source_title END,
    'metadata', (c.metadata - ARRAY['meeting_id','document_id','document_name','session_id','workspace_id'])
        || jsonb_build_object(
            'workspace_id', c.workspace_id, 'meeting_id', c.meeting_id, 'document_id', c.document_id,
            'document_name', CASE WHEN c.document_id IS NOT NULL THEN c.source_title END,
            'session_id', c.session_id, 'chunk_type', c.chunk_type)
)) AS chunk,
jsonb_strip_nulls(jsonb_build_object(
    'id', coalesce(c.meeting_id, c.document_id, c.session_id),
    'title', c.source_title, 'date', c.source_date, 'status', c.document_status
)) AS meeting, 1 - r.distance AS score
FROM ranked r JOIN knowledge_sources c ON c.id = r.id
WHERE c.workspace_id = $1 ORDER BY r.distance, r.id
