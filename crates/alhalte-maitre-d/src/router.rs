//! Axum HTTP router and request handlers for `alhalte-maitre-d`, `alhalte-cellar`,
//! and `alhalte-banquette`.

use std::collections::BTreeMap;
use std::convert::Infallible;

use alhalte_banquette::{BanquetteHandle, remove_sqlite_files};
use alhalte_core::config::AccessPolicy;
use alhalte_core::{Address64, ManifestId, RoomId, SessionId, TinId, UserId};
use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, Request, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE, SET_COOKIE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::MaitreD;
use crate::auth::{
    build_clear_session_cookie, build_session_cookie, check_csrf, extract_session_id,
    hash_password, validate_username, verify_password,
};
use crate::db::ActiveSession;
use crate::error::MaitreDError;
use crate::types::{
    AuthRequest, AuthResponse, CatchupQuery, CellarListResponse, ChannelCatchupResponse,
    CurrentResponse, ManifestListResponse, ManifestNewResponse, MembersResponse, NewRoomRequest,
    NewRoomResponse, RegisterRequest, RegisterResponse, RequirementResponse, RoomListResponse,
    SnapshotGetRequest, SnapshotGetResponse, SnapshotTakeRequest, SnapshotTakeResponse,
    StateMutateRequest, StateMutateResponse, StateReadResponse, UpdateAccountRequest,
    UpdateRoomMetaRequest, UserProfile, UsersBatchRequest, UsersBatchResponse,
};

const MAX_USERS_BATCH: usize = 128;
const MAX_ROOM_META_BYTES: usize = 1024;
const ICON_META: &str = "filename = \"icon.webp\"\nmimetype = \"image/webp\"\n";

/// Builds the complete Axum [`Router`] for `maitre-d`, `cellar`, and `banquette` APIs.
pub(crate) fn build_router(state: MaitreD) -> Router {
    let cellar_limit = state
        .config()
        .cellar
        .bindable_bytes_limit()
        .saturating_add(1024 * 1024)
        .clamp(4 * 1024 * 1024, 128 * 1024 * 1024) as usize;
    let register_limit = cellar_limit.saturating_mul(2);
    let import_zip_limit = state.config().maitre_d.import_zip_limit_bytes();

    Router::new()
        // maitre-d endpoints
        .route("/maitre-d/requirement", get(handle_requirement))
        .route(
            "/maitre-d/register",
            post(handle_register).layer(DefaultBodyLimit::max(register_limit)),
        )
        .route("/maitre-d/auth", post(handle_auth))
        .route("/maitre-d/current", get(handle_current))
        .route(
            "/maitre-d/account",
            put(handle_update_account).layer(DefaultBodyLimit::max(register_limit)),
        )
        .route("/maitre-d/logout", post(handle_logout))
        .route("/maitre-d/new-room", post(handle_new_room))
        .route(
            "/maitre-d/import-room",
            post(handle_import_room).layer(DefaultBodyLimit::max(import_zip_limit)),
        )
        .route("/maitre-d/list", get(handle_list_rooms))
        .route("/maitre-d/room/{room}/meta", put(handle_update_room_meta))
        .route("/maitre-d/room/{room}/delete", delete(handle_delete_room))
        .route("/maitre-d/user/{username}", get(handle_get_user))
        .route("/maitre-d/users", post(handle_users_batch))
        // cellar endpoints
        .route(
            "/cellar/store",
            post(handle_cellar_store).layer(DefaultBodyLimit::max(cellar_limit)),
        )
        .route("/cellar/{hex}/meta", put(handle_cellar_set_meta))
        .route("/cellar/{hex}/abandon", delete(handle_cellar_abandon))
        .route("/cellar/{hex}/download", get(handle_cellar_download))
        .route("/cellar/list", get(handle_cellar_list))
        .route("/cellar/{hex}/claim", get(handle_cellar_claim))
        // banquette endpoints
        .route("/banquette/{room}/manifest/list", get(handle_manifest_list))
        .route("/banquette/{room}/manifest/new", post(handle_manifest_new))
        .route(
            "/banquette/{room}/manifest/{hex}/set",
            put(handle_manifest_set),
        )
        .route(
            "/banquette/{room}/channel/{hex}/append",
            post(handle_channel_append),
        )
        .route(
            "/banquette/{room}/channel/{hex}/catchup",
            get(handle_channel_catchup),
        )
        .route("/banquette/{room}/state/{hex}/read", get(handle_state_read))
        .route(
            "/banquette/{room}/state/{hex}/mutate",
            post(handle_state_mutate),
        )
        .route(
            "/banquette/{room}/state/{hex}/snapshot/take",
            post(handle_state_snapshot_take),
        )
        .route(
            "/banquette/{room}/state/{hex}/snapshot/get",
            post(handle_state_snapshot_get),
        )
        .route("/banquette/{room}/backup", get(handle_backup))
        .route("/banquette/{room}/notify", get(handle_notify))
        .route("/banquette/{room}/members", get(handle_members))
        .layer(middleware::from_fn(csrf_middleware))
        .with_state(state)
}

async fn csrf_middleware(req: Request, next: Next) -> Result<Response, MaitreDError> {
    if !check_csrf(req.method(), req.headers()) {
        return Err(MaitreDError::Forbidden(
            "CSRF check failed: require Content-Type application/toml, application/octet-stream, or application/zip, or X-Alhalte-CSRF: 1"
                .into(),
        ));
    }
    Ok(next.run(req).await)
}

fn optional_session(
    state: &MaitreD,
    headers: &HeaderMap,
) -> Result<Option<ActiveSession>, MaitreDError> {
    let Some(sid) = extract_session_id(headers) else {
        return Ok(None);
    };
    state.db().resolve_session(sid)
}

fn require_session(state: &MaitreD, headers: &HeaderMap) -> Result<ActiveSession, MaitreDError> {
    optional_session(state, headers)?.ok_or(MaitreDError::Unauthorized)
}

fn require_public_policy(policy: AccessPolicy, message: &str) -> Result<(), MaitreDError> {
    if policy == AccessPolicy::Private {
        return Err(MaitreDError::Forbidden(message.to_string()));
    }
    Ok(())
}

fn require_room_owner(
    state: &MaitreD,
    headers: &HeaderMap,
    room: &str,
    forbidden_msg: &str,
) -> Result<RoomId, MaitreDError> {
    let session = require_session(state, headers)?;
    let room_id: RoomId = parse_hex_id(room, "room_id")?;
    let owner = state
        .db()
        .find_room_owner(room_id)?
        .ok_or_else(|| MaitreDError::NotFound(format!("room {room_id} not found")))?;
    if owner != session.user_id {
        return Err(MaitreDError::Forbidden(forbidden_msg.to_string()));
    }
    Ok(room_id)
}

async fn resolve_room(
    state: &MaitreD,
    headers: &HeaderMap,
    room: &str,
) -> Result<(RoomId, Option<UserId>, BanquetteHandle), MaitreDError> {
    let room_id: RoomId = parse_hex_id(room, "room_id")?;
    let user = optional_session(state, headers)?.map(|s| s.user_id);
    let handle = state.rooms().get_or_spawn(state.db(), room_id).await?;
    Ok((room_id, user, handle))
}

async fn resolve_room_addr(
    state: &MaitreD,
    headers: &HeaderMap,
    room: &str,
    hex: &str,
) -> Result<(Address64, Option<UserId>, BanquetteHandle), MaitreDError> {
    let (_, user, handle) = resolve_room(state, headers, room).await?;
    let addr: Address64 = parse_hex_id(hex, "address64")?;
    Ok((addr, user, handle))
}

fn attach_cookie(mut resp: Response, cookie: &str) -> Result<Response, MaitreDError> {
    let val = HeaderValue::from_str(cookie)
        .map_err(|e| MaitreDError::Internal(format!("invalid Set-Cookie header: {e}")))?;
    resp.headers_mut().append(SET_COOKIE, val);
    Ok(resp)
}

fn parse_toml_body<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, MaitreDError> {
    let s = std::str::from_utf8(bytes)
        .map_err(|e| MaitreDError::BadRequest(format!("request body is not valid UTF-8: {e}")))?;
    toml::from_str(s).map_err(|e| MaitreDError::BadRequest(format!("invalid TOML body: {e}")))
}

fn toml_response<T: Serialize>(status: StatusCode, value: &T) -> Result<Response, MaitreDError> {
    let body = toml::to_string(value)
        .map_err(|e| MaitreDError::Internal(format!("failed to serialize TOML response: {e}")))?;
    Ok((
        status,
        [(CONTENT_TYPE, "application/toml; charset=utf-8")],
        body,
    )
        .into_response())
}

fn parse_hex_id<T: std::str::FromStr>(raw: &str, kind: &'static str) -> Result<T, MaitreDError>
where
    T::Err: std::fmt::Display,
{
    raw.parse::<T>()
        .map_err(|e| MaitreDError::BadRequest(format!("invalid {kind}: {e}")))
}

fn decode_icon_base64(raw: &str) -> Result<Vec<u8>, MaitreDError> {
    let trimmed = raw.trim();
    let b64_part = if let Some(after_scheme) = trimmed.strip_prefix("data:") {
        let Some((_, data)) = after_scheme.split_once(";base64,") else {
            return Err(MaitreDError::BadRequest(
                "invalid data URI for icon: expected ';base64,'".into(),
            ));
        };
        data
    } else {
        trimmed
    };
    let b64_trimmed = b64_part.trim();
    if b64_trimmed.is_empty() {
        return Err(MaitreDError::BadRequest(
            "icon base64 data must not be empty".into(),
        ));
    }
    STANDARD
        .decode(b64_trimmed)
        .map_err(|e| MaitreDError::BadRequest(format!("invalid base64 icon: {e}")))
}

fn store_account_icon(
    state: &MaitreD,
    user_id: UserId,
    bytes: &[u8],
) -> Result<TinId, MaitreDError> {
    let limit = state.cellar().config().bindable_bytes_limit();
    let stored = state
        .cellar()
        .store_with_meta(user_id, bytes, ICON_META)
        .map_err(|e| MaitreDError::from_cellar_store(e, bytes.len(), limit))?;
    Ok(stored.tin_id)
}

fn current_response_from(profile: UserProfile, expired_at: i64) -> CurrentResponse {
    CurrentResponse {
        user_id: profile.user_id,
        username: profile.username,
        dispname: profile.dispname,
        icon: profile.icon,
        expired_at,
    }
}

// ---------------------------------------------------------------------------
// maitre-d handlers
// ---------------------------------------------------------------------------

async fn handle_requirement(State(state): State<MaitreD>) -> Result<Response, MaitreDError> {
    require_public_policy(
        state.config().maitre_d.account_policy,
        "account registration is disabled (account-policy = private)",
    )?;
    toml_response(StatusCode::OK, &RequirementResponse::default())
}

async fn handle_register(
    State(state): State<MaitreD>,
    body: Bytes,
) -> Result<Response, MaitreDError> {
    require_public_policy(
        state.config().maitre_d.account_policy,
        "account registration is disabled (account-policy = private)",
    )?;

    let req: RegisterRequest = parse_toml_body(&body)?;
    if !validate_username(&req.username) {
        return Err(MaitreDError::BadRequest(
            "username must match [a-z0-9_]{3,32}".into(),
        ));
    }
    if req.password.is_empty() {
        return Err(MaitreDError::BadRequest(
            "password must not be empty".into(),
        ));
    }
    if req.dispname.trim().is_empty() {
        return Err(MaitreDError::BadRequest(
            "dispname must not be empty".into(),
        ));
    }

    if state.db().username_exists(&req.username)? {
        return Err(MaitreDError::Conflict(format!(
            "username '{}' already exists",
            req.username
        )));
    }

    let icon_bytes = req.icon.as_deref().map(decode_icon_base64).transpose()?;
    let user_id = UserId::random()?;
    let pwdhash = hash_password(&req.password, state.pepper())?;
    let icon_tin = icon_bytes
        .as_deref()
        .map(|bytes| store_account_icon(&state, user_id, bytes))
        .transpose()?;

    if let Err(err) =
        state
            .db()
            .insert_account(user_id, &req.username, &pwdhash, &req.dispname, icon_tin)
    {
        if let Some(tin) = icon_tin {
            let _ = state.cellar().abandon(user_id, tin);
        }
        return Err(err);
    }

    toml_response(
        StatusCode::CREATED,
        &RegisterResponse {
            user_id,
            username: req.username,
            dispname: req.dispname,
            icon: icon_tin,
        },
    )
}

async fn handle_auth(State(state): State<MaitreD>, body: Bytes) -> Result<Response, MaitreDError> {
    let req: AuthRequest = parse_toml_body(&body)?;
    let account = state
        .db()
        .find_account_by_username(&req.username)?
        .ok_or(MaitreDError::Unauthorized)?;

    if !verify_password(&req.password, &account.pwdhash, state.pepper())? {
        return Err(MaitreDError::Unauthorized);
    }

    let session_id = SessionId::random()?;
    let expired_at = Timestamp::now()
        .as_second()
        .saturating_add(state.config().maitre_d.session_ttl_secs);
    state
        .db()
        .insert_session(session_id, account.user_id, expired_at)?;

    let cookie = build_session_cookie(session_id, state.config().restaurant.secure_cookie);
    let resp = toml_response(
        StatusCode::OK,
        &AuthResponse {
            session_id,
            user_id: account.user_id,
            username: account.username,
            dispname: account.dispname,
            icon: account.icon,
            expired_at,
        },
    )?;
    attach_cookie(resp, &cookie)
}

async fn handle_current(
    State(state): State<MaitreD>,
    headers: HeaderMap,
) -> Result<Response, MaitreDError> {
    let session = require_session(&state, &headers)?;
    let profile = state
        .db()
        .find_profile_by_id(session.user_id)?
        .ok_or(MaitreDError::Unauthorized)?;

    toml_response(
        StatusCode::OK,
        &current_response_from(profile, session.expired_at),
    )
}

async fn handle_update_account(
    State(state): State<MaitreD>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, MaitreDError> {
    let session = require_session(&state, &headers)?;
    let req: UpdateAccountRequest = parse_toml_body(&body)?;
    if let Some(ref dispname) = req.dispname
        && dispname.trim().is_empty()
    {
        return Err(MaitreDError::BadRequest(
            "dispname must not be empty".into(),
        ));
    }

    let icon_update = match req.icon.as_deref() {
        None => None,
        Some(raw) if raw.trim().is_empty() => Some(None),
        Some(raw) => {
            let bytes = decode_icon_base64(raw)?;
            Some(Some(store_account_icon(&state, session.user_id, &bytes)?))
        }
    };

    let profile =
        state
            .db()
            .update_account_profile(session.user_id, req.dispname.as_deref(), icon_update)?;

    toml_response(
        StatusCode::OK,
        &current_response_from(profile, session.expired_at),
    )
}

async fn handle_logout(
    State(state): State<MaitreD>,
    headers: HeaderMap,
) -> Result<Response, MaitreDError> {
    let session = require_session(&state, &headers)?;
    state.db().delete_session(session.session_id)?;

    let clear_cookie = build_clear_session_cookie(state.config().restaurant.secure_cookie);
    attach_cookie(StatusCode::NO_CONTENT.into_response(), &clear_cookie)
}

async fn handle_new_room(
    State(state): State<MaitreD>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, MaitreDError> {
    require_public_policy(
        state.config().maitre_d.room_policy,
        "room creation is disabled (room-policy = private)",
    )?;

    let session = require_session(&state, &headers)?;
    let req: NewRoomRequest = if body.is_empty() {
        NewRoomRequest::default()
    } else {
        parse_toml_body(&body)?
    };

    let room_id = RoomId::random()?;
    state.db().create_room(
        room_id,
        &req.room_meta,
        session.user_id,
        state.config().maitre_d.banquette_capacity,
    )?;

    if let Err(err) = state.rooms().init_room(room_id, session.user_id).await {
        let _ = state.db().delete_room(room_id);
        return Err(err);
    }

    toml_response(StatusCode::CREATED, &NewRoomResponse { room_id })
}

async fn handle_import_room(
    State(state): State<MaitreD>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, MaitreDError> {
    require_public_policy(
        state.config().maitre_d.room_policy,
        "room creation is disabled (room-policy = private)",
    )?;

    let session = require_session(&state, &headers)?;
    let room_meta = decode_base64_utf8_header(
        &headers,
        "x-alhalte-room-meta",
        "X-Alhalte-Room-Meta",
        Some(MAX_ROOM_META_BYTES),
    )?;
    let limit_bytes = state.config().maitre_d.import_zip_limit_bytes();
    if body.len() > limit_bytes {
        return Err(MaitreDError::PayloadTooLarge(format!(
            "import ZIP size {} exceeds import-zip-limit {limit_bytes}",
            body.len()
        )));
    }

    let capacity = state.config().maitre_d.banquette_capacity;
    state.db().check_room_capacity(capacity)?;

    let room_id = RoomId::random()?;
    let db_path = state.rooms().db_path(room_id);

    alhalte_banquette::import_room_zip(&db_path, &state.config().banquette, session.user_id, &body)
        .map_err(|e| MaitreDError::from_banquette(e, false))?;

    if let Err(err) = state
        .db()
        .create_room(room_id, &room_meta, session.user_id, capacity)
    {
        remove_sqlite_files(&db_path);
        return Err(err);
    }

    toml_response(StatusCode::CREATED, &NewRoomResponse { room_id })
}

async fn handle_list_rooms(
    State(state): State<MaitreD>,
    headers: HeaderMap,
) -> Result<Response, MaitreDError> {
    let session = require_session(&state, &headers)?;
    let rooms = state.db().list_rooms_by_owner(session.user_id)?;
    toml_response(StatusCode::OK, &RoomListResponse { rooms })
}

async fn handle_update_room_meta(
    State(state): State<MaitreD>,
    headers: HeaderMap,
    Path(room): Path<String>,
    body: Bytes,
) -> Result<Response, MaitreDError> {
    let room_id = require_room_owner(
        &state,
        &headers,
        &room,
        "only the room owner can update room metadata",
    )?;
    let req: UpdateRoomMetaRequest = parse_toml_body(&body)?;
    if req.room_meta.len() > MAX_ROOM_META_BYTES {
        return Err(MaitreDError::BadRequest(format!(
            "room_meta exceeds {MAX_ROOM_META_BYTES} bytes"
        )));
    }

    state.db().update_room_meta(room_id, &req.room_meta)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

async fn handle_delete_room(
    State(state): State<MaitreD>,
    headers: HeaderMap,
    Path(room): Path<String>,
) -> Result<Response, MaitreDError> {
    let room_id = require_room_owner(
        &state,
        &headers,
        &room,
        "only the room owner can delete this room",
    )?;

    // Delete the DB row first so concurrent requests cannot respawn the actor,
    // then shut down the active actor before removing its SQLite files.
    state.db().delete_room(room_id)?;
    state.rooms().evict_room(room_id).await;
    remove_sqlite_files(&state.rooms().db_path(room_id));

    Ok(StatusCode::NO_CONTENT.into_response())
}

async fn handle_get_user(
    State(state): State<MaitreD>,
    headers: HeaderMap,
    Path(username): Path<String>,
) -> Result<Response, MaitreDError> {
    let _session = require_session(&state, &headers)?;
    if !validate_username(&username) {
        return Err(MaitreDError::BadRequest(
            "username must match [a-z0-9_]{3,32}".into(),
        ));
    }

    let account = state
        .db()
        .find_account_by_username(&username)?
        .ok_or_else(|| MaitreDError::NotFound(format!("user '{username}' not found")))?;

    toml_response(
        StatusCode::OK,
        &UserProfile {
            user_id: account.user_id,
            username: account.username,
            dispname: account.dispname,
            icon: account.icon,
        },
    )
}

async fn handle_users_batch(
    State(state): State<MaitreD>,
    body: Bytes,
) -> Result<Response, MaitreDError> {
    let req: UsersBatchRequest = parse_toml_body(&body)?;
    if req.user_ids.len() > MAX_USERS_BATCH {
        return Err(MaitreDError::BadRequest(format!(
            "user_ids count {} exceeds maximum {MAX_USERS_BATCH}",
            req.user_ids.len()
        )));
    }
    let users = state.db().resolve_profiles_batch(&req.user_ids)?;
    toml_response(StatusCode::OK, &UsersBatchResponse { users })
}

// ---------------------------------------------------------------------------
// cellar handlers
// ---------------------------------------------------------------------------

fn decode_base64_utf8_header(
    headers: &HeaderMap,
    header_lower: &str,
    display_name: &str,
    max_decoded_bytes: Option<usize>,
) -> Result<String, MaitreDError> {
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
        )));
    }
    String::from_utf8(decoded).map_err(|e| {
        MaitreDError::BadRequest(format!("{display_name} must decode to valid UTF-8: {e}"))
    })
}

async fn handle_cellar_store(
    State(state): State<MaitreD>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, MaitreDError> {
    let session = require_session(&state, &headers)?;
    let meta_str = decode_base64_utf8_header(&headers, "x-alhalte-meta", "X-Alhalte-Meta", None)?;
    let limit = state.cellar().config().bindable_bytes_limit();
    let res = state
        .cellar()
        .store_with_meta(session.user_id, &body, &meta_str)
        .map_err(|e| MaitreDError::from_cellar_store(e, body.len(), limit))?;

    toml_response(StatusCode::OK, &res)
}

async fn handle_cellar_set_meta(
    State(state): State<MaitreD>,
    headers: HeaderMap,
    Path(hex): Path<String>,
    body: Bytes,
) -> Result<Response, MaitreDError> {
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
) -> Result<Response, MaitreDError> {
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

fn sanitize_download_filename(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let cleaned: String = trimmed
        .chars()
        .filter(|c| !c.is_control() && *c != '/' && *c != '\\')
        .collect();
    let cleaned = cleaned.trim().trim_matches('.');
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned.chars().take(180).collect())
    }
}

fn ext_from_mimetype(mime: &str) -> &'static str {
    match mime.trim().to_ascii_lowercase().as_str() {
        "image/png" => ".png",
        "image/jpeg" | "image/jpg" => ".jpg",
        "image/webp" => ".webp",
        "image/gif" => ".gif",
        "image/avif" => ".avif",
        "image/svg+xml" => ".svg",
        "audio/mpeg" | "audio/mp3" => ".mp3",
        "audio/ogg" => ".ogg",
        "audio/opus" => ".opus",
        "audio/wav" | "audio/x-wav" => ".wav",
        "audio/flac" => ".flac",
        "audio/mp4" | "audio/m4a" | "audio/aac" => ".m4a",
        "video/mp4" => ".mp4",
        "video/webm" => ".webm",
        "application/pdf" => ".pdf",
        "application/zip" => ".zip",
        "text/plain" => ".txt",
        _ => "",
    }
}

fn extract_meta_filename_and_mime(meta_toml: &str) -> (Option<String>, Option<String>) {
    let Ok(val) = toml::from_str::<toml::Value>(meta_toml) else {
        return (None, None);
    };
    let filename = val
        .get("filename")
        .and_then(|v| v.as_str())
        .and_then(sanitize_download_filename);
    let mimetype = val
        .get("mimetype")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    (filename, mimetype)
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
) -> Result<Response, MaitreDError> {
    let policy = state.cellar().config().asset_policy;
    let session = optional_session(&state, &headers)?;
    if policy == AccessPolicy::Private && session.is_none() {
        return Err(MaitreDError::Unauthorized);
    }

    let tin_id: TinId = parse_hex_id(&hex, "tin_id")?;
    let bytes = state.cellar().download(tin_id)?;

    let meta_opt = state
        .cellar()
        .lookup_meta(tin_id, session.as_ref().map(|s| s.user_id))
        .ok()
        .flatten();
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
            let ext = meta_mime.as_deref().map(ext_from_mimetype).unwrap_or("");
            let short_hex = &tin_id.to_hex()[..16];
            format!("{short_hex}{ext}")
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
) -> Result<Response, MaitreDError> {
    let session = require_session(&state, &headers)?;
    let tins = state.cellar().list(session.user_id)?;
    toml_response(StatusCode::OK, &CellarListResponse { tins })
}

async fn handle_cellar_claim(
    State(state): State<MaitreD>,
    headers: HeaderMap,
    Path(hex): Path<String>,
) -> Result<Response, MaitreDError> {
    if state.cellar().config().asset_policy == AccessPolicy::Private {
        let _ = require_session(&state, &headers)?;
    }
    let tin_id: TinId = parse_hex_id(&hex, "tin_id")?;
    if state.cellar().claim(tin_id)? {
        Ok(StatusCode::OK.into_response())
    } else {
        Err(MaitreDError::NotFound(format!("tin {tin_id} not found")))
    }
}

// ---------------------------------------------------------------------------
// banquette handlers
// ---------------------------------------------------------------------------

async fn handle_manifest_list(
    State(state): State<MaitreD>,
    headers: HeaderMap,
    Path(room): Path<String>,
) -> Result<Response, MaitreDError> {
    let (_, user, handle) = resolve_room(&state, &headers, &room).await?;
    let manifests = handle
        .manifest_list(user)
        .await
        .map_err(|e| MaitreDError::from_banquette(e, true))?;
    toml_response(StatusCode::OK, &ManifestListResponse { manifests })
}

async fn handle_manifest_new(
    State(state): State<MaitreD>,
    headers: HeaderMap,
    Path(room): Path<String>,
    body: Bytes,
) -> Result<Response, MaitreDError> {
    let (_, user, handle) = resolve_room(&state, &headers, &room).await?;
    let body_str = String::from_utf8(body.to_vec())
        .map_err(|e| MaitreDError::BadRequest(format!("manifest must be valid UTF-8: {e}")))?;

    let manifest_id = handle
        .manifest_new(user, body_str)
        .await
        .map_err(|e| MaitreDError::from_banquette(e, true))?;

    toml_response(StatusCode::CREATED, &ManifestNewResponse { manifest_id })
}

async fn handle_manifest_set(
    State(state): State<MaitreD>,
    headers: HeaderMap,
    Path((room, hex)): Path<(String, String)>,
    body: Bytes,
) -> Result<Response, MaitreDError> {
    let (_, user, handle) = resolve_room(&state, &headers, &room).await?;
    let manifest_id: ManifestId = parse_hex_id(&hex, "manifest_id")?;
    let body_str = String::from_utf8(body.to_vec())
        .map_err(|e| MaitreDError::BadRequest(format!("manifest must be valid UTF-8: {e}")))?;

    handle
        .manifest_set(user, manifest_id, body_str)
        .await
        .map_err(|e| MaitreDError::from_banquette(e, true))?;

    Ok(StatusCode::OK.into_response())
}

async fn handle_channel_append(
    State(state): State<MaitreD>,
    headers: HeaderMap,
    Path((room, hex)): Path<(String, String)>,
    body: Bytes,
) -> Result<Response, MaitreDError> {
    let (addr, user, handle) = resolve_room_addr(&state, &headers, &room, &hex).await?;
    let payload = String::from_utf8(body.to_vec()).map_err(|e| {
        MaitreDError::BadRequest(format!("channel payload must be valid UTF-8: {e}"))
    })?;
    let res = handle
        .channel_append(user, addr, payload)
        .await
        .map_err(|e| MaitreDError::from_banquette(e, false))?;
    toml_response(StatusCode::CREATED, &res)
}

async fn handle_channel_catchup(
    State(state): State<MaitreD>,
    headers: HeaderMap,
    Path((room, hex)): Path<(String, String)>,
    Query(query): Query<CatchupQuery>,
) -> Result<Response, MaitreDError> {
    let (addr, user, handle) = resolve_room_addr(&state, &headers, &room, &hex).await?;
    let messages = handle
        .channel_catchup(user, addr, query.after)
        .await
        .map_err(|e| MaitreDError::from_banquette(e, false))?;

    toml_response(StatusCode::OK, &ChannelCatchupResponse { messages })
}

async fn handle_state_read(
    State(state): State<MaitreD>,
    headers: HeaderMap,
    Path((room, hex)): Path<(String, String)>,
) -> Result<Response, MaitreDError> {
    let (addr, user, handle) = resolve_room_addr(&state, &headers, &room, &hex).await?;
    let res = handle
        .state_read(user, addr)
        .await
        .map_err(|e| MaitreDError::from_banquette(e, false))?;

    toml_response(
        StatusCode::OK,
        &StateReadResponse {
            incrn: format!("{:016x}", res.incrn),
            seq: res.seq,
            entries: res.entries,
        },
    )
}

async fn handle_state_mutate(
    State(state): State<MaitreD>,
    headers: HeaderMap,
    Path((room, hex)): Path<(String, String)>,
    body: Bytes,
) -> Result<Response, MaitreDError> {
    let (addr, user, handle) = resolve_room_addr(&state, &headers, &room, &hex).await?;
    let req: StateMutateRequest = parse_toml_body(&body)?;
    let set_values = convert_mutate_set(req.set)?;

    let res = handle
        .state_mutate(user, addr, set_values, req.delete)
        .await
        .map_err(|e| MaitreDError::from_banquette(e, false))?;

    toml_response(
        StatusCode::OK,
        &StateMutateResponse {
            incrn: format!("{:016x}", res.incrn),
            seq: res.seq,
        },
    )
}

async fn handle_state_snapshot_take(
    State(state): State<MaitreD>,
    headers: HeaderMap,
    Path((room, hex)): Path<(String, String)>,
    body: Bytes,
) -> Result<Response, MaitreDError> {
    let (addr, user, handle) = resolve_room_addr(&state, &headers, &room, &hex).await?;
    let req: SnapshotTakeRequest = parse_toml_body(&body)?;
    let snap = handle
        .state_snapshot_take(user, addr, req.keys)
        .await
        .map_err(|e| MaitreDError::from_banquette(e, false))?;

    toml_response(StatusCode::OK, &SnapshotTakeResponse { snap })
}

async fn handle_state_snapshot_get(
    State(state): State<MaitreD>,
    headers: HeaderMap,
    Path((room, hex)): Path<(String, String)>,
    body: Bytes,
) -> Result<Response, MaitreDError> {
    let (addr, user, handle) = resolve_room_addr(&state, &headers, &room, &hex).await?;
    let req: SnapshotGetRequest = parse_toml_body(&body)?;
    let snapshots = handle
        .state_snapshot_get(user, addr, req.snaps)
        .await
        .map_err(|e| MaitreDError::from_banquette(e, false))?;

    toml_response(StatusCode::OK, &SnapshotGetResponse { snapshots })
}

async fn handle_members(
    State(state): State<MaitreD>,
    headers: HeaderMap,
    Path(room): Path<String>,
) -> Result<Response, MaitreDError> {
    let (_, user, handle) = resolve_room(&state, &headers, &room).await?;
    let members = handle
        .members(user)
        .await
        .map_err(|e| MaitreDError::from_banquette(e, false))?;
    toml_response(StatusCode::OK, &MembersResponse { members })
}

async fn handle_backup(
    State(state): State<MaitreD>,
    headers: HeaderMap,
    Path(room): Path<String>,
) -> Result<Response, MaitreDError> {
    let (room_id, user, handle) = resolve_room(&state, &headers, &room).await?;
    let account_ids = handle
        .channel_account_ids(user)
        .await
        .map_err(|e| MaitreDError::from_banquette(e, false))?;
    let account_names = state.db().resolve_dispnames(&account_ids)?;
    let zip_bytes = handle
        .backup(user, account_names)
        .await
        .map_err(|e| MaitreDError::from_banquette(e, false))?;

    let disposition = format!("attachment; filename=\"backup-{}.zip\"", room_id.to_hex());
    let disp_val = HeaderValue::from_str(&disposition)
        .map_err(|e| MaitreDError::Internal(format!("invalid Content-Disposition: {e}")))?;

    let mut resp = (
        StatusCode::OK,
        [(CONTENT_TYPE, "application/zip")],
        zip_bytes,
    )
        .into_response();
    resp.headers_mut().insert(CONTENT_DISPOSITION, disp_val);
    Ok(resp)
}

async fn handle_notify(
    State(state): State<MaitreD>,
    headers: HeaderMap,
    Path(room): Path<String>,
) -> Result<Response, MaitreDError> {
    let (_, user, handle) = resolve_room(&state, &headers, &room).await?;
    let rx = handle
        .subscribe_notify(user)
        .await
        .map_err(|e| MaitreDError::from_banquette(e, false))?;

    let stream = futures_util::stream::unfold(rx, |mut rx| async move {
        loop {
            let ev = rx.recv().await?;
            let event_name = ev.event_name();
            let wire_ev = SseNotifyPayload::from_notify(ev);
            match serde_json::to_string(&wire_ev) {
                Ok(data) => {
                    let sse_ev = Event::default().event(event_name).data(data);
                    return Some((Ok::<Event, Infallible>(sse_ev), rx));
                }
                Err(err) => {
                    tracing::warn!(error = %err, "failed to serialize NotifyEvent for SSE");
                    continue;
                }
            }
        }
    });

    Ok(Sse::new(Box::pin(stream))
        .keep_alive(KeepAlive::default())
        .into_response())
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum SseNotifyPayload {
    ChannelHead {
        channel: Address64,
        head: alhalte_core::Head96,
    },
    StateDelta {
        state: Address64,
        incrn: String,
        seq: u64,
        #[serde(skip_serializing_if = "BTreeMap::is_empty")]
        set: BTreeMap<String, String>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        delete: Vec<String>,
    },
    ManifestNew {
        manifest_id: ManifestId,
        timestamp: i64,
    },
    ManifestSet {
        manifest_id: ManifestId,
        timestamp: i64,
    },
}

impl SseNotifyPayload {
    fn from_notify(ev: alhalte_banquette::NotifyEvent) -> Self {
        match ev {
            alhalte_banquette::NotifyEvent::ChannelHead { channel, head } => {
                Self::ChannelHead { channel, head }
            }
            alhalte_banquette::NotifyEvent::StateDelta {
                state,
                incrn,
                seq,
                set,
                delete,
            } => Self::StateDelta {
                state,
                incrn: format!("{incrn:016x}"),
                seq,
                set,
                delete,
            },
            alhalte_banquette::NotifyEvent::ManifestNew {
                manifest_id,
                timestamp,
            } => Self::ManifestNew {
                manifest_id,
                timestamp,
            },
            alhalte_banquette::NotifyEvent::ManifestSet {
                manifest_id,
                timestamp,
            } => Self::ManifestSet {
                manifest_id,
                timestamp,
            },
        }
    }
}

fn convert_mutate_set(
    set: BTreeMap<String, toml::Value>,
) -> Result<BTreeMap<String, String>, MaitreDError> {
    let mut out = BTreeMap::new();
    for (k, v) in set {
        let text = match v {
            toml::Value::String(s) => s,
            toml::Value::Integer(i) => i.to_string(),
            toml::Value::Float(f) => f.to_string(),
            toml::Value::Boolean(b) => b.to_string(),
            toml::Value::Array(arr) => toml::Value::Array(arr).to_string(),
            other => {
                return Err(MaitreDError::BadRequest(format!(
                    "state value for key '{k}' must be a scalar or array (got {})",
                    other.type_str()
                )));
            }
        };
        out.insert(k, text);
    }
    Ok(out)
}
