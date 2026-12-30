-- Upgrade only after draining the old writers. Preserve table and sequence ownership.
DO $$
BEGIN
 IF to_regnamespace('kioku') IS NULL AND to_regnamespace('vexa') IS NOT NULL THEN
   ALTER SCHEMA vexa RENAME TO kioku;
 ELSIF to_regnamespace('kioku') IS NOT NULL AND to_regclass('kioku.meetings') IS NOT NULL THEN
   RAISE EXCEPTION 'Conflicting meeting schemas. Reconcile before cutover.';
 END IF;
END $$;
CREATE SCHEMA IF NOT EXISTS kioku;
CREATE TABLE IF NOT EXISTS kioku.meetings(
 id serial PRIMARY KEY, user_id integer NOT NULL, platform varchar(100) NOT NULL,
 platform_specific_id varchar(255), status varchar(50) NOT NULL DEFAULT 'requested',
 bot_container_id varchar(255), start_time timestamp, end_time timestamp,
 data jsonb NOT NULL DEFAULT '{}', created_at timestamp DEFAULT now(), updated_at timestamp DEFAULT now()
);
CREATE INDEX IF NOT EXISTS ix_meeting_user_platform_native_id_created_at
 ON kioku.meetings(user_id,platform,platform_specific_id,created_at);
CREATE TABLE IF NOT EXISTS kioku.meeting_sessions(
 id serial PRIMARY KEY, meeting_id integer REFERENCES kioku.meetings NOT NULL,
 session_uid text NOT NULL, session_start_time timestamptz NOT NULL DEFAULT now(),
 UNIQUE(meeting_id,session_uid)
);
CREATE TABLE IF NOT EXISTS kioku.transcriptions(
 id serial PRIMARY KEY, meeting_id integer REFERENCES kioku.meetings NOT NULL,
 start_time double precision NOT NULL,end_time double precision NOT NULL,
 text text NOT NULL,speaker varchar(255),language varchar(10),
 created_at timestamp DEFAULT now(),session_uid text,segment_id text
);
CREATE UNIQUE INDEX IF NOT EXISTS ix_transcription_meeting_segment
 ON kioku.transcriptions(meeting_id,segment_id) WHERE segment_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS ix_transcription_meeting_start ON kioku.transcriptions(meeting_id,start_time);
CREATE TABLE IF NOT EXISTS kioku.bot_jobs(
 meeting_id integer PRIMARY KEY REFERENCES kioku.meetings ON DELETE CASCADE,
 name text UNIQUE NOT NULL,connection_id text UNIQUE NOT NULL,config jsonb NOT NULL,
 state text NOT NULL DEFAULT 'queued' CHECK(state IN ('queued','starting','running','stopping','done')),
 due_at timestamptz NOT NULL DEFAULT now(),lease uuid,attempts integer NOT NULL DEFAULT 0,
 requested_at timestamptz NOT NULL DEFAULT now(),started_at timestamptz,
 instance_id text,callback_hash bytea,bootstrapped_at timestamptz
);
CREATE INDEX IF NOT EXISTS bot_jobs_due ON kioku.bot_jobs(due_at) WHERE state <> 'done';
