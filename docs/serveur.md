# Installer le serveur sans Docker

> La méthode recommandée est Docker : voir [docker.md](docker.md). Cette page décrit
> l'installation directe, avec Rust et PostgreSQL sur la machine.

Le serveur gère les comptes, le catalogue des jeux, la bibliothèque de chaque joueur et la
synchronisation avec GitHub. Il sert aussi le site web.

## Prérequis

- [Rust](https://rustup.rs) (version stable)
- Supabase auto-hébergé : PostgreSQL et Auth / GoTrue (voir [supabase.md](supabase.md))

## Installation

```bash
# Préparer le rôle et le schéma dans le PostgreSQL Supabase existant.
cp server/.env.example server/.env
cd server && cargo run --release
```

Les tables du schéma privé `epicube_hub` sont créées automatiquement au premier démarrage (migrations dans
`server/migrations/`). Le serveur lit `.env` dans le dossier d'où il est lancé.

## Configuration (`server/.env`)

| Variable | Rôle | Valeur par défaut |
|---|---|---|
| `DATABASE_URL` | Connexion PostgreSQL | *obligatoire* |
| `SUPABASE_AUTH_URL` | URL interne du service Auth ou passerelle `/auth/v1` | *obligatoire* |
| `SUPABASE_ANON_KEY` | Clé publique du projet Supabase | *obligatoire* |
| `PUBLIC_SITE_URL` | Origine publique et retour des confirmations | *obligatoire* |
| `ADMIN_TOKEN` | Jeton exigé pour publier, 8 caractères minimum | *obligatoire* |
| `BIND_ADDR` | Adresse d'écoute | `0.0.0.0:8080` |
| `STORAGE_DIR` | Dossier des archives envoyées au serveur | `./storage` |
| `GITHUB_SYNC_SECONDS` | Intervalle de relecture des releases GitHub (30 minimum) | `120` |
| `GITHUB_TOKEN` | Jeton GitHub, pour un dépôt privé ou un intervalle très court | *aucun* |

Générer des secrets :

```bash
openssl rand -hex 32
```

Ne publiez jamais `server/.env` : il est exclu de Git.

## Site web

Le site est servi à la même adresse que l'API :

| Page | Contenu |
|---|---|
| `/` | Bouton de téléchargement de l'application |
| `/connexion` | Connexion et création de compte |
| `/compte` | Adresse e-mail, mot de passe, déconnexion |

Les pages sont dans `web/` (HTML, CSS et JavaScript simples, sans outil de build). Elles sont
intégrées à l'exécutable du serveur : il faut le recompiler après une modification.

Le bouton de téléchargement pointe vers la dernière release GitHub du dépôt indiqué par
`GITHUB_REPO` dans `web/app.js`, avec le fichier correspondant au système du visiteur.

## Mise en production

- **HTTPS obligatoire.** Le serveur parle en HTTP simple : placez-le derrière un reverse proxy
  qui gère le certificat (Caddy, nginx…). Sans cela, mots de passe et jetons circulent en clair.
- Écoutez en local (`BIND_ADDR=127.0.0.1:8080`) et laissez le proxy exposer le service.
- Sauvegardez la base PostgreSQL et le dossier `STORAGE_DIR`.
- Il n'y a pas encore de limitation du nombre de tentatives de connexion : prévoyez-la au
  niveau du proxy.

Exemple minimal avec Caddy :

```
hub.exemple.fr {
    reverse_proxy 127.0.0.1:8080
}
```

Les joueurs indiquent alors `https://hub.exemple.fr` dans « Réglages du serveur », sur l'écran
de connexion de l'application.
