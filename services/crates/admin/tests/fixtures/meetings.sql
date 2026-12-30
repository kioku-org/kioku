CREATE TABLE IF NOT EXISTS kioku.meetings (
    id serial PRIMARY KEY,
    user_id integer NOT NULL,
    platform varchar(100) NOT NULL,
    platform_specific_id varchar(255),
    status varchar(50) NOT NULL,
    bot_container_id varchar(255),
    start_time timestamp,
    end_time timestamp,
    data jsonb NOT NULL DEFAULT '{}'::jsonb,
    created_at timestamp NOT NULL DEFAULT (now() AT TIME ZONE 'UTC'),
    updated_at timestamp NOT NULL DEFAULT (now() AT TIME ZONE 'UTC')
);

CREATE TABLE IF NOT EXISTS kioku.meeting_sessions (
    id serial PRIMARY KEY,
    meeting_id integer NOT NULL REFERENCES kioku.meetings(id),
    session_uid varchar NOT NULL,
    session_start_time timestamptz NOT NULL DEFAULT now(),
    UNIQUE (meeting_id, session_uid)
);

CREATE TABLE IF NOT EXISTS kioku.transcriptions (
    id serial PRIMARY KEY,
    meeting_id integer NOT NULL REFERENCES kioku.meetings(id),
    start_time double precision NOT NULL,
    end_time double precision NOT NULL,
    text text NOT NULL,
    speaker varchar(255),
    language varchar(10)
);
