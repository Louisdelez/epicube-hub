-- Bibliothèque de chaque compte : les jeux « obtenus » depuis la boutique.
CREATE TABLE library_entries (
    user_id  UUID NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    game_id  UUID NOT NULL REFERENCES games (id) ON DELETE CASCADE,
    added_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, game_id)
);
