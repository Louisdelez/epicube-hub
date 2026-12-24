# Publier un jeu

Tout passe par l'outil `epicube-hub-publish`. Il lui faut l'adresse du serveur et le jeton
d'administration (`ADMIN_TOKEN` de `server/.env`) :

```bash
export EPICUBE_HUB_SERVER=http://127.0.0.1:8080
export ADMIN_TOKEN=...
```

## 1. Créer la fiche du jeu

```bash
cargo run -p epicube-hub-publish -- game --slug mon-jeu --name "Mon Jeu" --description "Description du jeu"
```

`--slug` est l'identifiant du jeu (minuscules, chiffres, tirets). Relancer la commande modifie
le nom et la description.

## 2a. Jeu hébergé sur GitHub (recommandé)

Si le jeu publie ses versions dans les *releases* d'un dépôt GitHub, il suffit de le lier une
fois. Epicube Hub suit ensuite le dépôt tout seul.

```bash
cargo run -p epicube-hub-publish -- github --slug mon-jeu --repo MonCompte/mon-jeu \
    --executable mon-jeu --preserve saves --preserve reglages.cfg
```

| Option | Rôle |
|---|---|
| `--repo` | Dépôt GitHub, sous la forme `propriétaire/dépôt` |
| `--executable` | Nom de l'exécutable dans les archives, sans `.exe` (ajouté sous Windows) |
| `--preserve` | Fichier ou dossier à la racine du jeu, à conserver lors des mises à jour (répétable) |

Fonctionnement :

- Le serveur relit la dernière release publiée toutes les `GITHUB_SYNC_SECONDS` secondes. Les
  brouillons et les pré-releases sont ignorés.
- Chaque archive de la release est associée à un système et une architecture d'après son nom :
  `windows`, `macos` ou `linux`, et `x86_64` ou `arm64`. Formats reconnus : `.zip`, `.tar.gz`.
  Exemple : `mon-jeu-windows-x86_64.zip`, `mon-jeu-macos-arm64.tar.gz`.
- Le numéro de version est l'étiquette de la release sans le « v » (`v1.2.0` → `1.2.0`). Les
  notes de la release servent de notes de version.
- Les archives restent sur GitHub : l'application les télécharge directement et vérifie leur
  empreinte SHA-256.
- Une archive qui ne contient qu'un dossier racine est installée sans ce dossier.
- Dépôt privé : renseigner `GITHUB_TOKEN` dans `server/.env`.

Publier une nouvelle release sur GitHub suffit donc à proposer la mise à jour aux joueurs.

## 2b. Gros jeu, publié par morceaux

GitHub refuse les fichiers de 2 Gio et plus, et une archive unique se retélécharge en entier à
chaque mise à jour. Un gros jeu se publie donc en morceaux d'environ 1 Mio, réunis dans des
« paquets ». L'application ne télécharge que les morceaux absents du disque, reprend après une
coupure, et sait réparer un jeu abîmé.

Le jeu se lie au dépôt comme en 2a, et le serveur n'a rien à savoir de plus : la release contient
une petite archive `mon-jeu-windows-x86_64.zip`, qui ne renferme qu'un fichier `morceaux.json`. Dès
que l'application trouve ce fichier à la racine de l'archive, elle installe par morceaux.

La release contient donc :

| Fichier | Contenu |
|---|---|
| `mon-jeu-windows-x86_64.zip` | `morceaux.json`, la liste de tout le jeu |
| `mon-jeu-1.2.0-01.morceaux`, `-02`… | Les morceaux nouveaux de cette version |

```json
{ "format": "epicube-morceaux/1", "version": "1.2.0", "executable": "MonJeu.exe", "taille": 9000000000,
  "paquets": [ { "url": "https://github.com/MonCompte/mon-jeu/releases/download/v1.2.0/mon-jeu-1.2.0-01.morceaux", "taille": 1900000000 } ],
  "morceaux": [ ["<sha256>", 0, 0, 1048576] ],
  "fichiers": [ { "chemin": "MonJeu/Content/x.ucas", "taille": 1048576, "sha256": "<sha256>", "morceaux": [0] } ] }
```

- Un morceau s'écrit : empreinte, numéro du paquet, position dans le paquet, taille (16 Mio au plus).
- Un fichier est la suite de ses morceaux, dans l'ordre. Deux fichiers peuvent citer le même morceau.
- **Ne supprimez jamais une ancienne release** : une version récente cite les paquets des versions
  d'avant pour tout ce qui n'a pas changé.
- `version` doit être l'étiquette de la release sans le « v », sinon l'installation est refusée.
- Toutes les adresses doivent commencer par `https://github.com/`.
- Joignez les paquets **avant** l'archive, ou publiez la release une fois complète : l'archive est ce
  que les joueurs voient.
- L'application doit être en version 0.1.13 ou plus récente.

Ce que fait l'application :

- elle construit la nouvelle version à côté (fichiers `.neuf`) et ne remplace le jeu qu'à la fin ; il
  faut donc, le temps de la mise à jour, la place des fichiers qui changent ;
- elle ne touche jamais à un fichier qui n'est dans aucune liste (sauvegardes, mods ajoutés), et ne
  remplace ni n'efface rien de ce qui est déclaré à conserver ;
- elle garde son état dans le dossier `.epicube` du jeu.

## 2c. Jeu envoyé au serveur

```bash
cargo run -p epicube-hub-publish -- version --slug mon-jeu --version 1.0.0 \
    --platform windows --executable MonJeu.exe --dir chemin/vers/le/build \
    --changelog "Première version"
```

- `--platform` : `windows`, `macos` ou `linux` (par défaut, la machine courante). Publiez une
  archive par système.
- `--executable` : chemin de l'exécutable, relatif au dossier (sur macOS, un bundle
  `MonJeu.app` fonctionne aussi).
- `--dir` : dossier du jeu, compressé puis envoyé. `--zip` accepte une archive déjà prête.
- Pour mettre le jeu à jour, publiez un nouveau numéro de version.

## Sauvegardes des joueurs

Une mise à jour remplace tout le dossier du jeu, sauf les éléments déclarés avec `--preserve`.
Si le jeu enregistre ses sauvegardes dans son propre dossier, déclarez-les ; sinon elles
seraient effacées à chaque mise à jour. À la désinstallation, ces éléments sont conservés,
sauf si le joueur demande à tout supprimer.

Pour un jeu publié par morceaux, une mise à jour ne touche de toute façon qu'aux fichiers de sa
liste : `--preserve` protège alors les fichiers livrés avec le jeu que le joueur modifie, et les
sauvegardes à la désinstallation.

## Supprimer un jeu

```bash
cargo run -p epicube-hub-publish -- delete-game --slug mon-jeu
```

Le jeu disparaît de la boutique et des bibliothèques. Les copies déjà installées chez les
joueurs ne sont pas supprimées.

## Publier un mod

Chaque jeu a sa bibliothèque de mods, que les joueurs consultent depuis le jeu
(dans Epicube Craft : **Paramètres → Mods**). Un mod se publie depuis son dossier (celui qui
contient `mod.json`) ou son archive `.zip` :

```bash
epicube-hub-publish mod chemin/vers/mon-mod              # pour Epicube Craft
epicube-hub-publish mod --game autre-jeu mon-mod.zip
epicube-hub-publish delete-mod mon-mod                   # le retire de la bibliothèque
```

Publier à nouveau le même mod avec une autre version le met à jour. La liste et le
téléchargement des mods sont publics :

| Route | Rôle |
|---|---|
| `GET /api/games/{jeu}/mods` | liste des mods : identifiant, nom, description, auteur, version, taille, empreinte |
| `GET /api/games/{jeu}/mods/{mod}/download` | archive du mod |

Le lanceur donne au jeu l'adresse du serveur (variable `EPICUBE_HUB`) et conserve son dossier
`mods` lors des mises à jour. L'écriture d'un mod est décrite dans la
[documentation d'Epicube Craft](https://github.com/Louisdelez/epicube-craft/blob/main/docs/mods.md).

