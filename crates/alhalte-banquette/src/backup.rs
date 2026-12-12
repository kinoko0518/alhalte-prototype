//! Uncompressed ZIP backup builder for `alhalte-banquette`.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Write};

use alhalte_core::{Address64, UserId};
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
    entries: &'a BTreeMap<String, String>,
}

#[derive(Serialize)]
struct SnapshotBackupToml<'a> {
    snapshots: &'a [SnapshotRecord],
}

/// Builds an uncompressed (`Stored`) ZIP archive containing all manifests, channels,
/// states, snapshots, and author account mappings readable by the requesting user.
pub(crate) fn build_backup_zip(
    manifests: &[ManifestRecord],
    channels: &[(Address64, Vec<ChannelMessage>)],
    states: &[(Address64, BTreeMap<String, String>)],
    snapshots: &[(Address64, Vec<SnapshotRecord>)],
    account_names: &BTreeMap<UserId, String>,
) -> Result<Vec<u8>, BanquetteError> {
    let mut cursor = Cursor::new(Vec::new());
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);

    {
        let mut zip = ZipWriter::new(&mut cursor);

        for rec in manifests {
            let path = format!("manifests/{}.toml", rec.manifest_id.to_hex());
            write_zip_bytes(&mut zip, &path, options, rec.body.as_bytes())?;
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
            write_zip_toml(
                &mut zip,
                &format!("channels/{}.toml", addr.to_hex()),
                options,
                &doc,
            )?;
        }

        for (addr, entries) in states {
            let doc = StateBackupToml {
                address: addr.to_hex(),
                entries,
            };
            write_zip_toml(
                &mut zip,
                &format!("states/{}.toml", addr.to_hex()),
                options,
                &doc,
            )?;
        }

        for (addr, recs) in snapshots {
            if recs.is_empty() {
                continue;
            }
            let doc = SnapshotBackupToml { snapshots: recs };
            write_zip_toml(
                &mut zip,
                &format!("snapshots/{}.toml", addr.to_hex()),
                options,
                &doc,
            )?;
        }

        let accounts_map: BTreeMap<String, String> = posted_users
            .into_iter()
            .map(|uid| {
                let dispname = account_names
                    .get(&uid)
                    .cloned()
                    .unwrap_or_else(|| uid.to_hex());
                (uid.to_hex(), dispname)
            })
            .collect();
        write_zip_toml(&mut zip, "account.toml", options, &accounts_map)?;

        zip.finish().map_err(zip_err_to_io)?;
    }

    Ok(cursor.into_inner())
}

fn write_zip_bytes<W: Write + std::io::Seek>(
    zip: &mut ZipWriter<W>,
    path: &str,
    options: SimpleFileOptions,
    bytes: &[u8],
) -> Result<(), BanquetteError> {
    zip.start_file(path, options).map_err(zip_err_to_io)?;
    zip.write_all(bytes)?;
    Ok(())
}

fn write_zip_toml<W: Write + std::io::Seek, T: Serialize>(
    zip: &mut ZipWriter<W>,
    path: &str,
    options: SimpleFileOptions,
    doc: &T,
) -> Result<(), BanquetteError> {
    let toml_str = toml::to_string(doc)
        .map_err(|e| BanquetteError::Io(std::io::Error::other(e.to_string())))?;
    write_zip_bytes(zip, path, options, toml_str.as_bytes())
}

fn zip_err_to_io(err: zip::result::ZipError) -> BanquetteError {
    BanquetteError::Io(std::io::Error::other(err.to_string()))
}
