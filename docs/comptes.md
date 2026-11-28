# Un seul compte, partout

Un compte Epicube Hub sert dans l'application, sur le site web et dans les jeux. Le joueur se
connecte une fois dans Epicube Hub ; les jeux qu'il lance sont connectés à son compte sans
rien lui demander.

## Comment ça marche

1. Quand le joueur clique sur « Jouer », l'application crée une **paire de clés de session**
   (Ed25519) et envoie la partie publique au serveur.
2. Le serveur répond par un **jeton de jeu** signé : identifiant du compte, pseudo, date de fin
   (24 h) et clé publique de session.
3. L'application lance le jeu en lui remettant le jeton et la clé privée de session, par deux
   variables d'environnement.
4. Le jeu présente le jeton aux serveurs de jeu, qui le vérifient avec la seule **clé publique
   d'Epicube Hub**, sans le contacter, puis demandent au jeu de prouver qu'il détient la clé de
   session.

Le jeu ne voit jamais le mot de passe, et un jeton intercepté ne sert à rien sans la clé de
session, qui ne quitte pas la machine du joueur. Sans réseau, l'application remet le dernier
jeton connu : les jeux l'acceptent pour jouer en solo.

## Brancher un jeu

Un jeu lancé par Epicube Hub reçoit :

| Variable | Contenu |
|---|---|
| `EPICUBE_JETON` | le jeton de jeu |
| `EPICUBE_CLE_SESSION` | la clé privée de session : graine de 32 octets, en base64url |
| `EPICUBE_CLE_COMPTES` | la clé publique du serveur de comptes configuré dans le launcher |

Le launcher vérifie la signature du jeton, le compte et la clé de session avant de lancer le
jeu. Il transmet aussi la clé publique au serveur solo qui hérite de cet environnement.
Le cache de jeu est propre au compte **et à l’adresse du serveur**. Pour un serveur de jeu
dédié lancé séparément, renseigner cette même clé publique dans `comptes.txt` ; la clé
historique intégrée à une ancienne version du jeu peut désigner un autre service.

Le jeton est un JWT signé en EdDSA (Ed25519) :

```json
{ "sub": "identifiant du compte (UUID)", "name": "pseudo", "exp": 1795000000, "key": "clé publique de session" }
```

Pour le vérifier, il faut la clé publique du serveur, inscrite une fois pour toutes dans le jeu :

```bash
curl https://hub.exemple.fr/api/auth/service-key
```

Le format détaillé et la preuve de possession sont décrits dans la documentation d'Epicube
Craft, premier jeu branché :
[docs/comptes.md](https://github.com/Louisdelez/epicube-craft/blob/main/docs/comptes.md).

## La clé de signature

Le serveur crée sa clé au premier démarrage, dans `data/storage/cle-comptes`.

**Cette clé ne doit ni changer ni se perdre** : sa partie publique est inscrite dans les jeux
déjà distribués. Si elle changeait, plus aucun jeu ne reconnaîtrait les comptes tant qu'il
n'aurait pas été mis à jour avec la nouvelle clé. Sauvegardez ce fichier, et gardez-le secret :
quiconque le possède peut se faire passer pour n'importe quel joueur.

Elle peut aussi être fournie par la variable `ACCOUNT_SIGNING_KEY`, qui a priorité sur le fichier.

## Règles des pseudos

Le nom d'utilisateur sert de pseudo dans les jeux : 3 à 16 caractères, lettres, chiffres, `_`
et `-`. Il est unique. L'identifiant du compte, lui, ne change jamais : les sauvegardes des
jeux s'y rattachent.
