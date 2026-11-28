-- Amis : une ligne par demande, de celui qui la fait vers celui qui la reçoit. Acceptée, elle fait
-- des deux comptes des amis ; ils peuvent alors rejoindre les parties privées l'un de l'autre.
CREATE TABLE friendships (
    requester  UUID NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    addressee  UUID NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    accepted   BOOLEAN NOT NULL DEFAULT false,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (requester, addressee),
    CHECK (requester <> addressee)
);
CREATE INDEX friendships_addressee_idx ON friendships (addressee);
-- Comme les autres tables : aucun accès par l'API de données de Supabase.
ALTER TABLE friendships ENABLE ROW LEVEL SECURITY;
REVOKE ALL ON friendships FROM anon, authenticated;
