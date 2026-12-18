-- Panneau d'administration : rôles, suspension, activité des joueurs, événements des jeux,
-- mesures du serveur et journal des actions d'administration.

-- Rôles et suspension. Un compte suspendu ne peut plus se connecter ni lancer de jeu.
ALTER TABLE users
    ADD COLUMN is_admin         BOOLEAN NOT NULL DEFAULT false,
    ADD COLUMN suspended_at     TIMESTAMPTZ,
    ADD COLUMN suspended_reason TEXT NOT NULL DEFAULT '',
    ADD COLUMN last_seen_at     TIMESTAMPTZ;
CREATE INDEX users_created_idx ON users (created_at DESC);

-- Un jour d'activité par compte : joueurs actifs par jour, semaine, mois.
CREATE TABLE user_activity (
    user_id UUID NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    day     DATE NOT NULL,
    PRIMARY KEY (day, user_id)
);
CREATE INDEX user_activity_user_idx ON user_activity (user_id, day DESC);

-- Ce qui arrive aux jeux : téléchargement (servi par le Hub), installation, mise à jour,
-- désinstallation, lancement (signalés par l'application), mod téléchargé.
CREATE TABLE game_events (
    id         BIGSERIAL PRIMARY KEY,
    at         TIMESTAMPTZ NOT NULL DEFAULT now(),
    event      TEXT NOT NULL,
    game       TEXT NOT NULL,
    version    TEXT NOT NULL DEFAULT '',
    platform   TEXT NOT NULL DEFAULT '',
    arch       TEXT NOT NULL DEFAULT '',
    user_id    UUID REFERENCES users (id) ON DELETE SET NULL
);
CREATE INDEX game_events_at_idx ON game_events (at DESC);
CREATE INDEX game_events_game_idx ON game_events (game, event, at DESC);
CREATE INDEX game_events_user_idx ON game_events (user_id, at DESC);

-- Mesures prises chaque minute : charge de la machine, joueurs en ligne, parties, requêtes.
CREATE TABLE metric_samples (
    at             TIMESTAMPTZ PRIMARY KEY,
    cpu            REAL NOT NULL,
    mem_used       BIGINT NOT NULL,
    mem_total      BIGINT NOT NULL,
    load1          REAL NOT NULL,
    online         INTEGER NOT NULL,
    in_game        INTEGER NOT NULL,
    servers        INTEGER NOT NULL,
    server_players INTEGER NOT NULL,
    requests       INTEGER NOT NULL,
    errors         INTEGER NOT NULL,
    latency_ms     REAL NOT NULL
);

-- Ce que les administrateurs ont fait, et quand.
CREATE TABLE admin_log (
    id     BIGSERIAL PRIMARY KEY,
    at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    actor  TEXT NOT NULL,
    action TEXT NOT NULL,
    target TEXT NOT NULL DEFAULT '',
    detail TEXT NOT NULL DEFAULT ''
);
CREATE INDEX admin_log_at_idx ON admin_log (at DESC);

-- Comme les autres tables : aucun accès par l'API de données de Supabase.
ALTER TABLE user_activity ENABLE ROW LEVEL SECURITY;
ALTER TABLE game_events ENABLE ROW LEVEL SECURITY;
ALTER TABLE metric_samples ENABLE ROW LEVEL SECURITY;
ALTER TABLE admin_log ENABLE ROW LEVEL SECURITY;
REVOKE ALL ON user_activity, game_events, metric_samples, admin_log FROM anon, authenticated;
