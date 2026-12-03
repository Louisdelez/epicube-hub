# Déploiement Epic‑01 — 28 novembre 2026

Site public : **https://epicube.ch** ; `www.epicube.ch` redirige vers l’origine canonique.
Le frontal HTTPS existant est sur le VPS ; il relaie vers le serveur Rocky Linux 10.2,
32 Go de RAM, par WireGuard. Le certificat existant et son renouvellement sont conservés.

## Emplacements

- `/srv/epicube/epicube-hub/` : service, configurations privées, versions et stockage.
- `/srv/epicube/epicube-hub/config/server.env` : paramètres protégés, hors dépôt Git.
- `/srv/epicube/epicube-hub/data/storage` : archives et clé de signature des jeux.
- `epicube-hub.service` : démarrage automatique du conteneur.
- Supabase existant : PostgreSQL, base `postgres`, schéma `epicube_hub`, et service GoTrue.

Les modèles du déploiement sont dans `deploy/epic-01/`. L’image d’exécution ne contient pas
les outils de compilation. Les constructions sont temporaires et bornées ; l’exécution du
service est limitée à 1 CPU et 512 Mio, avec utilisateur dédié, disque racine en lecture seule
et capacités retirées.

## Sauvegarde et retour arrière

Les configurations Supabase et nginx d’origine ont été conservées avant modification.
Une sauvegarde ciblée `auth` / `epicube_hub` précède l’activation. Le stockage et la clé de jeux
sont ajoutés à la sauvegarde chiffrée existante ; son export PostgreSQL couvre les données Hub.
Les données temporaires de test et les artefacts de reconstruction sont exclus si inutiles.
Une restauration doit se faire en environnement isolé avant toute utilisation en production.

Pour une livraison ultérieure, qualifier la nouvelle image, conserver l’ancienne et le même
volume de stockage, puis remplacer uniquement l’image du service. Ne pas régénérer la clé
`cle-comptes` : elle garantit la continuité des jetons des jeux déjà distribués.

## Mettre à jour le serveur

Epic‑01 ne compile rien : l'image est construite sur un poste de travail, déposée sur la machine,
puis chargée par `deploy/epic-01/mettre-a-jour.sh`.

```bash
docker build --platform linux/amd64 -t epicube-hub-server:AAAAMMJJ-nom .
docker save epicube-hub-server:AAAAMMJJ-nom | gzip > epicube-hub-server-AAAAMMJJ-nom.tar.gz
scp epicube-hub-server-AAAAMMJJ-nom.tar.gz deploy/epic-01/mettre-a-jour.sh epic-01:
ssh -t epic-01 'sudo sh mettre-a-jour.sh epicube-hub-server-AAAAMMJJ-nom.tar.gz epicube-hub-server:AAAAMMJJ-nom'
```

Le script sauvegarde `compose.yml`, change l'image, redémarre `epicube-hub.service` et attend que
`/api/health` réponde. Sinon il remet l'ancienne image. Attention : si la nouvelle version a
appliqué une migration de base de données, l'ancienne refuse de démarrer tant que la ligne
correspondante reste dans `epicube_hub._sqlx_migrations` ; il faut alors la retirer à la main,
après avoir vérifié que la migration n'a rien détruit.

## Relais des parties

Les parties hébergées chez les joueurs passent par le relais du Hub (voir [parties.md](parties.md)).
Il lui faut trois réglages, à faire une fois :

1. Dans `/srv/epicube/epicube-hub/config/server.env`, l'adresse que les joueurs composent :

   ```text
   RELAY_PUBLIC=epicube.ch:25601
   ```

2. Dans `/srv/epicube/epicube-hub/compose.yml`, le port du relais sur l'interface WireGuard, à la
   suite des autres (`deploy/epic-01/compose.yml` en donne le modèle) :

   ```yaml
       ports:
         - "10.0.0.4:25601:25601"
   ```

3. Sur le frontal (le VPS), le renvoi du port TCP 25601 vers Epic‑01, et son ouverture dans le
   pare-feu. Avec nginx, dans le bloc `stream` :

   ```nginx
   server {
       listen 25601;
       proxy_pass 10.0.0.4:25601;
       proxy_connect_timeout 5s;
       proxy_timeout 1h;
   }
   ```

Puis `sudo systemctl restart epicube-hub` sur Epic‑01. Sans ces réglages, tout le reste fonctionne
(annuaire, amis, bibliothèque de mods), mais une partie hébergée derrière une box reste
injoignable. Le service est limité à 1 CPU et 512 Mio : à relever si beaucoup de parties passent
par le relais.

## Jeu dans le navigateur

L'image du serveur contient la version web des jeux (`jeux/`, voir `jeux/LISEZ-MOI.md`), servie à
l'adresse `/jouer`. Avant de bâtir l'image, y copier le dossier produit par le dépôt du jeu :

```bash
rm -rf jeux/epicube-craft && cp -R /Volumes/Dev/EpicubeCraft/dist/web jeux/epicube-craft
```

Deux réglages sont nécessaires **sur le frontal** (le VPS), dans le bloc `server` d'epicube.ch ;
`deploy/epic-01/epicube.ch.nginx.conf` en donne le modèle complet :

1. `location = /api/relay/ws` : la montée en WebSocket (`proxy_http_version 1.1`, en-têtes `Upgrade`
   et `Connection`, délais d'une heure). Sans lui, le jeu web s'affiche mais ne rejoint aucune partie.
2. `location /jouer` : la politique de sécurité du site, avec `'wasm-unsafe-eval'` en plus dans
   `script-src` (le jeu est en WebAssembly), `wss://epicube.ch` dans `connect-src`, et le micro
   autorisé pour le site lui-même (`microphone=(self)`, pour le chat vocal). Sans lui, le
   navigateur refuse de lancer le jeu.

Puis `sudo nginx -t && sudo systemctl reload nginx` sur le frontal. Le reste du site garde sa
politique stricte.

## Validation

Le compte rendu de validation est conservé sur le poste de déploiement, hors secrets.
Les contrôles incluent HTTPS, comptes réels Supabase avec identité synthétique, confirmation,
renouvellement, changements de mot de passe, récupération et déconnexion. Les tests créent
leurs liens de confirmation via l’API d’administration, sans envoyer d’e-mails à des tiers.
L’authentification SMTP est vérifiée séparément sans envoi de message.
