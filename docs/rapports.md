# Rapports de plantage et de problème

Quand un jeu lancé depuis Epicube Hub se ferme tout seul, l'application propose d'envoyer un
rapport au serveur. Le joueur peut aussi signaler un problème de lui-même, depuis la fiche du
jeu (« Signaler un problème »). Les rapports se lisent avec l'outil d'administration.

Rien ne part sans que le joueur ait cliqué sur « Envoyer », et la fenêtre montre exactement ce
qui sera transmis.

## Ce que l'application rassemble

À chaque lancement, la sortie du jeu (ce qu'il écrit dans son terminal) est gardée dans
`logs/<jeu>.log`, dans le dossier de données d'Epicube Hub ; ce fichier est remplacé à la partie
suivante. À la fin de la partie, l'application regarde :

- le **code de fin** du jeu : tout autre code que zéro compte comme un arrêt anormal ;
- le fichier **`plantage.txt`**, à côté de l'exécutable du jeu, s'il a été écrit pendant cette
  partie.

Un rapport contient : le jeu et sa version, la version d'Epicube Hub, le système et le
processeur, le code de fin, le message du joueur, le contenu de `plantage.txt` et la fin du
journal de la partie. Il ne contient ni mot de passe, ni jeton de session ; il peut en revanche
contenir des noms de dossiers de l'ordinateur, si le jeu les écrit dans sa sortie.

## Ce qu'un jeu doit faire

Rien n'est obligatoire : un jeu qui finit avec un code d'erreur est déjà détecté, et sa sortie
est jointe. Pour un rapport utile, le jeu peut en plus écrire la raison de l'arrêt dans
`plantage.txt`, dans le dossier où il tourne (celui de son exécutable). Epicube Craft le fait
depuis la version 0.10.3.

Sur macOS, un jeu livré en `.app` est lancé par le système, qui ne transmet pas son code de
fin : seul `plantage.txt` permet alors de détecter l'arrêt.

## Lire les rapports

Avec l'outil d'administration (`ADMIN_TOKEN` et `EPICUBE_HUB_SERVER` dans l'environnement) :

```bash
epicube-hub-publish reports                    # rapports ouverts, les plus récents d'abord
epicube-hub-publish reports --all --slug epicube-craft
epicube-hub-publish report 5c93fbb0            # le rapport en entier
epicube-hub-publish report 5c93fbb0 --close    # marquer comme traité (--reopen pour rouvrir)
epicube-hub-publish report 5c93fbb0 --delete
```

## Côté serveur

| Route | Accès | Rôle |
|---|---|---|
| `POST /api/reports` | compte connecté | envoie un rapport |
| `GET /api/admin/reports` | `x-admin-token` | liste (`status`, `game`, `limit`), sans les pièces jointes |
| `GET /api/admin/reports/{id}` | `x-admin-token` | un rapport en entier |
| `POST /api/admin/reports/{id}/status` | `x-admin-token` | `ouvert` ou `traite` |
| `DELETE /api/admin/reports/{id}` | `x-admin-token` | supprime |

Les rapports sont dans la table `reports` du schéma `epicube_hub`, fermée à l'API de données de
Supabase comme les autres. Limites : 20 rapports par compte et par 24 heures, 4 000 octets de
message, 32 000 pour `plantage.txt` et autant pour le journal. L'application rogne elle-même ses
envois à 28 000 octets, parce que le frontal nginx refuse les requêtes ordinaires de plus de
32 Kio : du journal elle garde la fin, de `plantage.txt` le début.

Un rapport reste lisible si son auteur supprime son compte ; il n'a alors plus d'auteur.
