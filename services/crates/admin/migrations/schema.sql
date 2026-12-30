CREATE SCHEMA IF NOT EXISTS kioku;

CREATE TABLE IF NOT EXISTS kioku.users (
    id serial PRIMARY KEY,
    email varchar(255) NOT NULL UNIQUE,
    name varchar(100),
    image_url text,
    created_at timestamp DEFAULT (now() AT TIME ZONE 'UTC'),
    max_concurrent_bots integer NOT NULL DEFAULT 1,
    tier varchar(16) NOT NULL DEFAULT 'free',
    data jsonb NOT NULL DEFAULT '{}'::jsonb
);

ALTER TABLE kioku.users
    ADD COLUMN IF NOT EXISTS max_concurrent_bots integer NOT NULL DEFAULT 1,
    ADD COLUMN IF NOT EXISTS tier varchar(16) NOT NULL DEFAULT 'free',
    ADD COLUMN IF NOT EXISTS data jsonb NOT NULL DEFAULT '{}'::jsonb;

CREATE TABLE IF NOT EXISTS kioku.api_tokens (
    id serial PRIMARY KEY,
    token varchar(255) NOT NULL UNIQUE,
    user_id integer NOT NULL REFERENCES kioku.users(id),
    scopes text[] NOT NULL DEFAULT '{}'::text[],
    name varchar(255),
    created_at timestamp DEFAULT (now() AT TIME ZONE 'UTC'),
    last_used_at timestamp,
    expires_at timestamp
);

ALTER TABLE kioku.api_tokens
    ADD COLUMN IF NOT EXISTS scopes text[] NOT NULL DEFAULT '{}'::text[],
    ADD COLUMN IF NOT EXISTS name varchar(255),
    ADD COLUMN IF NOT EXISTS last_used_at timestamp,
    ADD COLUMN IF NOT EXISTS expires_at timestamp;

CREATE INDEX IF NOT EXISTS ix_api_tokens_user_id ON kioku.api_tokens (user_id);

UPDATE kioku.users SET created_at = now() AT TIME ZONE 'UTC' WHERE created_at IS NULL;
UPDATE kioku.api_tokens SET created_at = now() AT TIME ZONE 'UTC' WHERE created_at IS NULL;

UPDATE kioku.api_tokens AS token_record
SET scopes = CASE
    WHEN scopes && ARRAY['bot', 'browser', 'tx']::text[] THEN ARRAY(
        SELECT valid_scope FROM unnest(ARRAY['bot', 'browser', 'tx']::text[]) AS valid_scope
        WHERE valid_scope = ANY(token_record.scopes)
    )
    WHEN token ~ '^(vxa|kioku)_(bot|browser|tx)_.+$' THEN ARRAY[split_part(token, '_', 2)]
    ELSE ARRAY['bot', 'browser', 'tx']::text[]
END
WHERE scopes IS NULL OR cardinality(scopes) = 0 OR scopes && ARRAY['user', 'admin']::text[];
