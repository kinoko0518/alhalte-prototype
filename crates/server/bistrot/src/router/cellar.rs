//! HTTP handlers for `/cellar/*` content-addressed storage endpoints.

use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use carte::TinId;
use carte::config::AccessPolicy;
use carte::mime::{
    extension_for_mimetype, extract_meta_filename_and_mime, sanitize_download_filename,
};
use maitre_d::types::CellarListResponse;
use maitre_d::{MaitreD, MaitreDError};
use serde::Deserialize;

use super::{
    ApiResult, decode_base64_utf8_header, optional_session, parse_hex_id, require_session,
    toml_response,
};

pub(crate) fn routes(cellar_limit: usize) -> Router<MaitreD> {
    Router::new()
        .route(
            "/cellar/store",
            post(handle_cellar_store).layer(DefaultBodyLimit::max(cellar_limit)),
        )
        .route("/cellar/{hex}/meta", put(handle_cellar_set_meta))
        .route("/cellar/{hex}/abandon", delete(handle_cellar_abandon))
        .route("/cellar/{hex}/download", get(handle_cellar_download))
        .route("/cellar/list", get(handle_cellar_list))
        .route("/cellar/{hex}/claim", get(handle_cellar_claim))
}

async fn handle_cellar_store(
    State(state): State<MaitreD>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Response> {
    let session = require_session(&state, &headers)?;
    let meta_str = decode_base64_utf8_header(&headers, "x-alhalte-meta", "X-Alhalte-Meta", None)?;
    let user_id = session.user_id;
    let res = tokio::task::spawn_blocking(move || {
        let limit = state.cellar().config().bindable_bytes_limit();
        state
            .cellar()
            .store_with_meta(user_id, &body, &meta_str)
            .map_err(|e| MaitreDError::from_cellar_store(e, body.len(), limit))
    })
    .await
    .map_err(|e| MaitreDError::Internal(format!("cellar store task failed: {e}")))??;
    toml_response(StatusCode::OK, &res)
}

async fn handle_cellar_set_meta(
    State(state): State<MaitreD>,
    headers: HeaderMap,
    Path(hex): Path<String>,
    body: Bytes,
) -> ApiResult<Response> {
    let session = require_session(&state, &headers)?;
    let tin_id: TinId = parse_hex_id(&hex, "tin_id")?;
    let meta_str = std::str::from_utf8(&body)
        .map_err(|e| MaitreDError::BadRequest(format!("metadata body is not valid UTF-8: {e}")))?;
    state.cellar().set_meta(session.user_id, tin_id, meta_str)?;
    Ok(StatusCode::OK.into_response())
}

async fn handle_cellar_abandon(
    State(state): State<MaitreD>,
    headers: HeaderMap,
    Path(hex): Path<String>,
) -> ApiResult<Response> {
    let session = require_session(&state, &headers)?;
    let tin_id: TinId = parse_hex_id(&hex, "tin_id")?;
    state.cellar().abandon(session.user_id, tin_id)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[derive(Debug, Default, Deserialize)]
struct CellarDownloadQuery {
    filename: Option<String>,
    download: Option<String>,
}

fn format_content_disposition(attachment: bool, filename: &str) -> HeaderValue {
    let disp = if attachment { "attachment" } else { "inline" };
    let ascii_fallback: String = filename
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let ascii_fallback = if ascii_fallback.trim().is_empty() {
        "file".to_owned()
    } else {
        ascii_fallback
    };
    let mut encoded = String::with_capacity(filename.len() * 3);
    for byte in filename.as_bytes() {
        let is_attr_char = byte.is_ascii_alphanumeric()
            || matches!(
                byte,
                b'!' | b'#' | b'$' | b'&' | b'+' | b'-' | b'.' | b'^' | b'_' | b'`' | b'|' | b'~'
            );
        if is_attr_char {
            encoded.push(*byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    let header_str = format!("{disp}; filename=\"{ascii_fallback}\"; filename*=UTF-8''{encoded}");
    HeaderValue::from_str(&header_str)
        .unwrap_or_else(|_| HeaderValue::from_static("inline; filename=\"file\""))
}

async fn handle_cellar_download(
    State(state): State<MaitreD>,
    headers: HeaderMap,
    Path(hex): Path<String>,
    Query(query): Query<CellarDownloadQuery>,
) -> ApiResult<Response> {
    let policy = state.cellar().config().asset_policy;
    let session = optional_session(&state, &headers)?;
    if policy == AccessPolicy::Private && session.is_none() {
        return Err(MaitreDError::Unauthorized.into());
    }

    let tin_id: TinId = parse_hex_id(&hex, "tin_id")?;
    let viewer_uid = session.as_ref().map(|s| s.user_id);
    let (bytes, meta_opt) = tokio::task::spawn_blocking(move || -> Result<_, MaitreDError> {
        let bytes = state.cellar().download(tin_id)?;
        let meta_opt = state
            .cellar()
            .lookup_meta(tin_id, viewer_uid)
            .ok()
            .flatten();
        Ok((bytes, meta_opt))
    })
    .await
    .map_err(|e| MaitreDError::Internal(format!("cellar download task failed: {e}")))??;
    let (meta_filename, meta_mime) = meta_opt
        .as_deref()
        .map(extract_meta_filename_and_mime)
        .unwrap_or((None, None));

    let resolved_name = query
        .filename
        .as_deref()
        .and_then(sanitize_download_filename)
        .or(meta_filename)
        .unwrap_or_else(|| {
            let ext = meta_mime
                .as_deref()
                .map(extension_for_mimetype)
                .filter(|&e| e != "bin");
            let short_hex = &tin_id.to_hex()[..16];
            match ext {
                Some(e) => format!("{short_hex}.{e}"),
                None => short_hex.to_string(),
            }
        });

    let force_attachment = matches!(
        query.download.as_deref().map(str::trim),
        Some("1" | "true" | "yes")
    );
    let content_disposition = format_content_disposition(force_attachment, &resolved_name);
    let cache_control = if force_attachment {
        "no-store"
    } else {
        match policy {
            AccessPolicy::Public => "public, max-age=31536000, immutable",
            AccessPolicy::Private => "private, max-age=31536000, immutable",
        }
    };

    let mut resp = (
        StatusCode::OK,
        [
            (CONTENT_TYPE, "application/octet-stream"),
            (CACHE_CONTROL, cache_control),
        ],
        bytes,
    )
        .into_response();
    resp.headers_mut()
        .insert(CONTENT_DISPOSITION, content_disposition);
    Ok(resp)
}

async fn handle_cellar_list(
    State(state): State<MaitreD>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let session = require_session(&state, &headers)?;
    let tins = state.cellar().list(session.user_id)?;
    toml_response(StatusCode::OK, &CellarListResponse { tins })
}

async fn handle_cellar_claim(
    State(state): State<MaitreD>,
    headers: HeaderMap,
    Path(hex): Path<String>,
) -> ApiResult<Response> {
    if state.cellar().config().asset_policy == AccessPolicy::Private {
        let _ = require_session(&state, &headers)?;
    }
    let tin_id: TinId = parse_hex_id(&hex, "tin_id")?;
    if state.cellar().claim(tin_id)? {
        Ok(StatusCode::OK.into_response())
    } else {
        Err(MaitreDError::NotFound(format!("tin {tin_id} not found")).into())
    }
}
