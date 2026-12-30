# Hub mobile

Le Hub mobile est la boutique des applications Epicube : une application web installable (PWA)
qui s'installe depuis le navigateur sur **iPhone / iPad**, **Android** et **ordinateur** (Windows,
macOS, Linux), sans App Store ni Play Store. Elle est servie par le serveur Hub lui-même : à la racine
de **mobile.epicube.ch**, et sous `/mobile/` sur toute autre adresse du serveur (en développement :
http://127.0.0.1:8080/mobile/). Sur epicube.ch, `/mobile` renvoie vers mobile.epicube.ch, et l'accueil
a une rubrique « Hub mobile ».

## Ce qu'on y trouve

| Section | Contenu |
|---|---|
| Store | Les jeux, rangés par état : « Sur mobile » (version web prête), « Bientôt sur mobile », « Sur ordinateur » (avec Epicube Hub) ; un jeu à la une ; Epicube Hub pour ordinateur. |
| Rechercher | Recherche dans les noms et les descriptions. |
| Installer | La marche à suivre pour installer le Hub mobile, selon l'appareil (détecté) et le navigateur ; bouton d'installation direct quand le navigateur le permet (Android, Chrome, Edge). |
| Plus | Compte Epicube, Epicube Hub pour ordinateur, Epicube Craft, code source, actualisation. |
| Fiche d'un jeu | Icône, état, « Ouvrir » (version web), comment l'installer, où y jouer (iPhone, Android, navigateur PC, Windows, macOS, Linux), version, joueurs en jeu, code source. |

## Mettre un jeu sur le Hub mobile

Chaque jeu a trois réglages, dans le panneau d'administration (**Jeux → le jeu → Modifier**) :

- **Hub mobile** : « Pas de version mobile », « Bientôt sur mobile » ou « Disponible sur mobile » ;
- **Version web installable** : l'adresse https:// de la PWA du jeu (sa propre adresse, par exemple
  craft.epicube.ch) : « Ouvrir » y mène, et le jeu s'y installe avec sa propre icône ;
- **Icône** : une image carrée en https:// (sinon, les initiales du jeu).

Un jeu « disponible » sans adresse web est montré comme « bientôt ». La PWA d'un jeu vit dans le dépôt
du jeu, pas ici : le Hub mobile n'en est que la vitrine.

Au départ (migration `0013_hub_mobile.sql`), Epicube Craft est « bientôt sur mobile », avec
craft.epicube.ch et son icône.

## Jeux hébergés par la boutique

Les mini-jeux web (dépôt [mini-jeux-mobile](https://github.com/Louisdelez/mini-jeux-mobile)) sont servis
par le frontal sous **mobile.epicube.ch/jeux/<nom>/** (fichiers statiques dans
`/var/www/epicube-jeux/<nom>/` sur edge-01) : pas de nom ni de certificat à créer pour un nouveau jeu.

| Jeu | Adresse |
|---|---|
| Tri de Potions | https://mobile.epicube.ch/jeux/tri-potions/ |
| Fourmis Gourmandes | https://mobile.epicube.ch/jeux/fourmis-gourmandes/ |
| Billard | https://mobile.epicube.ch/jeux/billard/ |

Chaque jeu est une application installable à part (son manifeste et son service worker ont pour portée
`/jeux/<nom>/`). Comme ils partagent l'adresse de la boutique : le service worker de la boutique ignore
tout ce qui n'est pas à elle, chaque jeu n'efface que ses propres caches, et les sauvegardes ont des clés
au nom du jeu. Les pages des jeux n'ont aucun script en ligne (`script-src 'self' 'wasm-unsafe-eval'`).

Un jeu seulement web (sans version à installer) n'apparaît pas dans l'application Epicube Hub pour
ordinateur.

## Catalogue

`GET /api/store` : public, sans compte, gardé une minute en cache. Pour chaque jeu : identifiant, nom,
description, `mobile`, `web_url`, `icon_url`, dépôt GitHub, systèmes des versions publiées, dernière
version et sa date, nombre de parties et de joueurs en jeu (`live`). Aucune adresse de partie, aucun
joueur nommé.

## Application installable

Fichiers : `web/mobile/index.html`, `store.css`, `store.js`, `manifest.webmanifest`, `sw.js` ; les
icônes sont celles du panneau (`web/admin/icons/`, servies sous `/mobile/icons/`). Le service worker
(servi sous `/mobile/sw.js` avec `Service-Worker-Allowed: /`, enregistré seulement sur un nom
`mobile.*`) garde l'interface et le dernier catalogue : la boutique s'ouvre aussi sans réseau.

Installer :

- **iPhone / iPad** (Safari) : Partager, puis « Sur l'écran d'accueil » ;
- **Android** (Chrome) : menu ⋮, puis « Installer l'application » (ou le bouton « Installer » de la page) ;
- **ordinateur** (Chrome, Edge) : l'icône d'installation au bout de la barre d'adresse ;
  **Mac** (Safari 17+) : Fichier, puis « Ajouter au Dock ».

## Mise en ligne sur mobile.epicube.ch

Comme admin.epicube.ch :

1. DNS : `mobile.epicube.ch`, même cible qu'`epicube.ch` ;
2. Traefik : ajouter `mobile.epicube.ch` à la règle `HostSNI` du routeur `epicube` ;
3. certificat : `certbot certonly --webroot -w /var/www/epicube-acme -d mobile.epicube.ch` ;
4. nginx : [`deploy/epic-01/mobile.epicube.ch.nginx.conf`](../deploy/epic-01/mobile.epicube.ch.nginx.conf)
   (seuls la boutique, son catalogue et l'icône y sont servis ; les icônes des jeux viennent de leurs
   sites, d'où `img-src https:`), puis `nginx -t` et rechargement ;
5. mettre à jour le Hub sur Epic‑01 (migration 0013).
