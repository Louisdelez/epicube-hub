# Développement

## Architecture

```
application (client/)  ──┐
site web (web/)        ──┼──>  serveur (server/)  ──>  PostgreSQL
outil de publication   ──┘            │
(publish/)                            └──>  API GitHub (releases des jeux liés)
```

- **`client/`** — l'application. Interface en egui / eframe, rendue avec wgpu. Les opérations
  longues (réseau, décompression) tournent dans un runtime tokio et renvoient des événements
  à l'interface.
  - `app.rs` : état et interface ; `api.rs` : client HTTP ; `installer.rs` : téléchargement
    vérifié, installation, lancement, mise à jour de l'application ; `chunks.rs` : installation,
    mise à jour et réparation des gros jeux par morceaux ; `disks.rs` : disques où installer ;
    `config.rs` : fichiers locaux.
- **`server/`** — serveur axum.
  - `auth.rs` : comptes et sessions ; `games.rs` : catalogue, bibliothèques, téléchargements ;
    `admin.rs` : publication ; `github.rs` : synchronisation des releases ; `web.rs` : site.
- **`shared/`** — types sérialisés communs.
- **`publish/`** — outil en ligne de commande.

## Compiler et lancer

```bash
cargo build --workspace
cargo run -p epicube-hub            # l'application
cd server && cargo run              # le serveur (lit server/.env)
```

Variables utiles pour l'application :

| Variable | Rôle |
|---|---|
| `EPICUBE_HUB_SERVER` | Adresse du serveur proposée par défaut |
| `EPICUBE_HUB_DATA_DIR` | Dossier de données (session, réglages, jeux installés) |

### Disques d'installation

Chaque disque a un seul dossier de jeux : celui de l'application (`games/` dans ses données) sur le
disque où elle se trouve, `JeuxEpicube/` à la racine des autres (dans le dossier du joueur sur le
disque système). Le disque par défaut se règle dans les Paramètres (`default_library`), et l'application demande
le disque à chaque première installation. Les mises à jour se font là où le jeu est déjà.

- L'archive se télécharge et se décompresse sur le disque choisi.
- `installed.json` retient le dossier de chaque jeu. Un jeu sur un disque débranché reste connu.
- Les sauvegardes gardées par une désinstallation suivent le jeu si on le réinstalle ailleurs.

Pour essayer sur un vrai disque : `EPICUBE_HUB_DISQUE_ESSAI=/Volumes/CLE cargo test -p epicube-hub disk`.

Sous Linux, la compilation demande quelques bibliothèques système :

```bash
sudo apt-get install -y libxkbcommon-dev libwayland-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev
```

## API du serveur

Les routes marquées *session* exigent l'en-tête `Authorization: Bearer <jeton>` ; celles
marquées *admin* exigent `x-admin-token`.

| Méthode | Route | Accès | Rôle |
|---|---|---|---|
| POST | `/api/auth/register` | public | Créer un compte |
| POST | `/api/auth/login` | public | Se connecter |
| GET | `/api/auth/me` | session | Compte connecté |
| POST | `/api/auth/password` | session | Changer de mot de passe |
| POST | `/api/auth/email` | session | Changer d'adresse e-mail |
| POST | `/api/auth/game-token` | session | Jeton de jeu pour le compte connecté |
| GET | `/api/auth/service-key` | public | Clé publique qui vérifie les jetons de jeu |
| GET | `/api/games?platform=&arch=` | session | Catalogue, avec la dernière version par système |
| POST / DELETE | `/api/library/{slug}` | session | Ajouter ou retirer un jeu de sa bibliothèque |
| GET | `/api/games/{slug}/download` | session | Télécharger un jeu de sa bibliothèque |
| GET | `/api/hub/latest?platform=` | public | Dernière version de l'application |
| GET | `/api/hub/download?platform=` | public | Exécutable de l'application |
| POST | `/api/admin/games` | admin | Créer ou modifier un jeu |
| DELETE | `/api/admin/games/{slug}` | admin | Supprimer un jeu |
| POST | `/api/admin/games/{slug}/versions` | admin | Envoyer une version |
| POST | `/api/admin/games/{slug}/github` | admin | Lier un jeu à un dépôt GitHub |
| POST | `/api/admin/hub` | admin | Envoyer une version de l'application |

## Publier une version de l'application

1. Augmenter `version` dans `client/Cargo.toml`, puis valider le changement.
2. Poser une étiquette et l'envoyer :

   ```bash
   git tag v0.2.0
   git push origin main v0.2.0
   ```

3. GitHub Actions (`.github/workflows/build.yml`) compile l'application et attache à la
   release un installateur par système, plus les exécutables seuls :

   | Fichier | Rôle |
   |---|---|
   | `epicube-hub-windows-x86_64-setup.exe` | Installateur Windows (Inno Setup, `packaging/windows/`) |
   | `epicube-hub-macos-universal.dmg` | Image disque macOS, application Intel + Apple Silicon |
   | `epicube-hub-linux-amd64.deb` | Paquet Debian / Ubuntu (`packaging/linux/`) |
   | `epicube-hub-windows-x86_64.exe`, `epicube-hub-macos-universal`, `epicube-hub-linux-x86_64` | Exécutables seuls |

   Le bouton de téléchargement du site pointe automatiquement vers l'installateur de cette
   nouvelle release.

### Mise à jour automatique des applications déjà installées

Rien d'autre à faire : publier la release suffit.

- Au démarrage, puis toutes les 30 minutes, chaque application lit la dernière release du
  dépôt GitHub (`GITHUB_REPO` dans `client/src/main.rs`). Si une version plus récente existe,
  elle télécharge l'exécutable de son système, vérifie son empreinte SHA-256, se remplace et
  redémarre, sans rien demander.
- La mise à jour attend qu'aucun jeu ne tourne et qu'aucune installation ne soit en cours.
- Si une mise à jour automatique échoue, elle n'est pas retentée en boucle : le bouton
  « Mettre à jour » reste proposé.
- Une application installée par le paquet `.deb` ne peut pas se remplacer elle-même : son
  bouton de mise à jour ouvre la page de téléchargement.
- Le numéro de `client/Cargo.toml` doit correspondre à l'étiquette de la release.

Le serveur suit lui aussi ces releases (`HUB_GITHUB_REPO`), pour les applications qui ne
peuvent pas joindre GitHub et pour les versions antérieures à la 0.1.3, qui interrogent le
serveur. La commande `epicube-hub-publish hub` reste disponible pour publier un exécutable à
la main.
