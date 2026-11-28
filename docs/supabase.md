# Comptes et données dans Supabase

Le Hub utilise le Supabase auto-hébergé de l’opérateur. Les mots de passe, identités, e-mails
à confirmer, sessions et jetons de renouvellement sont gérés par **Supabase Auth / GoTrue**.
Le serveur ne hache plus les mots de passe et ne signe plus de sessions de connexion propres.
Les jetons de jeu Ed25519 restent distincts : ils sont délivrés uniquement à une identité
validée par Supabase et conservent son UUID.

## PostgreSQL

Créer un rôle LOGIN `epicube_hub` avec un mot de passe fort, puis exécuter
`docker/initdb/prepare-supabase.sql` en administrateur. Fournir sa connexion `DATABASE_URL`
au serveur. Il utilise le schéma privé `epicube_hub`, avec ses propres migrations SQLx.
Les profils portent exactement l’UUID `auth.users.id`, référencé par une clé étrangère.
Les rôles publics `anon` et `authenticated` n’accèdent pas directement aux tables privées.
Le rôle Hub n’a pas le droit de lire les mots de passe dans `auth.users`.

La colonne historique `users.password_hash` est conservée pour éviter une suppression
implicite de données anciennes ; elle est nullable et reste vide pour les comptes Supabase.
Une ancienne base Hub avec des comptes locaux nécessite une migration d’identités dédiée
avant utilisation de ces comptes ; les identifiants ne sont pas convertis par supposition.

## Auth et e-mails

- `SUPABASE_AUTH_URL` : service GoTrue interne, par exemple `http://supabase-auth:9999`,
  ou URL de passerelle se terminant par `/auth/v1`.
- `SUPABASE_ANON_KEY` : clé publique du projet utilisée par le serveur.
- `PUBLIC_SITE_URL` : origine publique du site.
- Activer les inscriptions e-mail, conserver la confirmation obligatoire et configurer SMTP.
- Ajouter `https://epicube.ch/connexion` aux redirections autorisées.
- Sur Epic‑01, `API_EXTERNAL_URL=https://epicube.ch` et le Hub relaie uniquement le lien public
  `/auth/v1/verify` vers GoTrue. Les données et l’administration Supabase restent privées.

L’inscription renvoie `verification_required=true` lorsque l’e-mail doit être confirmé.
La connexion accepte l’e-mail ou le pseudo du profil. Les changements d’e-mail attendent leur
confirmation, sans prétendre avoir déjà remplacé l’adresse. La récupération utilise le lien
signé émis par Supabase ; la réinitialisation exige une session vérifiée.

## Sessions et clients

Le site renouvelle les sessions et conserve les jetons de rotation. La déconnexion révoque
la session Supabase correspondante. Le client natif 0.1.4 conserve aussi le renouvellement,
renouvelle avant expiration, et utilise `https://epicube.ch` par défaut.
Les anciennes configurations laissées sur l’adresse locale par défaut sont migrées vers
`https://epicube.ch`, sans modifier les serveurs personnalisés ni les réglages de développement.
L’écran de connexion affiche l’adresse effectivement utilisée.
Les anciens clients peuvent se connecter à cette adresse mais leur session ne se renouvelle
pas automatiquement ; mettre le client à jour pour ce comportement.

Les clés de publication et de signature de jeux restent privées. Aucune clé `service_role`
n’est embarquée dans le site ou l’application.

Références : [configuration Auth auto-hébergé](https://supabase.com/docs/guides/self-hosting/auth/config),
[inscription](https://supabase.com/docs/reference/javascript/auth-signup),
[renouvellement](https://supabase.com/docs/reference/javascript/auth-refreshsession).
