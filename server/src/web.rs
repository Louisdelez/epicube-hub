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

/// Un fichier d'une application web du serveur (`web/admin`, `web/mobile`). En développement
/// (compilation de mise au point), il est relu sur le disque à chaque demande : une retouche de
/// l'interface se voit sans recompiler.
fn ui_file(dir: &str, content_type: &'static str, name: &str, embedded: &'static str) -> Response {
    if cfg!(debug_assertions) {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web").join(dir).join(name);
        if let Ok(text) = std::fs::read_to_string(path) {
            return ([(CONTENT_TYPE, content_type), (CACHE_CONTROL, "no-cache")], text).into_response();
        }
    }
    page(content_type, embedded).into_response()
}

fn admin_file(content_type: &'static str, name: &str, embedded: &'static str) -> Response {
    ui_file("admin", content_type, name, embedded)
}

fn mobile_file(content_type: &'static str, name: &str, embedded: &'static str) -> Response {
    ui_file("mobile", content_type, name, embedded)
}

/// Un service worker servi sous /admin/ ou /mobile/ mais qui pilote toute l'application, à la racine.
fn service_worker(mut res: Response) -> Response {
    res.headers_mut().insert("service-worker-allowed", HeaderValue::from_static("/"));
    res
}

/// Une icône de l'application installable : elle change rarement, le navigateur la garde un jour.
fn icon(bytes: &'static [u8]) -> Response {
    ([(CONTENT_TYPE, "image/png"), (CACHE_CONTROL, "public, max-age=86400")], bytes).into_response()
}

/// Le panneau d'administration : servi à la racine d'admin.epicube.ch, et sous /admin ailleurs.
fn admin_page() -> Response {
    admin_file(HTML, "index.html", include_str!("../../web/admin/index.html"))
}

/// Le Hub mobile, la boutique d'applications : servi à la racine de mobile.epicube.ch, et sous
/// /mobile ailleurs (en développement : http://127.0.0.1:8080/mobile/).
fn mobile_page() -> Response {
    mobile_file(HTML, "index.html", include_str!("../../web/mobile/index.html"))
}

fn host_starts_with(headers: &HeaderMap, prefix: &str) -> bool {
    headers
        .get(HOST)
        .and_then(|h| h.to_str().ok())
        .is_some_and(|h| h.starts_with(prefix))
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/",
            get(|headers: HeaderMap| async move {
                if host_starts_with(&headers, "admin.") {
                    admin_page()
                } else if host_starts_with(&headers, "mobile.") {
                    mobile_page()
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
            get(|| async { service_worker(admin_file("text/javascript; charset=utf-8", "sw.js", include_str!("../../web/admin/sw.js"))) }),
        )
        .route("/admin/icons/icon-192.png", get(|| async { icon(include_bytes!("../../web/admin/icons/icon-192.png")) }))
        .route("/admin/icons/icon-512.png", get(|| async { icon(include_bytes!("../../web/admin/icons/icon-512.png")) }))
        .route("/admin/icons/maskable-512.png", get(|| async { icon(include_bytes!("../../web/admin/icons/maskable-512.png")) }))
        .route(
            "/admin/icons/apple-touch-icon.png",
            get(|| async { icon(include_bytes!("../../web/admin/icons/apple-touch-icon.png")) }),
        )
        // Hub mobile : boutique des applications Epicube (PWA). Mêmes icônes que le panneau.
        .route("/mobile", get(|| async { mobile_page() }))
        .route("/mobile/", get(|| async { mobile_page() }))
        .route(
            "/mobile/assets/store.css",
            get(|| async { mobile_file("text/css; charset=utf-8", "store.css", include_str!("../../web/mobile/store.css")) }),
        )
        .route(
            "/mobile/assets/store.js",
            get(|| async { mobile_file("text/javascript; charset=utf-8", "store.js", include_str!("../../web/mobile/store.js")) }),
        )
        .route(
            "/mobile/manifest.webmanifest",
            get(|| async {
                mobile_file("application/manifest+json", "manifest.webmanifest", include_str!("../../web/mobile/manifest.webmanifest"))
            }),
        )
        .route(
            "/mobile/sw.js",
            get(|| async { service_worker(mobile_file("text/javascript; charset=utf-8", "sw.js", include_str!("../../web/mobile/sw.js"))) }),
        )
        .route("/mobile/icons/icon-192.png", get(|| async { icon(include_bytes!("../../web/admin/icons/icon-192.png")) }))
        .route("/mobile/icons/icon-512.png", get(|| async { icon(include_bytes!("../../web/admin/icons/icon-512.png")) }))
        .route("/mobile/icons/maskable-512.png", get(|| async { icon(include_bytes!("../../web/admin/icons/maskable-512.png")) }))
        .route(
            "/mobile/icons/apple-touch-icon.png",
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
