-- Bibliothèque de mods : les mods publiés pour un jeu, que les joueurs installent depuis le jeu.
CREATE TABLE mods (
    id          UUID PRIMARY KEY,
    game_id     UUID NOT NULL REFERENCES games (id) ON DELETE CASCADE,
    slug        TEXT NOT NULL,                 -- identifiant du mod (celui de son mod.json)
    name        TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    author      TEXT NOT NULL DEFAULT '',
    version     TEXT NOT NULL,
    file_path   TEXT NOT NULL,                 -- archive .zip, relative au stockage
    size_bytes  BIGINT NOT NULL,
    sha256      TEXT NOT NULL,
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (game_id, slug)
);
-- Comme les autres tables : aucun accès par l'API de données de Supabase.
ALTER TABLE mods ENABLE ROW LEVEL SECURITY;
REVOKE ALL ON mods FROM anon, authenticated;
