# Docker : serveur et site avec Supabase

Le serveur se connecte à un Supabase auto-hébergé existant. PostgreSQL et Auth résident dans
ce Supabase ; aucun second conteneur de base n’est créé par le Compose du Hub.

1. Préparer le rôle et le schéma comme décrit dans [supabase.md](supabase.md).
2. Copier `.env.example` en `.env` et renseigner la connexion, le service Auth, la clé publique
   anon, l’origine du site et un jeton de publication aléatoire.
3. Connecter le serveur au réseau Docker de Supabase (`SUPABASE_DOCKER_NETWORK`).
4. Démarrer avec `docker compose up -d --build`.

Le port de développement est `http://127.0.0.1:8080`. Les fichiers de jeux et la clé de signature
sont sous `data/storage/`. La base, les comptes et les sessions restent dans Supabase.

## HTTPS

Sur une machine directement exposée, renseigner `HUB_DOMAIN`, puis :

```sh
docker compose -f compose.yml -f compose.prod.yml up -d --build
```

Caddy assure alors HTTPS. Sur Epic‑01, le frontal HTTPS et le tunnel existants sont réutilisés,
avec [la configuration dédiée](deploiement-epic-01.md) ; ne pas ajouter un second frontal
sur les ports publics déjà occupés.

## Exploitation

```sh
docker compose ps
docker compose logs --tail=50 server
```

Sauvegarder PostgreSQL/Supabase ainsi que `data/storage/`, en particulier `cle-comptes`.
Ne pas supprimer les volumes pour mettre à jour une image. Les fichiers `.env`, tokens,
cookies et exports de données ne doivent jamais être ajoutés au dépôt.
