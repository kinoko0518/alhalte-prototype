//! Zero-persistence manifest-bound TOML broadcast primitive (`ephemeral`) for `banquette`.

use carte::config::BanquetteConfig;
use carte::{Address64, UserId};

use crate::error::BanquetteError;
use crate::manifest::ResourceKind;
use crate::room::{SharedManifestCache, read_unpoisoned};
use crate::sse::NotifyHub;
use crate::types::{EphemeralSendResult, NotifyEvent};

/// Validates `write` authorization, payload size, and TOML syntax, then broadcasts an
/// ephemeral event to all SSE subscribers holding `read` permission on `addr`.
///
/// Ephemeral payloads are never written to SQLite and never touch the state dirty buffer.
pub(crate) fn op_send(
    config: &BanquetteConfig,
    cache: &SharedManifestCache,
    sse: &NotifyHub,
    user: Option<UserId>,
    addr: Address64,
    payload: String,
) -> Result<EphemeralSendResult, BanquetteError> {
    read_unpoisoned(cache).require_resource_auth(
        user,
        addr,
        ResourceKind::Ephemeral,
        true,
        true,
    )?;

    let size_limit = config.ephemeral.payload_size_limit_bytes();
    if payload.len() > size_limit {
        return Err(BanquetteError::LimitExceeded(format!(
            "ephemeral payload size {} exceeds payload-size-limit {size_limit}",
            payload.len()
        )));
    }

    let _: toml::Value = toml::from_str(&payload)
        .map_err(|e| BanquetteError::BadRequest(format!("invalid ephemeral TOML payload: {e}")))?;

    let timestamp = jiff::Timestamp::now().as_second();
    sse.publish(NotifyEvent::Ephemeral {
        ephemeral: addr,
        account_id: user,
        timestamp,
        payload,
    });

    Ok(EphemeralSendResult { timestamp })
}
