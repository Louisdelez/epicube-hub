-- Bibliothèque de skins : chaque joueur peut y publier les siens, tout le monde peut les prendre.
CREATE TABLE skins (
    id         UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    owner      UUID NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name       TEXT NOT NULL,
    png        BYTEA NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX skins_recent_idx ON skins (created_at DESC);
CREATE INDEX skins_owner_idx ON skins (owner);
-- Comme les autres tables : aucun accès par l'API de données de Supabase.
ALTER TABLE skins ENABLE ROW LEVEL SECURITY;
REVOKE ALL ON skins FROM anon, authenticated;
