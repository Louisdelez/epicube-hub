-- Les secrets et sessions appartiennent à Supabase Auth. users ne conserve qu'un profil Hub.
ALTER TABLE users ALTER COLUMN password_hash DROP NOT NULL;
ALTER TABLE users ADD CONSTRAINT users_supabase_auth_fk
    FOREIGN KEY (id) REFERENCES auth.users(id) ON DELETE CASCADE NOT VALID;
ALTER TABLE users ENABLE ROW LEVEL SECURITY;
ALTER TABLE games ENABLE ROW LEVEL SECURITY;
ALTER TABLE game_versions ENABLE ROW LEVEL SECURITY;
ALTER TABLE library_entries ENABLE ROW LEVEL SECURITY;
ALTER TABLE hub_releases ENABLE ROW LEVEL SECURITY;
-- Aucun accès Data API anon/authenticated : le serveur possède ce schéma privé.
REVOKE ALL ON ALL TABLES IN SCHEMA epicube_hub FROM anon, authenticated;
