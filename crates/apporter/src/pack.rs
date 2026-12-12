//! Room directory validator and Alhalte room ZIP packer (`pack`).

use std::collections::BTreeMap;
use std::fs;
use std::io::{Cursor, Write};
use std::path::Path;

use alhalte_core::{Address64, ManifestDoc, ManifestId, is_fixed_lower_hex};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::ApporterError;

fn collect_toml_entries(
    subdir: &Path,
    prefix: &str,
    expected_hex_len: usize,
) -> Result<BTreeMap<String, Vec<u8>>, ApporterError> {
    let mut entries = BTreeMap::new();
    if !subdir.exists() {
        return Ok(entries);
    }
    let mut paths: Vec<_> = fs::read_dir(subdir)?
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect();
    paths.sort();

    for path in paths {
        let Some(file_name) = path.file_name().and_then(|s| s.to_str()) else {
            return Err(ApporterError::InvalidInput(format!(
                "non-UTF-8 filename in '{prefix}'"
            )));
        };
        let Some(stem) = file_name.strip_suffix(".toml") else {
            return Err(ApporterError::InvalidInput(format!(
                "unexpected file '{prefix}/{file_name}' (expected .toml)"
            )));
        };
        if !is_fixed_lower_hex(stem, expected_hex_len) {
            return Err(ApporterError::InvalidInput(format!(
                "invalid hex filename '{prefix}/{file_name}' (expected {expected_hex_len} lowercase hex chars)"
            )));
        }
        let raw = fs::read(&path)?;
        let text = std::str::from_utf8(&raw).map_err(|e| {
            ApporterError::InvalidInput(format!("'{prefix}/{file_name}' is not valid UTF-8: {e}"))
        })?;
        // Verify TOML syntax eagerly
        let _: toml::Value = toml::from_str(text)?;
        entries.insert(format!("{prefix}/{file_name}"), raw);
    }

    Ok(entries)
}

fn validate_addr_entries(
    entries: &BTreeMap<String, Vec<u8>>,
    prefix: &str,
    kind: &str,
    manifests: &BTreeMap<ManifestId, ManifestDoc>,
    is_channel: bool,
) -> Result<(), ApporterError> {
    for zip_name in entries.keys() {
        let stem = zip_name
            .strip_prefix(prefix)
            .and_then(|s| s.strip_suffix(".toml"))
            .ok_or_else(|| ApporterError::InvalidInput(format!("bad {kind} name '{zip_name}'")))?;
        let addr: Address64 = stem.parse()?;
        let doc = manifests.get(&addr.manifest_id()).ok_or_else(|| {
            ApporterError::InvalidInput(format!(
                "{kind} '{zip_name}' references undeclared manifest {}",
                addr.manifest_id()
            ))
        })?;
        let declared = if is_channel {
            doc.find_channel(addr.local_id()).is_some()
        } else {
            doc.find_state(addr.local_id()).is_some()
        };
        if !declared {
            return Err(ApporterError::InvalidInput(format!(
                "{kind} '{zip_name}' is not declared in manifest {}",
                addr.manifest_id()
            )));
        }
    }
    Ok(())
}

/// Validates an unpacked Alhalte room directory (`manifests/`, `states/`, `channels/`,
/// `snapshots/`, optional `account.toml`) and packs it into an Alhalte room ZIP archive.
///
/// Uses uncompressed (`Stored`) entries by default, or `Deflated` when `deflate` is `true`.
pub fn pack_room_dir(dir: &Path, deflate: bool) -> Result<Vec<u8>, ApporterError> {
    if !dir.is_dir() {
        return Err(ApporterError::InvalidInput(format!(
            "room directory '{}' does not exist",
            dir.display()
        )));
    }

    let manifest_entries = collect_toml_entries(&dir.join("manifests"), "manifests", 8)?;
    let state_entries = collect_toml_entries(&dir.join("states"), "states", 16)?;
    let channel_entries = collect_toml_entries(&dir.join("channels"), "channels", 16)?;
    let snapshot_entries = collect_toml_entries(&dir.join("snapshots"), "snapshots", 16)?;

    if !manifest_entries.contains_key("manifests/00000000.toml") {
        return Err(ApporterError::InvalidInput(
            "missing required manifests/00000000.toml".into(),
        ));
    }

    let mut parsed_manifests: BTreeMap<ManifestId, ManifestDoc> = BTreeMap::new();
    for (zip_name, raw) in &manifest_entries {
        let stem = zip_name
            .strip_prefix("manifests/")
            .and_then(|s| s.strip_suffix(".toml"))
            .ok_or_else(|| {
                ApporterError::InvalidInput(format!("bad manifest name '{zip_name}'"))
            })?;
        let mid: ManifestId = stem.parse()?;
        let body = std::str::from_utf8(raw)
            .map_err(|e| ApporterError::InvalidInput(format!("'{zip_name}' UTF-8 error: {e}")))?;
        parsed_manifests.insert(mid, ManifestDoc::parse(mid, body)?);
    }

    validate_addr_entries(&state_entries, "states/", "state", &parsed_manifests, false)?;
    validate_addr_entries(
        &channel_entries,
        "channels/",
        "channel",
        &parsed_manifests,
        true,
    )?;
    validate_addr_entries(
        &snapshot_entries,
        "snapshots/",
        "snapshot",
        &parsed_manifests,
        false,
    )?;

    let account_path = dir.join("account.toml");
    let account_bytes = if account_path.is_file() {
        let raw = fs::read(&account_path)?;
        let text = std::str::from_utf8(&raw).map_err(|e| {
            ApporterError::InvalidInput(format!("account.toml is not valid UTF-8: {e}"))
        })?;
        let _: BTreeMap<String, String> = toml::from_str(text)?;
        Some(raw)
    } else {
        None
    };

    let mut cursor = Cursor::new(Vec::new());
    let method = if deflate {
        CompressionMethod::Deflated
    } else {
        CompressionMethod::Stored
    };
    let options = SimpleFileOptions::default().compression_method(method);

    {
        let mut zw = ZipWriter::new(&mut cursor);

        for (name, bytes) in manifest_entries
            .iter()
            .chain(state_entries.iter())
            .chain(channel_entries.iter())
            .chain(snapshot_entries.iter())
        {
            zw.start_file(name, options)?;
            zw.write_all(bytes)?;
        }

        if let Some(bytes) = account_bytes {
            zw.start_file("account.toml", options)?;
            zw.write_all(&bytes)?;
        }

        zw.finish()?;
    }

    Ok(cursor.into_inner())
}
