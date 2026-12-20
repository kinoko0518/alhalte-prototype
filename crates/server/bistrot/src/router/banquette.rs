//! HTTP handlers for `/banquette/{room}/*` room manifest, channel, state, SSE, member, and backup endpoints.

use std::collections::BTreeMap;
use std::convert::Infallible;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::header::{CONTENT_DISPOSITION, CONTENT_TYPE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use banquette::{BanquetteHandle, NotifyEvent};
use carte::{Address64, Head96, ManifestId, RoomId, UserId};
use maitre_d::types::{
    CatchupQuery, ChannelCatchupResponse, ManifestListResponse, ManifestNewResponse,
    MembersResponse, SnapshotGetRequest, SnapshotGetResponse, SnapshotTakeRequest,
    SnapshotTakeResponse, StateMutateRequest, StateMutateResponse, StateReadResponse,
};
use maitre_d::{MaitreD, MaitreDError};
use serde::Serialize;

use super::{ApiResult, optional_session, parse_hex_id, parse_toml_body, toml_response};

pub(crate) fn routes() -> Router<MaitreD> {
    Router::new()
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
        .route(
            "/banquette/{room}/ephemeral/{hex}/send",
            post(handle_ephemeral_send),
        )
        .route("/banquette/{room}/backup", get(handle_backup))
        .route("/banquette/{room}/notify", get(handle_notify))
        .route("/banquette/{room}/members", get(handle_members))
}

async fn resolve_room(
    state: &MaitreD,
    headers: &HeaderMap,
    room: &str,
) -> ApiResult<(RoomId, Option<UserId>, BanquetteHandle)> {
    let room_id: RoomId = parse_hex_id(room, "room_id")?;
    let user = optional_session(state, headers)?.map(|s| s.user_id);
    let handle = state.get_or_spawn_room(room_id).await?;
    Ok((room_id, user, handle))
}

async fn resolve_room_addr(
    state: &MaitreD,
    headers: &HeaderMap,
    room: &str,
    hex: &str,
) -> ApiResult<(Address64, Option<UserId>, BanquetteHandle)> {
    let (_, user, handle) = resolve_room(state, headers, room).await?;
    let addr: Address64 = parse_hex_id(hex, "address64")?;
    Ok((addr, user, handle))
}

async fn handle_manifest_list(
    State(state): State<MaitreD>,
    headers: HeaderMap,
    Path(room): Path<String>,
) -> ApiResult<Response> {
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
) -> ApiResult<Response> {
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
) -> ApiResult<Response> {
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
) -> ApiResult<Response> {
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
) -> ApiResult<Response> {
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
) -> ApiResult<Response> {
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
) -> ApiResult<Response> {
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
) -> ApiResult<Response> {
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
) -> ApiResult<Response> {
    let (addr, user, handle) = resolve_room_addr(&state, &headers, &room, &hex).await?;
    let req: SnapshotGetRequest = parse_toml_body(&body)?;
    let snapshots = handle
        .state_snapshot_get(user, addr, req.snaps)
        .await
        .map_err(|e| MaitreDError::from_banquette(e, false))?;
    toml_response(StatusCode::OK, &SnapshotGetResponse { snapshots })
}

async fn handle_ephemeral_send(
    State(state): State<MaitreD>,
    headers: HeaderMap,
    Path((room, hex)): Path<(String, String)>,
    body: Bytes,
) -> ApiResult<Response> {
    let (addr, user, handle) = resolve_room_addr(&state, &headers, &room, &hex).await?;
    let payload = String::from_utf8(body.to_vec()).map_err(|e| {
        MaitreDError::BadRequest(format!("ephemeral payload must be valid UTF-8: {e}"))
    })?;
    let res = handle
        .ephemeral_send(user, addr, payload)
        .await
        .map_err(|e| MaitreDError::from_banquette(e, false))?;
    toml_response(StatusCode::OK, &res)
}

async fn handle_members(
    State(state): State<MaitreD>,
    headers: HeaderMap,
    Path(room): Path<String>,
) -> ApiResult<Response> {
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
) -> ApiResult<Response> {
    let (room_id, user, handle) = resolve_room(&state, &headers, &room).await?;
    // Resolve display names from the room's canonical `members` registry;
    // `banquette::backup` filters `account.toml` strictly to readable-channel authors.
    let member_ids: Vec<UserId> = handle
        .members(user)
        .await
        .map_err(|e| MaitreDError::from_banquette(e, false))?
        .into_iter()
        .map(|m| m.user_id)
        .collect();
    let account_names = state.resolve_dispnames(&member_ids)?;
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
) -> ApiResult<Response> {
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
        head: Head96,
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
    Ephemeral {
        ephemeral: Address64,
        #[serde(skip_serializing_if = "Option::is_none")]
        account_id: Option<UserId>,
        timestamp: i64,
        payload: String,
    },
    ManifestNew {
        manifest_id: ManifestId,
        timestamp: i64,
    },
    ManifestSet {
        manifest_id: ManifestId,
        timestamp: i64,
    },
    MemberPresence {
        user_id: UserId,
        active: bool,
    },
}

impl SseNotifyPayload {
    fn from_notify(ev: NotifyEvent) -> Self {
        match ev {
            NotifyEvent::ChannelHead { channel, head } => Self::ChannelHead { channel, head },
            NotifyEvent::StateDelta {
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
            NotifyEvent::Ephemeral {
                ephemeral,
                account_id,
                timestamp,
                payload,
            } => Self::Ephemeral {
                ephemeral,
                account_id,
                timestamp,
                payload,
            },
            NotifyEvent::ManifestNew {
                manifest_id,
                timestamp,
            } => Self::ManifestNew {
                manifest_id,
                timestamp,
            },
            NotifyEvent::ManifestSet {
                manifest_id,
                timestamp,
            } => Self::ManifestSet {
                manifest_id,
                timestamp,
            },
            NotifyEvent::MemberPresence { user_id, active } => {
                Self::MemberPresence { user_id, active }
            }
        }
    }
}

/// Converts TOML `[set]` values into canonical TOML value literal strings for storage in `states`.
fn convert_mutate_set(
    set: BTreeMap<String, toml::Value>,
) -> Result<BTreeMap<String, String>, MaitreDError> {
    let mut out = BTreeMap::new();
    for (k, v) in set {
        match v {
            toml::Value::String(_)
            | toml::Value::Integer(_)
            | toml::Value::Float(_)
            | toml::Value::Boolean(_)
            | toml::Value::Array(_)
            | toml::Value::Table(_) => {
                out.insert(k, v.to_string());
            }
            other => {
                return Err(MaitreDError::BadRequest(format!(
                    "state value for key '{k}' must be a TOML scalar, array, or inline table (got {})",
                    other.type_str()
                )));
            }
        }
    }
    Ok(out)
}
