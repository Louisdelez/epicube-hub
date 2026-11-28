#!/bin/sh
# Met à jour le serveur Epicube Hub sur Epic-01 avec une image déjà déposée sur la machine.
# À lancer en administrateur :
#
#   sudo sh mettre-a-jour.sh epicube-hub-server-20261128-rapports.tar.gz epicube-hub-server:20261128-rapports
#
# L'image est construite ailleurs (docker build, puis docker save | gzip) : Epic-01 ne compile rien.
# Le fichier de composition est sauvegardé avant d'être modifié ; en cas d'échec, l'ancienne image
# est remise en service.
set -eu

archive=${1:?archive de l\'image manquante}
image=${2:?nom de l\'image manquant, ex. epicube-hub-server:20261128-rapports}
compose=/srv/epicube/epicube-hub/compose.yml
health=http://127.0.0.1:30880/api/health

[ "$(id -u)" = 0 ] || { echo "À lancer avec sudo." >&2; exit 1; }
[ -f "$archive" ] || { echo "Archive introuvable : $archive" >&2; exit 1; }
[ -f "$compose" ] || { echo "Fichier de composition introuvable : $compose" >&2; exit 1; }

ancienne=$(sed -n 's/^ *image: *//p' "$compose" | head -1)
echo "Image actuelle : $ancienne"
echo "Nouvelle image : $image"

gunzip -c "$archive" | docker load
docker image inspect "$image" >/dev/null

sauvegarde="$compose.avant-$(date +%Y%m%d-%H%M%S)"
cp -p "$compose" "$sauvegarde"
sed -i "s|^\( *image: *\).*|\1$image|" "$compose"

attendre() {
    i=0
    while [ $i -lt 30 ]; do
        curl --fail --silent --max-time 3 "$health" >/dev/null 2>&1 && return 0
        i=$((i + 1))
        sleep 2
    done
    return 1
}

systemctl restart epicube-hub
if attendre; then
    echo "Le serveur répond avec $image."
    docker ps --filter name=epicube-hub --format '{{.Names}}  {{.Image}}  {{.Status}}'
    exit 0
fi

echo "Le serveur ne répond pas : retour à $ancienne." >&2
docker logs --tail 30 epicube-hub >&2 || true
cp -p "$sauvegarde" "$compose"
systemctl restart epicube-hub
if attendre; then
    echo "Ancienne image remise en service." >&2
else
    # Une migration déjà appliquée empêche l'ancienne version de démarrer : voir docs/deploiement-epic-01.md.
    echo "L'ancienne image ne répond pas non plus : voir « docker logs epicube-hub »." >&2
fi
exit 1
