//! Site web d'Epicube Hub : accueil et téléchargement, connexion, compte.
//! Les fichiers de `web/` sont intégrés à l'exécutable à la compilation.

use axum::{
    http::{
        header::{CACHE_CONTROL, CONTENT_TYPE, HOST},
        HeaderMap, HeaderValue,
    },
    response::{IntoResponse, Response},
    routing::get,
    Router,
};

use crate::AppState;

fn page(content_type: &'static str, body: &'static str) -> impl IntoResponse {
    (
        [(CONTENT_TYPE, content_type), (CACHE_CONTROL, "no-cache")],
        body,
    )
}

const HTML: &str = "text/html; charset=utf-8";

/// Un fichier du panneau d'administration. En développement (compilation de mise au point), il est
/// relu sur le disque à chaque demande : une retouche de l'interface se voit sans recompiler.
fn admin_file(content_type: &'static str, name: &str, embedded: &'static str) -> Response {
    if cfg!(debug_assertions) {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web/admin").join(name);
        if let Ok(text) = std::fs::read_to_string(path) {
            return ([(CONTENT_TYPE, content_type), (CACHE_CONTROL, "no-cache")], text).into_response();
        }
    }
    page(content_type, embedded).into_response()
}

/// Une icône de l'application installable : elle change rarement, le navigateur la garde un jour.
fn icon(bytes: &'static [u8]) -> Response {
    ([(CONTENT_TYPE, "image/png"), (CACHE_CONTROL, "public, max-age=86400")], bytes).into_response()
}

/// Le panneau d'administration : servi à la racine d'admin.epicube.ch, et sous /admin ailleurs.
fn admin_page() -> Response {
    admin_file(HTML, "index.html", include_str!("../../web/admin/index.html"))
}

fn is_admin_host(headers: &HeaderMap) -> bool {
    headers
        .get(HOST)
        .and_then(|h| h.to_str().ok())
        .is_some_and(|h| h.starts_with("admin."))
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/",
            get(|headers: HeaderMap| async move {
                if is_admin_host(&headers) {
                    admin_page()
                } else {
                    page(HTML, include_str!("../../web/index.html")).into_response()
                }
            }),
        )
        .route("/admin", get(|| async { admin_page() }))
        .route("/admin/", get(|| async { admin_page() }))
        .route(
            "/admin/assets/admin.css",
            get(|| async { admin_file("text/css; charset=utf-8", "admin.css", include_str!("../../web/admin/admin.css")) }),
        )
        .route(
            "/admin/assets/admin.js",
            get(|| async { admin_file("text/javascript; charset=utf-8", "admin.js", include_str!("../../web/admin/admin.js")) }),
        )
        // Application installable (PWA) : manifeste, service worker et icônes.
        .route(
            "/admin/manifest.webmanifest",
            get(|| async {
                admin_file("application/manifest+json", "manifest.webmanifest", include_str!("../../web/admin/manifest.webmanifest"))
            }),
        )
        .route(
            "/admin/sw.js",
            get(|| async {
                let mut res = admin_file("text/javascript; charset=utf-8", "sw.js", include_str!("../../web/admin/sw.js"));
                // Le script vit sous /admin/ mais pilote toute l'application, servie à la racine.
                res.headers_mut().insert("service-worker-allowed", HeaderValue::from_static("/"));
                res
            }),
        )
        .route("/admin/icons/icon-192.png", get(|| async { icon(include_bytes!("../../web/admin/icons/icon-192.png")) }))
        .route("/admin/icons/icon-512.png", get(|| async { icon(include_bytes!("../../web/admin/icons/icon-512.png")) }))
        .route("/admin/icons/maskable-512.png", get(|| async { icon(include_bytes!("../../web/admin/icons/maskable-512.png")) }))
        .route(
            "/admin/icons/apple-touch-icon.png",
            get(|| async { icon(include_bytes!("../../web/admin/icons/apple-touch-icon.png")) }),
        )
        .route(
            "/connexion",
            get(|| async { page(HTML, include_str!("../../web/connexion.html")) }),
        )
        .route(
            "/compte",
            get(|| async { page(HTML, include_str!("../../web/compte.html")) }),
        )
        .route(
            "/assets/style.css",
            get(|| async { page("text/css; charset=utf-8", include_str!("../../web/style.css")) }),
        )
        .route(
            "/assets/app.js",
            get(|| async {
                page(
                    "text/javascript; charset=utf-8",
                    include_str!("../../web/app.js"),
                )
            }),
        )
        .route(
            "/favicon.png",
            get(|| async {
                (
                    [(CONTENT_TYPE, "image/png"), (CACHE_CONTROL, "public, max-age=86400")],
                    include_bytes!("../../web/favicon.png").as_slice(),
                )
            }),
        )
}
