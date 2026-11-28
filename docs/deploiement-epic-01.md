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

## Validation

Le compte rendu de validation est conservé sur le poste de déploiement, hors secrets.
Les contrôles incluent HTTPS, comptes réels Supabase avec identité synthétique, confirmation,
renouvellement, changements de mot de passe, récupération et déconnexion. Les tests créent
leurs liens de confirmation via l’API d’administration, sans envoyer d’e-mails à des tiers.
L’authentification SMTP est vérifiée séparément sans envoi de message.
