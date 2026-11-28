-- Messages entre amis. Ils sont gardés quatre-vingt-dix jours.
CREATE TABLE messages (
    id         BIGSERIAL PRIMARY KEY,
    sender     UUID NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    recipient  UUID NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    body       TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    read_at    TIMESTAMPTZ
);
CREATE INDEX messages_pair_idx ON messages (LEAST(sender, recipient), GREATEST(sender, recipient), id);
CREATE INDEX messages_unread_idx ON messages (recipient) WHERE read_at IS NULL;
-- Comme les autres tables : aucun accès par l'API de données de Supabase.
ALTER TABLE messages ENABLE ROW LEVEL SECURITY;
REVOKE ALL ON messages FROM anon, authenticated;
