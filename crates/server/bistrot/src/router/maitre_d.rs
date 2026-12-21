//! HTTP handlers for `/maitre-d/*` account, session, and room lifecycle endpoints.

use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use carte::RoomId;
use carte::config::AccessPolicy;
use maitre_d::types::{
    AuthRequest, NewRoomRequest, NewRoomResponse, RegisterRequest, RequirementResponse,
    RoomListResponse, UpdateAccountRequest, UpdateRoomMetaRequest, UsersBatchRequest,
    UsersBatchResponse,
};
use maitre_d::{MAX_ROOM_META_BYTES, MaitreD, MaitreDError};

use super::{
    ApiResult, attach_cookie, build_clear_session_cookie, build_session_cookie,
    decode_base64_utf8_header, parse_hex_id, parse_toml_body, require_session, toml_response,
};

pub(crate) fn routes(register_limit: usize, import_zip_limit: usize) -> Router<MaitreD> {
    Router::new()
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
}

async fn handle_requirement(State(state): State<MaitreD>) -> ApiResult<Response> {
    if state.config().maitre_d.account_policy == AccessPolicy::Private {
        return Err(MaitreDError::Forbidden(
            "account registration is disabled (account-policy = private)".into(),
        )
        .into());
    }
    toml_response(StatusCode::OK, &RequirementResponse::default())
}

async fn handle_register(State(state): State<MaitreD>, body: Bytes) -> ApiResult<Response> {
    let req: RegisterRequest = parse_toml_body(&body)?;
    let res = tokio::task::spawn_blocking(move || state.register_account(req))
        .await
        .map_err(|e| MaitreDError::Internal(format!("register task failed: {e}")))??;
    toml_response(StatusCode::CREATED, &res)
}

async fn handle_auth(State(state): State<MaitreD>, body: Bytes) -> ApiResult<Response> {
    let req: AuthRequest = parse_toml_body(&body)?;
    let secure_cookie = state.config().restaurant.secure_cookie;
    let res = tokio::task::spawn_blocking(move || state.authenticate(req))
        .await
        .map_err(|e| MaitreDError::Internal(format!("auth task failed: {e}")))??;
    let cookie = build_session_cookie(res.session_id, secure_cookie);
    let resp = toml_response(StatusCode::OK, &res)?;
    attach_cookie(resp, &cookie)
}

async fn handle_current(State(state): State<MaitreD>, headers: HeaderMap) -> ApiResult<Response> {
    let session = require_session(&state, &headers)?;
    let res = state.current_account(&session)?;
    toml_response(StatusCode::OK, &res)
}

async fn handle_update_account(
    State(state): State<MaitreD>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Response> {
    let session = require_session(&state, &headers)?;
    let req: UpdateAccountRequest = parse_toml_body(&body)?;
    let res = tokio::task::spawn_blocking(move || state.update_account(&session, req))
        .await
        .map_err(|e| MaitreDError::Internal(format!("update_account task failed: {e}")))??;
    toml_response(StatusCode::OK, &res)
}

async fn handle_logout(State(state): State<MaitreD>, headers: HeaderMap) -> ApiResult<Response> {
    let session = require_session(&state, &headers)?;
    state.logout(session.session_id)?;
    let clear_cookie = build_clear_session_cookie(state.config().restaurant.secure_cookie);
    attach_cookie(StatusCode::NO_CONTENT.into_response(), &clear_cookie)
}

async fn handle_new_room(
    State(state): State<MaitreD>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Response> {
    if state.config().maitre_d.room_policy == AccessPolicy::Private {
        return Err(MaitreDError::Forbidden(
            "room creation is disabled (room-policy = private)".into(),
        )
        .into());
    }
    let session = require_session(&state, &headers)?;
    let req: NewRoomRequest = if body.is_empty() {
        NewRoomRequest::default()
    } else {
        parse_toml_body(&body)?
    };
    let room_id = state.create_room(session.user_id, &req.room_meta).await?;
    toml_response(StatusCode::CREATED, &NewRoomResponse { room_id })
}

async fn handle_import_room(
    State(state): State<MaitreD>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Response> {
    if state.config().maitre_d.room_policy == AccessPolicy::Private {
        return Err(MaitreDError::Forbidden(
            "room creation is disabled (room-policy = private)".into(),
        )
        .into());
    }
    let session = require_session(&state, &headers)?;
    let room_meta = decode_base64_utf8_header(
        &headers,
        "x-alhalte-room-meta",
        "X-Alhalte-Room-Meta",
        Some(MAX_ROOM_META_BYTES),
    )?;
    let user_id = session.user_id;
    let room_id =
        tokio::task::spawn_blocking(move || state.import_room(user_id, &room_meta, &body))
            .await
            .map_err(|e| MaitreDError::Internal(format!("import_room task failed: {e}")))??;
    toml_response(StatusCode::CREATED, &NewRoomResponse { room_id })
}

async fn handle_list_rooms(
    State(state): State<MaitreD>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let session = require_session(&state, &headers)?;
    let rooms = state.list_rooms_by_owner(session.user_id)?;
    toml_response(StatusCode::OK, &RoomListResponse { rooms })
}

async fn handle_update_room_meta(
    State(state): State<MaitreD>,
    headers: HeaderMap,
    Path(room): Path<String>,
    body: Bytes,
) -> ApiResult<Response> {
    let session = require_session(&state, &headers)?;
    let room_id: RoomId = parse_hex_id(&room, "room_id")?;
    let req: UpdateRoomMetaRequest = parse_toml_body(&body)?;
    state.update_room_meta(session.user_id, room_id, &req.room_meta)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

async fn handle_delete_room(
    State(state): State<MaitreD>,
    headers: HeaderMap,
    Path(room): Path<String>,
) -> ApiResult<Response> {
    let session = require_session(&state, &headers)?;
    let room_id: RoomId = parse_hex_id(&room, "room_id")?;
    state.delete_room(session.user_id, room_id).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

async fn handle_get_user(
    State(state): State<MaitreD>,
    headers: HeaderMap,
    Path(username): Path<String>,
) -> ApiResult<Response> {
    let _session = require_session(&state, &headers)?;
    let profile = state.get_user_by_username(&username)?;
    toml_response(StatusCode::OK, &profile)
}

async fn handle_users_batch(State(state): State<MaitreD>, body: Bytes) -> ApiResult<Response> {
    let req: UsersBatchRequest = parse_toml_body(&body)?;
    let users = state.resolve_profiles_batch(&req.user_ids)?;
    toml_response(StatusCode::OK, &UsersBatchResponse { users })
}
