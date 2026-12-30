# Epicube Hub

Le lanceur des jeux Epicube : une application native pour installer ses jeux, les lancer et
les garder à jour, avec son serveur et son site web. Écrit en Rust, pour Windows, macOS et Linux.

## Télécharger

Les versions prêtes à l'emploi sont dans la
[dernière release](https://github.com/Louisdelez/epicube-hub/releases/latest).

| Système | Fichier | Installation |
|---|---|---|
| Windows 10 / 11 | `epicube-hub-windows-x86_64-setup.exe` | Double-cliquer : Epicube Hub s'installe et se lance |
| macOS 11 ou plus récent (Intel et Apple Silicon) | `epicube-hub-macos-universal.dmg` | Ouvrir, puis glisser Epicube Hub dans Applications |
| Linux (Debian, Ubuntu…) | `epicube-hub-linux-amd64.deb` | Double-cliquer, ou `sudo apt install ./epicube-hub-linux-amd64.deb` |

Les autres fichiers de la release sont les exécutables seuls : `epicube-hub-linux-x86_64`
convient aux autres distributions Linux (`chmod +x` puis lancer).

L'application n'est pas signée par un éditeur reconnu : au premier lancement, Windows affiche
« Windows a protégé votre ordinateur » (choisir *Informations complémentaires* puis *Exécuter
quand même*) et macOS demande une confirmation dans *Réglages Système › Confidentialité et
sécurité › Ouvrir quand même*.

Epicube Hub a besoin d'un serveur Epicube Hub pour fonctionner : son adresse se règle sur
l'écran de connexion (« Réglages du serveur »).

## Ce que fait Epicube Hub

- **Boutique et bibliothèque** : obtenir un jeu, l'installer, le lancer, le désinstaller.
- **Choix du disque** : un disque par défaut dans les Paramètres, et la question posée à chaque
  installation, avec la place libre de chacun.
- **Mises à jour** : chaque nouvelle version d'un jeu est proposée dès sa sortie, ou installée
  automatiquement si le joueur le souhaite. Les sauvegardes et réglages sont conservés.
- **Synchronisation avec GitHub** : un jeu lié à un dépôt GitHub suit ses releases tout seul.
- **Téléchargements vérifiés** : taille et empreinte SHA-256 contrôlées avant toute installation.
- **Gros jeux par morceaux** : pause, reprise après une coupure, mises à jour limitées à ce qui a
  changé, réparation des fichiers abîmés.
- **Un seul compte partout** : le même compte dans l'application, sur le site et dans les jeux,
  qui sont connectés automatiquement au lancement. Identités, mots de passe, confirmations et sessions gérés par Supabase Auth.
- **Bibliothèque de mods** : les mods publiés pour un jeu s'installent depuis le jeu lui-même.
- **Parties en ligne** : la liste de toutes les parties d'un jeu, un relais pour celles hébergées chez
  les joueurs (aucun port à ouvrir).
- **Amis** : une seule liste d'amis pour l'application et les jeux, avec demandes, présence en
  ligne et messages ; les amis rejoignent les parties privées.
- **Site web** : téléchargement de l'application, connexion et gestion du compte.
- **Panneau d'administration** : charge du serveur, joueurs, téléchargements, installations, parties
  en direct, jeux, rapports et modération, sur admin.epicube.ch.
- **Hub mobile** : la boutique des applications Epicube, installable (PWA) sur iPhone, Android et
  ordinateur, sur mobile.epicube.ch.
- **Mise à jour automatique de l'application** : chaque nouvelle release GitHub s'installe
  toute seule chez les joueurs.

## Démarrage rapide

Il faut [Docker](https://docs.docker.com/get-docker/) pour le serveur, et
[Rust](https://rustup.rs) pour l'application.

Le serveur utilise un Supabase auto-hébergé (PostgreSQL et Auth). Préparer son rôle et son schéma
avec [la procédure Supabase](docs/supabase.md), puis :

```bash
cp .env.example .env                   # renseigner Supabase et le jeton de publication
docker compose up -d --build           # serveur et site sur http://127.0.0.1:8080
EPICUBE_HUB_SERVER=http://127.0.0.1:8080 cargo run -p epicube-hub --release
```

Les identités et sessions résident dans Supabase Auth, les profils et bibliothèques dans le
schéma PostgreSQL `epicube_hub`, et les archives de jeux dans `data/storage/`. Le passage en production
(HTTPS automatique) est décrit dans [docs/docker.md](docs/docker.md).

## Documentation

- [Supabase : comptes et données](docs/supabase.md)
- [Déploiement Epic‑01 / epicube.ch](docs/deploiement-epic-01.md)
- [Docker : du développement à la production](docs/docker.md)
- [Installer le serveur sans Docker](docs/serveur.md)
- [Publier un jeu et le synchroniser avec GitHub](docs/publier-un-jeu.md)
- [Un seul compte, partout : brancher un jeu](docs/comptes.md)
- [Parties en ligne, relais et amis](docs/parties.md)
- [Rapports de plantage et de problème](docs/rapports.md)
- [Panneau d'administration (admin.epicube.ch)](docs/administration.md)
- [Hub mobile (mobile.epicube.ch)](docs/hub-mobile.md)
- [Développement, architecture et publication d'une version](docs/developpement.md)

## Organisation du projet

| Dossier | Rôle |
|---|---|
| `client/` | L'application : interface native rendue avec wgpu (egui / eframe). |
| `server/` | Le serveur HTTP (axum) : comptes, catalogue, bibliothèques, synchronisation GitHub, site web. |
| `web/` | Le site web : accueil et téléchargement, connexion, compte ; `web/admin/` : le panneau d'administration ; `web/mobile/` : le Hub mobile. |
| `publish/` | Outil en ligne de commande pour publier des jeux et des versions de l'application. |
| `shared/` | Types échangés entre l'application, le serveur et l'outil de publication. |

## Licence

[MIT](LICENSE)
