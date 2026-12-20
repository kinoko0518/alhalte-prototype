//! Shared MIME-type, extension, and Cellar asset metadata utilities.

/// Maps a MIME type to a conventional file extension (without leading dot).
#[must_use]
pub fn extension_for_mimetype(mimetype: &str) -> &'static str {
    let base = mimetype
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    match base.as_str() {
        "image/png" => "png",
        "image/jpeg" | "image/jpg" => "jpg",
        "image/webp" => "webp",
        "image/gif" => "gif",
        "image/svg+xml" => "svg",
        "image/avif" => "avif",
        "image/bmp" => "bmp",
        "audio/mpeg" => "mp3",
        "audio/ogg" => "ogg",
        "audio/opus" => "opus",
        "audio/wav" | "audio/x-wav" => "wav",
        "audio/flac" => "flac",
        "audio/mp4" | "audio/aac" => "m4a",
        "video/mp4" => "mp4",
        "video/webm" => "webm",
        "application/pdf" => "pdf",
        "application/zip" => "zip",
        "text/plain" => "txt",
        "text/markdown" => "md",
        "application/toml" => "toml",
        "application/json" => "json",
        _ => "bin",
    }
}

/// Sanitizes an untrusted filename for use in HTTP `Content-Disposition` headers.
#[must_use]
pub fn sanitize_download_filename(raw: &str) -> Option<String> {
    let leaf = raw.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = leaf
        .chars()
        .filter(|&c| !c.is_control() && c != '"' && c != '\\')
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        return None;
    }
    let truncated: String = trimmed.chars().take(180).collect();
    Some(truncated)
}

/// Extracts optional `(filename, mimetype)` from a `cellar` metadata TOML string.
#[must_use]
pub fn extract_meta_filename_and_mime(meta_toml: &str) -> (Option<String>, Option<String>) {
    let Ok(val) = toml::from_str::<toml::Value>(meta_toml) else {
        return (None, None);
    };
    let name = val
        .get("filename")
        .or_else(|| val.get("name"))
        .and_then(toml::Value::as_str)
        .and_then(sanitize_download_filename);
    let mime = val
        .get("mimetype")
        .or_else(|| val.get("mime"))
        .and_then(toml::Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    (name, mime)
}
