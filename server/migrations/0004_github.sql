-- Jeux synchronisés avec les releases d'un dépôt GitHub.
ALTER TABLE games
    ADD COLUMN github_repo       TEXT,                       -- « propriétaire/dépôt »
    ADD COLUMN github_executable TEXT,                       -- exécutable (« .exe » ajouté sous Windows)
    ADD COLUMN github_etag       TEXT,
    ADD COLUMN github_synced_at  TIMESTAMPTZ,
    ADD COLUMN github_error      TEXT,
    -- Fichiers et dossiers du jeu à conserver lors d'une mise à jour (sauvegardes, réglages).
    ADD COLUMN preserve_paths    TEXT[] NOT NULL DEFAULT '{}';

-- Une version peut cibler une architecture précise et être hébergée ailleurs (GitHub).
ALTER TABLE game_versions
    ADD COLUMN arch         TEXT,                            -- NULL = toutes les architectures
    ADD COLUMN download_url TEXT;                            -- NULL = fichier stocké sur ce serveur

ALTER TABLE game_versions DROP CONSTRAINT game_versions_game_id_version_platform_key;
CREATE UNIQUE INDEX game_versions_unique
    ON game_versions (game_id, version, platform, (COALESCE(arch, '')));
