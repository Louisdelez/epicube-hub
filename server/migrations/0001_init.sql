CREATE TABLE users (
    id            UUID PRIMARY KEY,
    username      TEXT NOT NULL,
    email         TEXT NOT NULL,
    password_hash TEXT NOT NULL,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX users_username_key ON users (lower(username));
CREATE UNIQUE INDEX users_email_key ON users (lower(email));

CREATE TABLE games (
    id          UUID PRIMARY KEY,
    slug        TEXT NOT NULL UNIQUE,
    name        TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE game_versions (
    id         UUID PRIMARY KEY,
    game_id    UUID NOT NULL REFERENCES games (id) ON DELETE CASCADE,
    version    TEXT NOT NULL,
    platform   TEXT NOT NULL,
    executable TEXT NOT NULL,
    changelog  TEXT NOT NULL DEFAULT '',
    file_path  TEXT NOT NULL,
    size_bytes BIGINT NOT NULL,
    sha256     TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (game_id, version, platform)
);
CREATE INDEX game_versions_latest_idx ON game_versions (game_id, platform, created_at DESC);

CREATE TABLE launcher_releases (
    id         UUID PRIMARY KEY,
    version    TEXT NOT NULL,
    platform   TEXT NOT NULL,
    notes      TEXT NOT NULL DEFAULT '',
    file_path  TEXT NOT NULL,
    size_bytes BIGINT NOT NULL,
    sha256     TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (version, platform)
);
