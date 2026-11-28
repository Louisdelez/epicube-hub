//! Site web d'Epicube Hub : accueil et téléchargement, connexion, compte.
//! Les fichiers de `web/` sont intégrés à l'exécutable à la compilation.

use axum::{
    http::header::{CACHE_CONTROL, CONTENT_TYPE},
    response::IntoResponse,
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

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(|| async { page(HTML, include_str!("../../web/index.html")) }))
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
