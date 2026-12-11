//! Uncompressed ZIP backup builder for `alhalte-banquette`.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Write};

use alhalte_core::{Address64, UserId};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::Serialize;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::error::BanquetteError;
use crate::types::{ChannelMessage, ManifestRecord, SnapshotRecord};

#[derive(Serialize)]
struct ChannelBackupToml<'a> {
    address: String,
    messages: &'a [ChannelMessage],
}

#[derive(Serialize)]
struct StateBackupToml<'a> {
    address: String,
    entries: &'a BTreeMap<String, Vec<u8>>,
}

#[derive(Serialize)]
struct SnapshotBackupItem {
    snap: u64,
    entries: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    entries_b64: BTreeMap<String, String>,
}

#[derive(Serialize)]
struct SnapshotBackupToml {
    snapshots: Vec<SnapshotBackupItem>,
}

/// Builds an uncompressed (`Stored`) ZIP archive containing all manifests, channels,
/// states, snapshots, and author account mappings readable by the requesting user.
pub(crate) fn build_backup_zip(
    manifests: &[ManifestRecord],
    channels: &[(Address64, Vec<ChannelMessage>)],
    states: &[(Address64, BTreeMap<String, Vec<u8>>)],
    snapshots: &[(Address64, Vec<SnapshotRecord>)],
    account_names: &BTreeMap<UserId, String>,
) -> Result<Vec<u8>, BanquetteError> {
    let mut cursor = Cursor::new(Vec::new());
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);

    {
        let mut zip = ZipWriter::new(&mut cursor);

        for rec in manifests {
            let path = format!("manifests/{}.toml", rec.manifest_id.to_hex());
            zip.start_file(path, options).map_err(zip_err_to_io)?;
            zip.write_all(rec.body.as_bytes())?;
        }

        let mut posted_users: BTreeSet<UserId> = BTreeSet::new();
        for (addr, messages) in channels {
            for msg in messages {
                if let Some(uid) = msg.account_id {
                    posted_users.insert(uid);
                }
            }
            let doc = ChannelBackupToml {
                address: addr.to_hex(),
                messages,
            };
            let toml_str = toml::to_string(&doc)
                .map_err(|e| BanquetteError::Io(std::io::Error::other(e.to_string())))?;
            let path = format!("channels/{}.toml", addr.to_hex());
            zip.start_file(path, options).map_err(zip_err_to_io)?;
            zip.write_all(toml_str.as_bytes())?;
        }

        for (addr, entries) in states {
            let doc = StateBackupToml {
                address: addr.to_hex(),
                entries,
            };
            let toml_str = toml::to_string(&doc)
                .map_err(|e| BanquetteError::Io(std::io::Error::other(e.to_string())))?;
            let path = format!("states/{}.toml", addr.to_hex());
            zip.start_file(path, options).map_err(zip_err_to_io)?;
            zip.write_all(toml_str.as_bytes())?;
        }

        for (addr, recs) in snapshots {
            if recs.is_empty() {
                continue;
            }
            let items = recs
                .iter()
                .map(|rec| {
                    let (entries, entries_b64) = split_utf8_and_b64(&rec.entries);
                    SnapshotBackupItem {
                        snap: rec.snap,
                        entries,
                        entries_b64,
                    }
                })
                .collect();
            let doc = SnapshotBackupToml { snapshots: items };
            let toml_str = toml::to_string(&doc)
                .map_err(|e| BanquetteError::Io(std::io::Error::other(e.to_string())))?;
            let path = format!("snapshots/{}.toml", addr.to_hex());
            zip.start_file(path, options).map_err(zip_err_to_io)?;
            zip.write_all(toml_str.as_bytes())?;
        }

        let mut accounts_map: BTreeMap<String, String> = BTreeMap::new();
        for uid in posted_users {
            let dispname = account_names
                .get(&uid)
                .cloned()
                .unwrap_or_else(|| uid.to_hex());
            accounts_map.insert(uid.to_hex(), dispname);
        }
        let accounts_toml = toml::to_string(&accounts_map)
            .map_err(|e| BanquetteError::Io(std::io::Error::other(e.to_string())))?;
        zip.start_file("account.toml", options)
            .map_err(zip_err_to_io)?;
        zip.write_all(accounts_toml.as_bytes())?;

        zip.finish().map_err(zip_err_to_io)?;
    }

    Ok(cursor.into_inner())
}

fn split_utf8_and_b64(
    raw: &BTreeMap<String, Vec<u8>>,
) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
    let mut entries = BTreeMap::new();
    let mut entries_b64 = BTreeMap::new();
    for (k, v) in raw {
        match std::str::from_utf8(v) {
            Ok(s) => {
                entries.insert(k.clone(), s.to_string());
            }
            Err(_) => {
                entries_b64.insert(k.clone(), STANDARD.encode(v));
            }
        }
    }
    (entries, entries_b64)
}

fn zip_err_to_io(err: zip::result::ZipError) -> BanquetteError {
    BanquetteError::Io(std::io::Error::other(err.to_string()))
}
