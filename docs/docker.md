# Docker : du développement à la production

Le serveur et sa base de données tournent dans des conteneurs. Les mêmes fichiers servent en
développement et en production, et **toutes les données restent dans le dossier du projet**,
sous `data/`.

| Conteneur | Rôle |
|---|---|
| `db` | PostgreSQL 17 |
| `server` | Serveur Epicube Hub : API, site web, outil de publication |
| `caddy` | Production uniquement : HTTPS automatique devant le serveur |

L'application (le launcher) est un programme de bureau : elle ne tourne pas dans Docker.

## Prérequis

[Docker](https://docs.docker.com/get-docker/) avec Docker Compose 2.24 ou plus récent.

## Configuration

```bash
cp .env.example .env
```

Puis remplacer `POSTGRES_PASSWORD`, `JWT_SECRET` et `ADMIN_TOKEN` dans `.env` par des valeurs
aléatoires (`openssl rand -hex 32`). Ce fichier est exclu de Git.

## Développement

```bash
docker compose up -d --build
```

Le serveur et le site répondent sur `http://127.0.0.1:8080`, depuis cette machine uniquement.
La première construction compile le serveur et prend quelques minutes.

```bash
docker compose logs -f server     # journal du serveur
docker compose down               # arrêter (les données sont conservées)
```

L'application se lance à part, depuis la racine du projet :

```bash
cargo run -p epicube-hub --release
```

Lancée ainsi, elle range ses données dans `data/client/` (voir `.cargo/config.toml`).

## Production

1. Copier le dossier du projet sur le serveur (ou `git clone`), puis créer `.env`.
2. Ajouter dans `.env` le nom de domaine, qui doit pointer vers la machine :

   ```
   HUB_DOMAIN=hub.exemple.fr
   ```

3. Ouvrir les ports 80 et 443, puis démarrer :

   ```bash
   docker compose -f compose.yml -f compose.prod.yml up -d --build
   ```

Caddy obtient et renouvelle le certificat HTTPS tout seul. Le serveur n'est plus exposé
directement : tout passe par `https://hub.exemple.fr`, l'adresse à indiquer dans l'application
(« Réglages du serveur » sur l'écran de connexion).

Mettre à jour après un changement de code :

```bash
git pull
docker compose -f compose.yml -f compose.prod.yml up -d --build
```

## Publier des jeux

L'outil de publication est dans le conteneur du serveur, déjà configuré :

```bash
docker compose exec server epicube-hub-publish game --slug mon-jeu --name "Mon Jeu" --description "Description"
docker compose exec server epicube-hub-publish github --slug mon-jeu --repo MonCompte/mon-jeu --executable mon-jeu
```

Voir [Publier un jeu](publier-un-jeu.md) pour le détail des commandes.

## Où sont les données

| Dossier | Contenu |
|---|---|
| `data/postgres/` | La base de données (comptes, jeux, bibliothèques) |
| `data/storage/` | Les fichiers envoyés au serveur, et la clé de signature des comptes (`cle-comptes`) |
| `data/caddy/` | Les certificats HTTPS (production) |
| `data/client/` | Les données de l'application lancée en développement |
| `.env` | Les secrets |

Sauvegarder ou déplacer le projet, c'est copier son dossier, conteneurs arrêtés
(`docker compose down`).

### Importer une base existante

Les fichiers `.sql` placés dans `docker/initdb/` sont chargés une seule fois, à la première
création de la base (quand `data/postgres/` n'existe pas encore) :

```bash
pg_dump --no-owner --no-privileges epicube_hub > docker/initdb/01-import.sql
docker compose up -d
```

### Exporter la base

```bash
docker compose exec db pg_dump -U epicube epicube_hub > sauvegarde.sql
```
