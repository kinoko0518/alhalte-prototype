//! Embedded image asset extraction with deterministic BLAKE3 `TinId` hashing.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use alhalte_core::TinId;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};

use crate::ApporterError;
use crate::ccfolia::CcfoliaLogFile;

/// Decoded embedded asset extracted from a CCFOLIA log file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtractedAsset {
    /// Original hash key used in the CCFOLIA JSON `images` / `iconImage` fields.
    pub orig_hash: String,
    /// Deterministic Alhalte `cellar` BLAKE3-256 content identifier.
    pub tin_id: TinId,
    /// Detected MIME type (e.g. `"image/png"`, `"image/webp"`).
    pub mimetype: String,
    /// File extension without leading dot (e.g. `"png"`, `"webp"`).
    pub extension: String,
    /// Raw decoded asset bytes.
    pub bytes: Vec<u8>,
}

/// Serializable manifest entry mapping an original hash to its Alhalte `TinId` and exported file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetManifestEntry {
    /// Original hash key from the CCFOLIA JSON.
    pub orig_hash: String,
    /// 64-character lowercase hex BLAKE3 `TinId`.
    pub tin_id: String,
    /// MIME type of the asset.
    pub mimetype: String,
    /// Output filename inside the assets directory (e.g. `<tin_id>.png`).
    pub filename: String,
    /// Raw byte size.
    pub size: usize,
}

/// Serializable manifest document listing all extracted assets and hash mappings.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetManifest {
    /// Mapping from original CCFOLIA hash to 64-hex Alhalte `TinId`.
    #[serde(default)]
    pub hash_to_tin: BTreeMap<String, String>,
    /// Detailed metadata for each unique asset to upload to `cellar`.
    #[serde(default)]
    pub assets: Vec<AssetManifestEntry>,
}

/// Decodes a `data:<mime>;base64,<payload>` string into `(mimetype, raw_bytes)`.
pub fn decode_data_url(data_url: &str) -> Result<(String, Vec<u8>), ApporterError> {
    let rest = data_url.trim().strip_prefix("data:").ok_or_else(|| {
        ApporterError::InvalidInput("expected data URL starting with 'data:'".into())
    })?;
    let (header, payload) = rest
        .split_once(',')
        .ok_or_else(|| ApporterError::InvalidInput("data URL missing ',' separator".into()))?;

    let mut is_base64 = false;
    let mut mimetype = "application/octet-stream".to_string();
    for (idx, part) in header.split(';').enumerate() {
        let trimmed = part.trim();
        if idx == 0 && !trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("base64") {
            mimetype = trimmed.to_ascii_lowercase();
        } else if trimmed.eq_ignore_ascii_case("base64") {
            is_base64 = true;
        }
    }
    if !is_base64 {
        return Err(ApporterError::InvalidInput(
            "data URL is not base64-encoded".into(),
        ));
    }

    let cleaned: String = payload.chars().filter(|c| !c.is_whitespace()).collect();
    let bytes = STANDARD.decode(cleaned)?;
    Ok((mimetype, bytes))
}

/// Maps a MIME type to a conventional file extension (without leading dot).
#[must_use]
pub fn extension_for_mimetype(mimetype: &str) -> &'static str {
    match mimetype {
        "image/png" => "png",
        "image/jpeg" | "image/jpg" => "jpg",
        "image/webp" => "webp",
        "image/gif" => "gif",
        "image/svg+xml" => "svg",
        "image/avif" => "avif",
        "audio/mpeg" => "mp3",
        "audio/ogg" => "ogg",
        "audio/opus" => "opus",
        "audio/wav" => "wav",
        _ => "bin",
    }
}

/// Extracts and hashes all embedded `images` from `logs`, deduplicating by `orig_hash`.
pub fn extract_ccfolia_assets(
    logs: &[CcfoliaLogFile],
) -> Result<Vec<ExtractedAsset>, ApporterError> {
    let mut by_orig: BTreeMap<String, ExtractedAsset> = BTreeMap::new();
    for log in logs {
        for (orig_hash, data_url) in &log.images {
            if by_orig.contains_key(orig_hash) {
                continue;
            }
            let (mimetype, bytes) = decode_data_url(data_url)?;
            let tin_id = TinId::hash_bytes(&bytes);
            let extension = extension_for_mimetype(&mimetype).to_string();
            by_orig.insert(
                orig_hash.clone(),
                ExtractedAsset {
                    orig_hash: orig_hash.clone(),
                    tin_id,
                    mimetype,
                    extension,
                    bytes,
                },
            );
        }
    }
    Ok(by_orig.into_values().collect())
}

/// Writes extracted assets to `out_dir` as `<tin_id>.<ext>` (deduplicated by `TinId`)
/// and returns the corresponding [`AssetManifest`].
pub fn write_extracted_assets(
    assets: &[ExtractedAsset],
    out_dir: &Path,
) -> Result<AssetManifest, ApporterError> {
    fs::create_dir_all(out_dir)?;

    let mut manifest = AssetManifest::default();
    let mut written_tins: BTreeMap<TinId, AssetManifestEntry> = BTreeMap::new();

    for asset in assets {
        let tin_hex = asset.tin_id.to_hex();
        manifest
            .hash_to_tin
            .insert(asset.orig_hash.clone(), tin_hex.clone());

        if written_tins.contains_key(&asset.tin_id) {
            continue;
        }
        let filename = format!("{tin_hex}.{}", asset.extension);
        let file_path = out_dir.join(&filename);
        fs::write(&file_path, &asset.bytes)?;

        written_tins.insert(
            asset.tin_id,
            AssetManifestEntry {
                orig_hash: asset.orig_hash.clone(),
                tin_id: tin_hex,
                mimetype: asset.mimetype.clone(),
                filename,
                size: asset.bytes.len(),
            },
        );
    }

    manifest.assets = written_tins.into_values().collect();
    Ok(manifest)
}
