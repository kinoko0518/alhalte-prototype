//! Unified HTTP router for `bistrot` covering `/maitre-d/*`, `/cellar/*`,
//! `/banquette/{room}/*`, and optional Argenterie SPA serving.

mod banquette;
mod cellar;
mod maitre_d;
mod spa;

use ::banquette::BanquetteError;
use ::cellar::CellarError;
use ::maitre_d::{ActiveSession, MaitreD, MaitreDError, SESSION_COOKIE_NAME};
use axum::Router;
use axum::extract::Request;
use axum::http::header::{CONTENT_TYPE, SET_COOKIE};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use carte::SessionId;
use serde::Serialize;

/// HTTP response error wrapper translating [`MaitreDError`] into HTTP status codes.
pub(crate) struct ApiError(pub(crate) MaitreDError);

impl From<MaitreDError> for ApiError {
    fn from(err: MaitreDError) -> Self {
        Self(err)
    }
}

impl From<CellarError> for ApiError {
    fn from(err: CellarError) -> Self {
        Self(MaitreDError::Cellar(err))
    }
}

impl ApiError {
    fn status_code(&self) -> StatusCode {
        match &self.0 {
            MaitreDError::Unauthorized => StatusCode::UNAUTHORIZED,
            MaitreDError::Forbidden(_) => StatusCode::FORBIDDEN,
            MaitreDError::NotFound(_) => StatusCode::NOT_FOUND,
            MaitreDError::Conflict(_) => StatusCode::CONFLICT,
            MaitreDError::BadRequest(_) | MaitreDError::Core(_) => StatusCode::BAD_REQUEST,
            MaitreDError::PayloadTooLarge(_) => StatusCode::PAYLOAD_TOO_LARGE,
            MaitreDError::InsufficientStorage(_) => StatusCode::INSUFFICIENT_STORAGE,
            MaitreDError::ServiceUnavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
            MaitreDError::RateLimited => StatusCode::TOO_MANY_REQUESTS,
            MaitreDError::Cellar(CellarError::NotFound) => StatusCode::NOT_FOUND,
            MaitreDError::Cellar(CellarError::QuotaExceeded { .. }) => {
                StatusCode::INSUFFICIENT_STORAGE
            }
            MaitreDError::Cellar(CellarError::InvalidMeta(_) | CellarError::Core(_)) => {
                StatusCode::BAD_REQUEST
            }
            MaitreDError::Banquette(BanquetteError::Forbidden) => StatusCode::FORBIDDEN,
            MaitreDError::Banquette(BanquetteError::NotFound(_)) => StatusCode::NOT_FOUND,
            MaitreDError::Banquette(BanquetteError::BadRequest(_) | BanquetteError::Core(_)) => {
                StatusCode::BAD_REQUEST
            }
            MaitreDError::Banquette(BanquetteError::LimitExceeded(_)) => {
                StatusCode::PAYLOAD_TOO_LARGE
            }
            MaitreDError::Banquette(BanquetteError::RateLimited) => StatusCode::TOO_MANY_REQUESTS,
            MaitreDError::Banquette(BanquetteError::Closed) => StatusCode::SERVICE_UNAVAILABLE,
            MaitreDError::MissingPepper
            | MaitreDError::PasswordHash(_)
            | MaitreDError::Db(_)
            | MaitreDError::Io(_)
            | MaitreDError::Cellar(_)
            | MaitreDError::Banquette(_)
            | MaitreDError::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status_code(), self.0.to_string()).into_response()
    }
}

pub(crate) type ApiResult<T> = Result<T, ApiError>;

/// Builds the complete HTTP [`Router`] combining API routes and optional Argenterie SPA serving.
pub fn build_app(state: MaitreD) -> Router {
    let api_router = build_api_router(state.clone());
    match state.config().restaurant.web_root.clone() {
        Some(web_root) => spa::attach_spa(api_router, web_root),
        None => api_router,
    }
}

/// Builds the API-only Axum [`Router`] (`/maitre-d/*`, `/cellar/*`, `/banquette/{room}/*`).
pub fn build_api_router(state: MaitreD) -> Router {
    let cellar_limit = state
        .config()
        .cellar
        .bindable_bytes_limit()
        .saturating_add(1024 * 1024)
        .clamp(4 * 1024 * 1024, 128 * 1024 * 1024) as usize;
    let register_limit = cellar_limit.saturating_mul(2);
    let import_zip_limit = state.config().maitre_d.import_zip_limit_bytes();

    Router::new()
        .merge(maitre_d::routes(register_limit, import_zip_limit))
        .merge(cellar::routes(cellar_limit))
        .merge(banquette::routes())
        .layer(middleware::from_fn(csrf_middleware))
        .with_state(state)
}

async fn csrf_middleware(req: Request, next: Next) -> Result<Response, ApiError> {
    if !check_csrf(req.method(), req.headers()) {
        return Err(MaitreDError::Forbidden(
            "CSRF check failed: require Content-Type application/toml, application/octet-stream, or application/zip, or X-Alhalte-CSRF: 1"
                .into(),
        )
        .into());
    }
    Ok(next.run(req).await)
}

fn check_csrf(method: &Method, headers: &HeaderMap) -> bool {
    if !matches!(*method, Method::POST | Method::PUT | Method::DELETE) {
        return true;
    }
    if let Some(csrf_val) = headers.get("x-alhalte-csrf")
        && csrf_val.to_str().is_ok_and(|s| s.trim() == "1")
    {
        return true;
    }
    if let Some(ct_val) = headers.get(http::header::CONTENT_TYPE)
        && let Ok(ct_str) = ct_val.to_str()
    {
        let normalized = ct_str.trim().to_ascii_lowercase();
        if normalized.starts_with("application/toml")
            || normalized.starts_with("application/octet-stream")
            || normalized.starts_with("application/zip")
        {
            return true;
        }
    }
    false
}

pub(crate) fn extract_session_id(headers: &HeaderMap) -> Option<SessionId> {
    parse_cookie_session(headers).or_else(|| parse_bearer_session(headers))
}

fn parse_cookie_session(headers: &HeaderMap) -> Option<SessionId> {
    for value in headers.get_all(http::header::COOKIE) {
        let Ok(raw) = value.to_str() else {
            continue;
        };
        for pair in raw.split(';') {
            let Some((name, val)) = pair.trim().split_once('=') else {
                continue;
            };
            if name.trim() == SESSION_COOKIE_NAME
                && let Ok(sid) = val.trim().parse::<SessionId>()
            {
                return Some(sid);
            }
        }
    }
    None
}

fn parse_bearer_session(headers: &HeaderMap) -> Option<SessionId> {
    let auth = headers.get(http::header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = auth.trim().split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    token.trim().parse::<SessionId>().ok()
}

pub(crate) fn optional_session(
    state: &MaitreD,
    headers: &HeaderMap,
) -> ApiResult<Option<ActiveSession>> {
    let Some(sid) = extract_session_id(headers) else {
        return Ok(None);
    };
    Ok(state.resolve_session(sid)?)
}

pub(crate) fn require_session(state: &MaitreD, headers: &HeaderMap) -> ApiResult<ActiveSession> {
    optional_session(state, headers)?.ok_or_else(|| ApiError(MaitreDError::Unauthorized))
}

fn format_session_cookie(value: &str, clear: bool, secure: bool) -> String {
    let max_age = if clear { "; Max-Age=0" } else { "" };
    let sec = if secure { "; Secure" } else { "" };
    format!("{SESSION_COOKIE_NAME}={value}; HttpOnly; SameSite=Lax; Path=/{max_age}{sec}")
}

pub(crate) fn build_session_cookie(session_id: SessionId, secure: bool) -> String {
    format_session_cookie(&session_id.to_hex(), false, secure)
}

pub(crate) fn build_clear_session_cookie(secure: bool) -> String {
    format_session_cookie("", true, secure)
}

pub(crate) fn attach_cookie(mut resp: Response, cookie: &str) -> ApiResult<Response> {
    let val = HeaderValue::from_str(cookie)
        .map_err(|e| MaitreDError::Internal(format!("invalid Set-Cookie header: {e}")))?;
    resp.headers_mut().append(SET_COOKIE, val);
    Ok(resp)
}

pub(crate) fn parse_toml_body<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> ApiResult<T> {
    let s = std::str::from_utf8(bytes)
        .map_err(|e| MaitreDError::BadRequest(format!("request body is not valid UTF-8: {e}")))?;
    Ok(toml::from_str(s)
        .map_err(|e| MaitreDError::BadRequest(format!("invalid TOML body: {e}")))?)
}

pub(crate) fn toml_response<T: Serialize>(status: StatusCode, value: &T) -> ApiResult<Response> {
    let body = toml::to_string(value)
        .map_err(|e| MaitreDError::Internal(format!("failed to serialize TOML response: {e}")))?;
    Ok((
        status,
        [(CONTENT_TYPE, "application/toml; charset=utf-8")],
        body,
    )
        .into_response())
}

pub(crate) fn parse_hex_id<T: std::str::FromStr>(raw: &str, kind: &'static str) -> ApiResult<T>
where
    T::Err: std::fmt::Display,
{
    Ok(raw
        .parse::<T>()
        .map_err(|e| MaitreDError::BadRequest(format!("invalid {kind}: {e}")))?)
}

pub(crate) fn decode_base64_utf8_header(
    headers: &HeaderMap,
    header_lower: &str,
    display_name: &str,
    max_decoded_bytes: Option<usize>,
) -> ApiResult<String> {
    let Some(val) = headers.get(header_lower) else {
        return Ok(String::new());
    };
    let raw = val.to_str().map_err(|e| {
        MaitreDError::BadRequest(format!("{display_name} header must be valid ASCII: {e}"))
    })?;
    let decoded = STANDARD
        .decode(raw.trim())
        .map_err(|e| MaitreDError::BadRequest(format!("invalid base64 in {display_name}: {e}")))?;
    if let Some(limit) = max_decoded_bytes
        && decoded.len() > limit
    {
        return Err(MaitreDError::BadRequest(format!(
            "{display_name} decoded size {} exceeds limit {limit}",
            decoded.len()
        ))
        .into());
    }
    Ok(String::from_utf8(decoded).map_err(|e| {
        MaitreDError::BadRequest(format!("{display_name} must decode to valid UTF-8: {e}"))
    })?)
}
