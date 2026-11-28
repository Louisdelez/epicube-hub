#!/bin/sh
# Met à jour le serveur Epicube Hub sur Epic-01 avec une image déjà déposée sur la machine.
# À lancer en administrateur :
#
#   sudo sh mettre-a-jour.sh epicube-hub-server-20261128-rapports.tar.gz epicube-hub-server:20261128-rapports
#
# Avec une troisième valeur, le relais des parties est réglé au passage (une fois suffit) :
#
#   sudo sh mettre-a-jour.sh archive.tar.gz epicube-hub-server:AAAAMMJJ-nom epicube.ch:25601
#
# L'image est construite ailleurs (docker build, puis docker save | gzip) : Epic-01 ne compile rien.
# Le fichier de composition est sauvegardé avant d'être modifié ; en cas d'échec, l'ancienne image
# est remise en service.
set -eu

archive=${1:?archive de l\'image manquante}
image=${2:?nom de l\'image manquant, ex. epicube-hub-server:20261128-rapports}
relais=${3:-}
compose=/srv/epicube/epicube-hub/compose.yml
config=/srv/epicube/epicube-hub/config/server.env
health=http://127.0.0.1:30880/api/health

[ "$(id -u)" = 0 ] || { echo "À lancer avec sudo." >&2; exit 1; }
[ -f "$archive" ] || { echo "Archive introuvable : $archive" >&2; exit 1; }
[ -f "$compose" ] || { echo "Fichier de composition introuvable : $compose" >&2; exit 1; }

ancienne=$(sed -n 's/^ *image: *//p' "$compose" | head -1)
echo "Image actuelle : $ancienne"
echo "Nouvelle image : $image"

gunzip -c "$archive" | docker load
docker image inspect "$image" >/dev/null

horodatage=$(date +%Y%m%d-%H%M%S)
sauvegarde="$compose.avant-$horodatage"
cp -p "$compose" "$sauvegarde"
sed -i "s|^\( *image: *\).*|\1$image|" "$compose"

# Relais des parties : son adresse publique dans la configuration, et son port sur l'interface
# WireGuard, à la suite de celui du site. Rien n'est ajouté deux fois.
config_sauvee=
if [ -n "$relais" ]; then
    [ -f "$config" ] || { echo "Configuration introuvable : $config" >&2; cp -p "$sauvegarde" "$compose"; exit 1; }
    config_sauvee="$config.avant-$horodatage"
    cp -p "$config" "$config_sauvee"
    if grep -q '^RELAY_PUBLIC=' "$config"; then
        sed -i "s|^RELAY_PUBLIC=.*|RELAY_PUBLIC=$relais|" "$config"
    else
        printf '\nRELAY_PUBLIC=%s\n' "$relais" >> "$config"
    fi
    port=${relais##*:}
    if ! grep -q ":$port:25601\"" "$compose"; then
        sed -i "s|^\( *\)- \"10.0.0.4:30880:8080\"|&\n\1- \"10.0.0.4:$port:25601\"|" "$compose"
    fi
    grep -q ":$port:25601\"" "$compose" || echo "Port du relais non ajouté à $compose : à faire à la main." >&2
    echo "Relais des parties : $relais"
fi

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
[ -z "$config_sauvee" ] || cp -p "$config_sauvee" "$config"
systemctl restart epicube-hub
if attendre; then
    echo "Ancienne image remise en service." >&2
else
    # Une migration déjà appliquée empêche l'ancienne version de démarrer : voir docs/deploiement-epic-01.md.
    echo "L'ancienne image ne répond pas non plus : voir « docker logs epicube-hub »." >&2
fi
exit 1
