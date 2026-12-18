# Panneau d'administration

Le panneau d'administration d'Epicube est une application web servie par le serveur Hub lui-même :
à la racine de **admin.epicube.ch**, et sous `/admin` sur n'importe quelle autre adresse du serveur
(en développement : http://127.0.0.1:8080/admin).

## Ce qu'on y trouve

| Section | Contenu |
|---|---|
| Vue d'ensemble | Joueurs en ligne, inscrits, actifs (jour, semaine, mois), téléchargements, installations, parties, rapports ouverts ; activité des 30 derniers jours ; charge du serveur et état des services. |
| En direct | Joueurs en ligne (dans le Hub ou en jeu), parties en cours de tous les jeux, relais ; retirer une partie de l'annuaire. |
| Serveur | Processeur, mémoire, disque, charge, requêtes, temps de réponse, erreurs (1 h à 90 jours) ; services surveillés et disponibilité ; base de données, stockage, machine. |
| Jeux | Catalogue avec versions, systèmes, possesseurs, installations, lancements, téléchargements, état GitHub. Par jeu : versions (suppression), systèmes, mods, parties, lien GitHub et synchronisation, publication d'une version, modification et suppression du jeu. |
| Téléchargements | Compteurs des releases GitHub (application et jeux) par système, installations / mises à jour par jour, par jeu, versions d'Epicube Hub, activité récente. |
| Joueurs | Recherche, filtres (en ligne, nouveaux, admins, suspendus, inactifs), fiche complète ; renommer, donner ou retirer l'accès admin, suspendre ou réactiver un compte. |
| Rapports | Plantages et problèmes envoyés par l'application, avec journal ; classer, rouvrir, supprimer. |
| Modération | Skins publiés et mods, avec retrait. |
| Journal | Toutes les actions d'administration (panneau et outil de publication). |
| Réglages | Administrateurs, session, services surveillés. |

Recherche rapide partout : **⌘K** (ou **Ctrl K**).

## Qui peut entrer

- Un **compte Epicube administrateur** : colonne `users.is_admin`, réglable depuis le panneau
  (Réglages, ou la fiche d'un joueur).
- Les adresses de la variable **`ADMIN_EMAILS`** (séparées par des virgules) sont toujours
  administratrices : c'est l'accès de départ, et le recours si plus personne n'a accès.
- Le **jeton d'administration** (`ADMIN_TOKEN`, celui de l'outil de publication), par le lien
  « Utiliser le jeton d'administration » de l'écran de connexion.

Un compte suspendu ne peut plus se connecter : ni à l'application, ni au site, ni aux jeux
(qui obtiennent leur jeton par l'application).

## D'où viennent les chiffres

- **Téléchargements** : compteurs des fichiers des releases GitHub (relus au plus toutes les
  10 minutes), plus les archives servies directement par le Hub.
- **Installations, mises à jour, désinstallations, lancements** : signalés par l'application
  Epicube Hub (`POST /api/telemetry`) à partir de la version qui suit la 0.1.12.
- **Joueurs actifs** : un jour d'activité est noté à chaque connexion et à chaque signe de vie
  (application ou jeu).
- **Charge, fréquentation, requêtes** : une mesure par minute, gardée 90 jours (`metric_samples`).
- **Services** : vérifiés chaque minute. Par défaut : base de données, comptes (Supabase Auth),
  relais des parties, epicube.ch et craft.epicube.ch. Les adresses se règlent avec
  `MONITOR_URLS` (« Nom=https://…, Autre=https://… »).

## Application sur téléphone (PWA)

Le panneau s'installe comme une application, depuis admin.epicube.ch :

- **iPhone / iPad** (Safari) : bouton Partager, puis « Sur l'écran d'accueil » ;
- **Android** (Chrome) : menu ⋮, puis « Installer l'application » ;
- **ordinateur** (Chrome, Edge) : l'icône d'installation au bout de la barre d'adresse.

Elle s'ouvre en plein écran, avec l'icône Epicube. La page Réglages rappelle la marche à suivre selon
l'appareil (et propose un bouton d'installation quand le navigateur le permet).

Fichiers : `web/admin/manifest.webmanifest`, `web/admin/sw.js` et `web/admin/icons/` (tirées de
`packaging/icon/icon.png` sur fond noir). Le service worker garde seulement l'interface en cache, pour
qu'elle s'ouvre même sans réseau ; les données (`/api/…`) viennent toujours du serveur. Servi sous
`/admin/sw.js` avec l'en-tête `Service-Worker-Allowed: /`, il n'est enregistré que sur un nom `admin.*`.

## Mise en ligne sur admin.epicube.ch

En ligne depuis le 18 décembre 2026 (Hub `20261218-admin`). Le serveur reconnaît le nom `admin.*` et y
sert le panneau à la racine. Ce qui a été fait, à refaire à l'identique pour un autre nom :

1. DNS : `admin.epicube.ch`, même cible qu'`epicube.ch` ;
2. Traefik : ajouter `admin.epicube.ch` à la règle `HostSNI` du routeur `epicube` ;
3. certificat : `certbot certonly --webroot -w /var/www/epicube-acme -d admin.epicube.ch` ;
4. nginx : [`deploy/epic-01/admin.epicube.ch.nginx.conf`](../deploy/epic-01/admin.epicube.ch.nginx.conf)
   (seuls le panneau et son API y sont servis), puis `nginx -t` et rechargement ;
5. renseigner `ADMIN_EMAILS` dans `server.env` sur Epic‑01 et redémarrer le Hub.

Sur epicube.ch, `/admin` renvoie vers admin.epicube.ch.
