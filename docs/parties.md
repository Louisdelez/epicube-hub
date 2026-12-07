# Parties en ligne : annuaire, relais et amis

Epicube Hub tient la liste des parties en ligne des jeux, relaie celles qui sont hébergées chez
les joueurs, et gère les amis. Le jeu fait le reste : voir la
[documentation d'Epicube Craft](https://github.com/Louisdelez/epicube-craft/blob/main/docs/serveur.md).

## Annuaire

Un serveur de jeu s'annonce, puis donne de ses nouvelles toutes les 25 secondes ; sans nouvelles
pendant 80 secondes, il quitte la liste. Rien n'est écrit en base : après un redémarrage du Hub,
la liste se reconstitue d'elle-même.

| Route | Rôle |
|---|---|
| `POST /api/games/{jeu}/servers` | s'annoncer : nom, mode de jeu, étiquettes, joueurs, places, port, privée ou non |
| `PUT /api/games/{jeu}/servers/{id}` | donner des nouvelles (avec le secret reçu à l'annonce) |
| `DELETE /api/games/{jeu}/servers/{id}` | se retirer |
| `GET /api/games/{jeu}/servers?q=&mode=&tag=&protocol=` | les parties que l'on peut rejoindre |

À l'annonce, le Hub essaie de se connecter à la partie. S'il y arrive, les joueurs la joindront
directement ; sinon il lui indique l'adresse de son relais, et la partie y passe d'elle-même.
Une même adresse annonce huit parties au plus.

## Relais

Derrière une box, une partie ne peut pas recevoir de connexions. Elle en ouvre donc une vers le
relais, et les joueurs la rejoignent à travers lui : personne n'a de port à ouvrir.

| Variable | Rôle | Défaut |
|---|---|---|
| `RELAY_PUBLIC` | adresse que les joueurs composent, par exemple `epicube.ch:25601` ; absente : pas de relais | absente |
| `RELAY_ADDR` | adresse d'écoute du relais | `0.0.0.0:25601` |
| `RELAY_PORT` | port publié par Docker | `25601` |

Le port du relais (TCP 25601) doit être ouvert sur la machine du Hub, et dans son pare-feu. Tout
le trafic des parties relayées passe par elle : prévoir la bande passante en conséquence (une
partie compte quelques dizaines de ko par seconde et par joueur, davantage avec la voix).

## Amis

La liste d'amis est celle du compte : la même dans Epicube Hub (bouton **Amis**, en haut à droite)
et dans les jeux (dans Epicube Craft : **Multijoueur → Amis**). On y demande quelqu'un par son
pseudo, on accepte ou refuse les demandes reçues, on retire un ami, on voit qui est en ligne et
dans quel jeu, et l'on s'écrit.

Ces routes s'ouvrent de deux façons (`Authorization: Bearer ...`) : avec la session du lanceur ou
du site, ou avec le jeton de jeu que le lanceur remet au jeu.

| Route | Rôle |
|---|---|
| `GET /api/friends` | amis (en ligne ou non, ce qu'ils font, messages non lus), demandes reçues et envoyées |
| `POST /api/friends` | demander quelqu'un en ami par son pseudo (`{"username": "..."}`) |
| `POST /api/friends/{id}/accept` | accepter une demande |
| `DELETE /api/friends/{id}` | retirer un ami, refuser ou annuler une demande |
| `POST /api/friends/presence` | signe de vie (`{"place": "hub" ou "game", "label": "nom du jeu"}`), toutes les 30 secondes |
| `GET /api/friends/{id}/messages?after=` | la conversation avec un ami ; la lire marque ses messages comme lus |
| `POST /api/friends/{id}/messages` | écrire à un ami (`{"body": "..."}`, 500 caractères au plus) |

Sans signe de vie pendant 75 secondes, on apparaît hors ligne. Les messages sont gardés
quatre-vingt-dix jours ; on n'écrit qu'à ses amis, quarante messages par minute au plus.

## Parties privées

Une partie privée figure dans la liste avec un cadenas ; son adresse n'est donnée qu'à celui qui
l'héberge et à ses amis, et son serveur refuse les autres.

## Bibliothèque de skins

Les joueurs d'Epicube Craft publient les skins qu'ils dessinent ; le jeu les montre dans **Paramètres → Skin → Bibliothèque**.

| Route | Rôle |
|---|---|
| `GET /api/skins?q=&page=&per=&mine=` | les skins publiés, les plus récents d'abord (recherche par nom ou auteur) |
| `GET /api/skins/{id}/png` | l'image, un PNG de 64 × 64 |
| `POST /api/skins?name=...` | publie un skin (le corps est l'image) ; compte requis, trente au plus par compte |
| `DELETE /api/skins/{id}` | retire un de ses skins |

Lire est ouvert à tous ; publier et retirer demandent le jeton de jeu ou la session du lanceur.

## Jouer dans le navigateur

Un jeu peut avoir une version web, servie chez lui (Epicube Craft : https://craft.epicube.ch), pas par le Hub.
Un navigateur ne sait pas ouvrir de connexion TCP : pour rejoindre une partie, la page ouvre un
WebSocket vers le Hub, qui ouvre la connexion et fait passer les octets tels quels, dans les deux sens.

    GET /api/relay/ws?to=<adresse>     (WebSocket, messages binaires)

`<adresse>` est celle que l'annuaire donne pour la partie : `hôte:port` pour une partie joignable
directement, `relais#salle` pour une partie relayée. Ce n'est pas un proxy ouvert : seules les
salles du relais et les parties inscrites à l'annuaire sont acceptées, les autres reçoivent `404`.
Derrière un proxy inverse, il faut laisser passer la montée en WebSocket sur `/api/relay/ws`.

Le compte du joueur est celui du site : la page demande un jeton de jeu (`/api/auth/game-token`)
avec la session gardée par le navigateur, comme le fait le launcher.
