-- Hub mobile (mobile.epicube.ch) : la boutique des applications Epicube à installer depuis le
-- navigateur (PWA), sur iPhone, Android et ordinateur.
ALTER TABLE games
    ADD COLUMN web_url  TEXT,                                -- version web installable (https://…)
    ADD COLUMN icon_url TEXT,                                -- icône affichée dans la boutique
    ADD COLUMN mobile   TEXT NOT NULL DEFAULT 'aucune'       -- état de la version mobile
        CHECK (mobile IN ('aucune', 'bientot', 'disponible'));

-- Epicube Craft a déjà son adresse web ; sa version navigateur est annoncée (« Coming soon »).
UPDATE games
   SET web_url = 'https://craft.epicube.ch/', icon_url = 'https://craft.epicube.ch/icone.png', mobile = 'bientot'
 WHERE slug = 'epicube-craft';
