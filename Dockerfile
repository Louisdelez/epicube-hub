# Image du serveur Epicube Hub (API + site web), avec l'outil de publication.
#
#   docker compose up -d --build
#
# ---------- Compilation ----------
FROM rust:1-bookworm AS build
RUN apt-get update && apt-get install -y --no-install-recommends cmake && rm -rf /var/lib/apt/lists/*
WORKDIR /src
COPY . .
# Les caches de cargo sont conservés d'une construction à l'autre.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p epicube-hub-server -p epicube-hub-publish \
 && mkdir /out \
 && cp target/release/epicube-hub-server target/release/epicube-hub-publish /out/

# ---------- Exécution ----------
FROM debian:bookworm-slim
# Certificats racine : nécessaires pour interroger l'API GitHub en HTTPS.
# curl : le contrôle de santé du conteneur en production (deploy/epic-01/compose.yml) l'utilise.
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl && rm -rf /var/lib/apt/lists/*
COPY --from=build /out/ /usr/local/bin/
WORKDIR /app
# Les jeux jouables dans le navigateur (voir jeux/LISEZ-MOI.md).
COPY jeux/ /app/jeux/
ENV BIND_ADDR=0.0.0.0:8080 \
    STORAGE_DIR=/data/storage
EXPOSE 8080
CMD ["epicube-hub-server"]
