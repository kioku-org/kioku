-- Expand first so a rolling deployment can still ingest from older writers.
-- Keep the original unique index for the old INSERT ... ON CONFLICT target.
ALTER TABLE users
    ADD COLUMN kioku_user_id integer,
    ADD COLUMN kioku_token_id integer,
    ADD COLUMN kioku_token text;
UPDATE users SET
    kioku_user_id = vexa_user_id,
    kioku_token_id = vexa_token_id,
    kioku_token = vexa_token
WHERE vexa_user_id IS NOT NULL OR vexa_token_id IS NOT NULL OR vexa_token IS NOT NULL;

CREATE FUNCTION sync_users_links() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'INSERT' THEN
        NEW.kioku_user_id := coalesce(NEW.kioku_user_id, NEW.vexa_user_id);
    ELSIF NEW.vexa_user_id IS DISTINCT FROM OLD.vexa_user_id
       AND NEW.kioku_user_id IS NOT DISTINCT FROM OLD.kioku_user_id THEN
        NEW.kioku_user_id := NEW.vexa_user_id;
    END IF;
    NEW.vexa_user_id := NEW.kioku_user_id;
    IF TG_OP = 'INSERT' THEN
        NEW.kioku_token_id := coalesce(NEW.kioku_token_id, NEW.vexa_token_id);
    ELSIF NEW.vexa_token_id IS DISTINCT FROM OLD.vexa_token_id
       AND NEW.kioku_token_id IS NOT DISTINCT FROM OLD.kioku_token_id THEN
        NEW.kioku_token_id := NEW.vexa_token_id;
    END IF;
    NEW.vexa_token_id := NEW.kioku_token_id;
    IF TG_OP = 'INSERT' THEN
        NEW.kioku_token := coalesce(NEW.kioku_token, NEW.vexa_token);
    ELSIF NEW.vexa_token IS DISTINCT FROM OLD.vexa_token
       AND NEW.kioku_token IS NOT DISTINCT FROM OLD.kioku_token THEN
        NEW.kioku_token := NEW.vexa_token;
    END IF;
    NEW.vexa_token := NEW.kioku_token;
    RETURN NEW;
END
$$;

CREATE TRIGGER sync_users_links BEFORE INSERT OR UPDATE ON users
    FOR EACH ROW EXECUTE FUNCTION sync_users_links();

ALTER TABLE meetings
    ADD COLUMN kioku_meeting_id integer,
    ADD COLUMN kioku_platform varchar(32),
    ADD COLUMN kioku_native_meeting_id varchar(255);
UPDATE meetings SET
    kioku_meeting_id = vexa_meeting_id,
    kioku_platform = vexa_platform,
    kioku_native_meeting_id = vexa_native_meeting_id
WHERE vexa_meeting_id IS NOT NULL OR vexa_platform IS NOT NULL OR vexa_native_meeting_id IS NOT NULL;

CREATE FUNCTION sync_meetings_links() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'INSERT' THEN
        NEW.kioku_meeting_id := coalesce(NEW.kioku_meeting_id, NEW.vexa_meeting_id);
    ELSIF NEW.vexa_meeting_id IS DISTINCT FROM OLD.vexa_meeting_id
       AND NEW.kioku_meeting_id IS NOT DISTINCT FROM OLD.kioku_meeting_id THEN
        NEW.kioku_meeting_id := NEW.vexa_meeting_id;
    END IF;
    NEW.vexa_meeting_id := NEW.kioku_meeting_id;
    IF TG_OP = 'INSERT' THEN
        NEW.kioku_platform := coalesce(NEW.kioku_platform, NEW.vexa_platform);
    ELSIF NEW.vexa_platform IS DISTINCT FROM OLD.vexa_platform
       AND NEW.kioku_platform IS NOT DISTINCT FROM OLD.kioku_platform THEN
        NEW.kioku_platform := NEW.vexa_platform;
    END IF;
    NEW.vexa_platform := NEW.kioku_platform;
    IF TG_OP = 'INSERT' THEN
        NEW.kioku_native_meeting_id := coalesce(NEW.kioku_native_meeting_id, NEW.vexa_native_meeting_id);
    ELSIF NEW.vexa_native_meeting_id IS DISTINCT FROM OLD.vexa_native_meeting_id
       AND NEW.kioku_native_meeting_id IS NOT DISTINCT FROM OLD.kioku_native_meeting_id THEN
        NEW.kioku_native_meeting_id := NEW.vexa_native_meeting_id;
    END IF;
    NEW.vexa_native_meeting_id := NEW.kioku_native_meeting_id;
    RETURN NEW;
END
$$;

CREATE TRIGGER sync_meetings_links BEFORE INSERT OR UPDATE ON meetings
    FOR EACH ROW EXECUTE FUNCTION sync_meetings_links();

CREATE UNIQUE INDEX idx_meetings_workspace_kioku_meeting
    ON meetings (workspace_id, kioku_meeting_id)
    WHERE kioku_meeting_id IS NOT NULL;
