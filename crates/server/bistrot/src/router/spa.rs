//! Static Argenterie SPA fallback routes for `bistrot`.

use std::path::PathBuf;

use axum::Router;
use axum::http::StatusCode;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use tower_http::services::ServeDir;

pub(crate) fn attach_spa(api_router: Router, web_root: PathBuf) -> Router {
    let index_path = web_root.join("index.html");
    let index_for_home = index_path.clone();
    let index_for_room = index_path.clone();
    let index_for_room_slash = index_path;

    let spa_routes = Router::new()
        .route("/", get(move || serve_index_html(index_for_home.clone())))
        .route(
            "/banquette/{room}",
            get(move || serve_index_html(index_for_room.clone())),
        )
        .route(
            "/banquette/{room}/",
            get(move || serve_index_html(index_for_room_slash.clone())),
        );

    api_router
        .merge(spa_routes)
        .fallback_service(ServeDir::new(web_root))
}

async fn serve_index_html(path: PathBuf) -> Response {
    match tokio::fs::read(&path).await {
        Ok(bytes) => (
            StatusCode::OK,
            [
                (CONTENT_TYPE, "text/html; charset=utf-8"),
                (CACHE_CONTROL, "no-cache"),
            ],
            bytes,
        )
            .into_response(),
        Err(_) => (StatusCode::NOT_FOUND, "Argenterie index.html not found").into_response(),
    }
}
