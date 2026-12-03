# Jeux jouables dans le navigateur

Le serveur d'Epicube Hub sert le contenu de ce dossier à l'adresse `/jouer` : aujourd'hui
`jeux/epicube-craft/`, la version web d'Epicube Craft.

Ces fichiers ne sont pas dans le dépôt. Ils sont construits dans le dépôt du jeu
(`sh scripts/web.sh`, qui produit `dist/web/`) puis copiés ici avant de bâtir l'image du serveur :

    rm -rf jeux/epicube-craft && cp -R /Volumes/Dev/EpicubeCraft/dist/web jeux/epicube-craft

Le jeu y rejoint les parties par la passerelle WebSocket du Hub (`/api/relay/ws`).
