-- À exécuter avec un administrateur Supabase après création du rôle LOGIN epicube_hub
-- et de son mot de passe aléatoire, conservé hors Git.
CREATE SCHEMA IF NOT EXISTS epicube_hub AUTHORIZATION epicube_hub;
GRANT CONNECT ON DATABASE postgres TO epicube_hub;
GRANT USAGE ON SCHEMA auth TO epicube_hub;
GRANT REFERENCES(id) ON auth.users TO epicube_hub;
ALTER ROLE epicube_hub SET search_path = epicube_hub, public;
