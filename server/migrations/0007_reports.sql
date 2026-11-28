-- Rapports envoyés par l'application : plantage d'un jeu, ou problème signalé par le joueur.
CREATE TABLE reports (
    id           UUID PRIMARY KEY,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    status       TEXT NOT NULL DEFAULT 'ouvert',
    -- Le rapport survit à la suppression du compte, sans son auteur.
    user_id      UUID REFERENCES users (id) ON DELETE SET NULL,
    game         TEXT NOT NULL,
    game_version TEXT NOT NULL DEFAULT '',
    kind         TEXT NOT NULL,
    hub_version  TEXT NOT NULL DEFAULT '',
    platform     TEXT NOT NULL DEFAULT '',
    arch         TEXT NOT NULL DEFAULT '',
    exit_code    TEXT NOT NULL DEFAULT '',
    message      TEXT NOT NULL DEFAULT '',
    crash        TEXT NOT NULL DEFAULT '',
    log          TEXT NOT NULL DEFAULT ''
);
CREATE INDEX reports_recent_idx ON reports (created_at DESC);
CREATE INDEX reports_user_idx ON reports (user_id, created_at DESC);
-- Comme les autres tables : aucun accès par l'API de données de Supabase.
ALTER TABLE reports ENABLE ROW LEVEL SECURITY;
REVOKE ALL ON reports FROM anon, authenticated;
