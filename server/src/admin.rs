//! Publication : création de jeux, envoi de versions de jeux et d'Epicube Hub.
//! Toutes ces routes exigent l'en-tête `x-admin-token`.

use std::{collections::HashMap, path::PathBuf};

use axum::{
    extract::{Multipart, Path, State},
    Json,
};
use epicube_hub_shared::{GithubLinkRequest, UpsertGameRequest};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use uuid::Uuid;

use crate::{
    error::{AppError, AppResult},
    games::check_platform,
    github,
    panel::{log, Admin},
    AppState,
};

/// Identifiant sûr à utiliser dans un chemin de fichier.
pub(crate) fn check_ident(kind: &str, value: &str) -> AppResult<()> {
    let ok = !value.is_empty()
        && value.len() <= 64
        && !value.starts_with('.')
        && value
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_' | '.'));
    if ok {
        Ok(())
    } else {
        Err(AppError::bad(format!(
            "{kind} invalide « {value} » (minuscules, chiffres, - _ . uniquement)."
        )))
    }
}

pub(crate) struct Upload {
    pub(crate) fields: HashMap<String, String>,
    tmp_path: PathBuf,
    pub(crate) size_bytes: i64,
    pub(crate) sha256: String,
}

impl Upload {
    pub(crate) fn field(&self, name: &str) -> AppResult<&str> {
        self.fields
            .get(name)
            .map(|s| s.as_str())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| AppError::bad(format!("Champ « {name} » manquant.")))
    }

    pub(crate) async fn discard(&self) {
        let _ = tokio::fs::remove_file(&self.tmp_path).await;
    }

    /// Déplace le fichier reçu vers son emplacement définitif (relatif au stockage).
    pub(crate) async fn store(&self, state: &AppState, rel: &str) -> AppResult<()> {
        let dest = state.storage_dir.join(rel);
        if let Some(parent) = dest.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        tokio::fs::rename(&self.tmp_path, &dest).await?;
        Ok(())
    }
}

/// Lit un formulaire multipart : champs texte + un champ `file` écrit sur disque en flux.
pub(crate) async fn receive_upload(state: &AppState, mut multipart: Multipart) -> AppResult<Upload> {
    let tmp_dir = state.storage_dir.join("tmp");
    tokio::fs::create_dir_all(&tmp_dir).await?;
    let tmp_path = tmp_dir.join(Uuid::new_v4().to_string());

    let mut fields = HashMap::new();
    let mut file_info = None;

    let result: AppResult<()> = async {
        while let Some(mut field) = multipart
            .next_field()
            .await
            .map_err(|e| AppError::bad(format!("Formulaire invalide : {e}")))?
        {
            let name = field.name().unwrap_or_default().to_string();
            if name == "file" {
                let mut out = tokio::fs::File::create(&tmp_path).await?;
                let mut hasher = Sha256::new();
                let mut size = 0i64;
                while let Some(chunk) = field
                    .chunk()
                    .await
                    .map_err(|e| AppError::bad(format!("Envoi interrompu : {e}")))?
                {
                    hasher.update(&chunk);
                    size += chunk.len() as i64;
                    out.write_all(&chunk).await?;
                }
                out.flush().await?;
                file_info = Some((size, hex::encode(hasher.finalize())));
            } else {
                let text = field
                    .text()
                    .await
                    .map_err(|e| AppError::bad(format!("Champ « {name} » illisible : {e}")))?;
                fields.insert(name, text);
            }
        }
        Ok(())
    }
    .await;

    let cleanup = || async {
        let _ = tokio::fs::remove_file(&tmp_path).await;
    };
    if let Err(e) = result {
        cleanup().await;
        return Err(e);
    }
    match file_info {
        Some((size_bytes, sha256)) if size_bytes > 0 => Ok(Upload {
            fields,
            tmp_path,
            size_bytes,
            sha256,
        }),
        _ => {
            cleanup().await;
            Err(AppError::bad("Champ « file » manquant ou vide."))
        }
    }
}

fn conflict_or_internal(e: sqlx::Error, msg: &str) -> AppError {
    if e.as_database_error()
        .is_some_and(|d| d.is_unique_violation())
    {
        AppError::Conflict(msg.into())
    } else {
        e.into()
    }
}

/// États d'un jeu sur le Hub mobile (mobile.epicube.ch).
pub const MOBILE_STATES: [&str; 3] = ["aucune", "bientot", "disponible"];

/// Une adresse https:// facultative : vide = retirée (`None`).
fn check_url(label: &str, url: &str) -> AppResult<Option<String>> {
    let url = url.trim();
    if url.is_empty() {
        return Ok(None);
    }
    let ok = url.len() <= 300
        && url.strip_prefix("https://").is_some_and(|rest| !rest.is_empty() && !rest.starts_with('/'))
        && !url.chars().any(|c| c.is_whitespace() || c.is_control() || matches!(c, '"' | '<' | '>' | '\\'));
    if !ok {
        return Err(AppError::bad(format!("{label} : une adresse https:// est attendue.")));
    }
    Ok(Some(url.to_string()))
}

pub async fn upsert_game(
    State(state): State<AppState>,
    admin: Admin,
    Json(req): Json<UpsertGameRequest>,
) -> AppResult<Json<Value>> {
    check_ident("Identifiant de jeu", &req.slug)?;
    if req.name.trim().is_empty() {
        return Err(AppError::bad("Le nom du jeu est requis."));
    }
    let web_url = req.web_url.as_deref().map(|u| check_url("Adresse de la version web", u)).transpose()?;
    let icon_url = req.icon_url.as_deref().map(|u| check_url("Adresse de l'icône", u)).transpose()?;
    if let Some(m) = &req.mobile {
        if !MOBILE_STATES.contains(&m.as_str()) {
            return Err(AppError::bad("Hub mobile : « aucune », « bientot » ou « disponible »."));
        }
        if m == "disponible" && matches!(web_url, Some(None)) {
            return Err(AppError::bad("Une version mobile disponible a besoin de son adresse web."));
        }
    }
    sqlx::query(
        "INSERT INTO games (id, slug, name, description, web_url, icon_url, mobile) \
         VALUES ($1, $2, $3, $4, $5, $6, COALESCE($7, 'aucune')) \
         ON CONFLICT (slug) DO UPDATE SET name = EXCLUDED.name, description = EXCLUDED.description, \
             web_url = CASE WHEN $8 THEN EXCLUDED.web_url ELSE games.web_url END, \
             icon_url = CASE WHEN $9 THEN EXCLUDED.icon_url ELSE games.icon_url END, \
             mobile = COALESCE($7, games.mobile)",
    )
    .bind(Uuid::new_v4())
    .bind(&req.slug)
    .bind(req.name.trim())
    .bind(&req.description)
    .bind(web_url.clone().flatten())
    .bind(icon_url.clone().flatten())
    .bind(&req.mobile)
    .bind(web_url.is_some())
    .bind(icon_url.is_some())
    .execute(&state.db)
    .await?;
    log(&state, &admin, "jeu enregistré", &req.slug, req.name.trim()).await;
    Ok(Json(json!({ "ok": true, "slug": req.slug })))
}

pub async fn delete_game(
    State(state): State<AppState>,
    admin: Admin,
    Path(slug): Path<String>,
) -> AppResult<Json<Value>> {
    check_ident("Identifiant de jeu", &slug)?;
    let res = sqlx::query("DELETE FROM games WHERE slug = $1")
        .bind(&slug)
        .execute(&state.db)
        .await?;
    if res.rows_affected() == 0 {
        return Err(AppError::not_found("Jeu introuvable."));
    }
    let _ = tokio::fs::remove_dir_all(state.storage_dir.join("games").join(&slug)).await;
    log(&state, &admin, "jeu supprimé", &slug, "").await;
    Ok(Json(json!({ "ok": true })))
}

/// Lie un jeu aux releases d'un dépôt GitHub, puis lance une première synchronisation.
pub async fn link_github(
    State(state): State<AppState>,
    admin: Admin,
    Path(slug): Path<String>,
    Json(req): Json<GithubLinkRequest>,
) -> AppResult<Json<Value>> {
    check_ident("Identifiant de jeu", &slug)?;

    let repo = req.repo.trim().trim_end_matches(".git");
    let repo = repo.strip_prefix("https://github.com/").unwrap_or(repo);
    let repo_ok = repo.split('/').count() == 2
        && repo.split('/').all(|part| {
            !part.is_empty()
                && !part.starts_with('.')
                && part.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        });
    if !repo_ok {
        return Err(AppError::bad("Dépôt invalide (attendu : « propriétaire/dépôt »)."));
    }
    let simple = |s: &str| {
        !s.is_empty() && !s.starts_with('.') && !s.contains(['/', '\\']) || s == "."
    };
    let executable = req.executable.trim();
    if !simple(executable) || executable == "." {
        return Err(AppError::bad("L'exécutable doit être un simple nom de fichier."));
    }
    // Les éléments conservés sont des noms à la racine du dossier du jeu.
    let preserve: Vec<String> = req.preserve.iter().map(|p| p.trim().to_string()).collect();
    if preserve
        .iter()
        .any(|p| p.is_empty() || p.contains(['/', '\\']) || p == "." || p == "..")
    {
        return Err(AppError::bad(
            "Les éléments à conserver doivent être des noms de fichiers ou de dossiers à la racine du jeu.",
        ));
    }

    let res = sqlx::query(
        "UPDATE games SET github_repo = $1, github_executable = $2, preserve_paths = $3, \
         github_etag = NULL, github_error = NULL WHERE slug = $4",
    )
    .bind(repo)
    .bind(executable)
    .bind(&preserve)
    .bind(&slug)
    .execute(&state.db)
    .await?;
    if res.rows_affected() == 0 {
        return Err(AppError::not_found("Jeu introuvable : créez d'abord sa fiche."));
    }

    log(&state, &admin, "jeu lié à GitHub", &slug, repo).await;
    let game = github::linked_games(&state, Some(&slug))
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| AppError::not_found("Jeu introuvable."))?;
    match github::sync_and_record(&state, &game, true).await {
        Ok(github::Outcome::Synced { version, targets }) => Ok(Json(json!({
            "ok": true, "repo": repo, "version": version, "targets": targets,
        }))),
        Ok(github::Outcome::Unchanged) => Ok(Json(json!({ "ok": true, "repo": repo }))),
        Err(e) => Err(AppError::bad(format!(
            "Jeu lié à {repo}, mais la synchronisation a échoué : {e:#}"
        ))),
    }
}

/// Champs : `version`, `platform`, `executable`, `changelog` (optionnel), `file` (archive .zip).
pub async fn upload_game_version(
    State(state): State<AppState>,
    admin: Admin,
    Path(slug): Path<String>,
    multipart: Multipart,
) -> AppResult<Json<Value>> {
    check_ident("Identifiant de jeu", &slug)?;
    let game_id: Option<(Uuid,)> = sqlx::query_as("SELECT id FROM games WHERE slug = $1")
        .bind(&slug)
        .fetch_optional(&state.db)
        .await?;
    let (game_id,) = game_id.ok_or_else(|| AppError::not_found("Jeu introuvable."))?;

    let upload = receive_upload(&state, multipart).await?;
    let result: AppResult<Json<Value>> = async {
        let version = upload.field("version")?;
        let platform = upload.field("platform")?;
        let executable = upload.field("executable")?;
        let changelog = upload.fields.get("changelog").cloned().unwrap_or_default();
        check_ident("Version", version)?;
        check_platform(platform)?;
        if executable.starts_with('/') || executable.contains("..") || executable.contains('\\') {
            return Err(AppError::bad(
                "L'exécutable doit être un chemin relatif à l'archive (séparateur « / »).",
            ));
        }

        let rel = format!("games/{slug}/{platform}/{version}.zip");
        let exists: Option<(Uuid,)> = sqlx::query_as(
            "SELECT id FROM game_versions WHERE game_id = $1 AND version = $2 AND platform = $3",
        )
        .bind(game_id)
        .bind(version)
        .bind(platform)
        .fetch_optional(&state.db)
        .await?;
        let already = "Cette version existe déjà pour cette plateforme.";
        if exists.is_some() {
            return Err(AppError::Conflict(already.into()));
        }

        upload.store(&state, &rel).await?;
        sqlx::query(
            "INSERT INTO game_versions \
             (id, game_id, version, platform, executable, changelog, file_path, size_bytes, sha256) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
        )
        .bind(Uuid::new_v4())
        .bind(game_id)
        .bind(version)
        .bind(platform)
        .bind(executable)
        .bind(&changelog)
        .bind(&rel)
        .bind(upload.size_bytes)
        .bind(&upload.sha256)
        .execute(&state.db)
        .await
        .map_err(|e| conflict_or_internal(e, already))?;

        log(&state, &admin, "version publiée", &slug, &format!("{version} ({platform})")).await;
        Ok(Json(json!({
            "ok": true, "slug": slug, "version": version, "platform": platform,
            "size_bytes": upload.size_bytes, "sha256": upload.sha256,
        })))
    }
    .await;
    if result.is_err() {
        upload.discard().await;
    }
    result
}

/// Champs : `version` (semver), `platform`, `notes` (optionnel), `file` (binaire d'Epicube Hub).
pub async fn upload_hub(
    State(state): State<AppState>,
    admin: Admin,
    multipart: Multipart,
) -> AppResult<Json<Value>> {
    let upload = receive_upload(&state, multipart).await?;
    let result: AppResult<Json<Value>> = async {
        let version = upload.field("version")?;
        let platform = upload.field("platform")?;
        let notes = upload.fields.get("notes").cloned().unwrap_or_default();
        check_ident("Version", version)?;
        check_platform(platform)?;
        if semver::Version::parse(version).is_err() {
            return Err(AppError::bad(
                "La version d'Epicube Hub doit être au format semver (ex. 1.2.3).",
            ));
        }

        let rel = format!("hub/{platform}/{version}.bin");
        let already = "Cette version d'Epicube Hub existe déjà pour cette plateforme.";
        let exists: Option<(Uuid,)> = sqlx::query_as(
            "SELECT id FROM hub_releases WHERE version = $1 AND platform = $2",
        )
        .bind(version)
        .bind(platform)
        .fetch_optional(&state.db)
        .await?;
        if exists.is_some() {
            return Err(AppError::Conflict(already.into()));
        }

        upload.store(&state, &rel).await?;
        sqlx::query(
            "INSERT INTO hub_releases (id, version, platform, notes, file_path, size_bytes, sha256) \
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(Uuid::new_v4())
        .bind(version)
        .bind(platform)
        .bind(&notes)
        .bind(&rel)
        .bind(upload.size_bytes)
        .bind(&upload.sha256)
        .execute(&state.db)
        .await
        .map_err(|e| conflict_or_internal(e, already))?;

        log(&state, &admin, "Epicube Hub publié", version, platform).await;
        Ok(Json(json!({
            "ok": true, "version": version, "platform": platform,
            "size_bytes": upload.size_bytes, "sha256": upload.sha256,
        })))
    }
    .await;
    if result.is_err() {
        upload.discard().await;
    }
    result
}
