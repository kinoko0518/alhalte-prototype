//! `Restaurant.toml` configuration schema for `bistrot`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::CarteError;

/// Access policy (`"public"` or `"private"`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AccessPolicy {
    /// Open access (default).
    #[default]
    Public,
    /// Restricted access requiring authentication or disabled registration/room creation.
    Private,
}

/// Root configuration loaded from `Restaurant.toml`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct RestaurantConfig {
    /// Top-level server settings.
    pub restaurant: RestaurantSection,
    /// `cellar` CAS settings.
    pub cellar: CellarConfig,
    /// `maitre-d` account/session/room manager settings.
    pub maitre_d: MaitreDConfig,
    /// `banquette` per-room engine settings.
    pub banquette: BanquetteConfig,
}

impl RestaurantConfig {
    /// Parses `Restaurant.toml` from a TOML string.
    pub fn from_toml_str(s: &str) -> Result<Self, CarteError> {
        toml::from_str(s).map_err(|e| CarteError::InvalidConfig(e.to_string()))
    }

    /// Loads `Restaurant.toml` from a filesystem path.
    pub fn load_file(path: &Path) -> Result<Self, CarteError> {
        let content = std::fs::read_to_string(path).map_err(|e| {
            CarteError::InvalidConfig(format!("failed to read {}: {e}", path.display()))
        })?;
        Self::from_toml_str(&content)
    }
}

/// `[restaurant]` section.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct RestaurantSection {
    /// TCP bind address (`host:port`).
    pub listen: String,
    /// Root data directory (default `/var/lib/alhalte`).
    pub data_dir: PathBuf,
    /// Optional SPA web root directory for Argenterie static serving.
    pub web_root: Option<PathBuf>,
    /// Whether to set the `Secure` attribute on session cookies (default `true`).
    pub secure_cookie: bool,
}

impl Default for RestaurantSection {
    fn default() -> Self {
        Self {
            listen: "127.0.0.1:8080".to_string(),
            data_dir: PathBuf::from("/var/lib/alhalte"),
            web_root: None,
            secure_cookie: true,
        }
    }
}

/// `[cellar]` section.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct CellarConfig {
    /// Whether download/claim requires a valid session (`"public"` | `"private"`).
    pub asset_policy: AccessPolicy,
    /// Per-account bindable storage limit in MiB.
    pub bindable_per_account: u64,
    /// Per-account maximum owned tin count.
    pub inode_per_account: u64,
    /// Per-ownership `meta` TOML size limit in KiB (default `4`).
    pub meta_size_limit: usize,
}

impl Default for CellarConfig {
    fn default() -> Self {
        Self {
            asset_policy: AccessPolicy::Public,
            bindable_per_account: 1024,
            inode_per_account: 2048,
            meta_size_limit: 4,
        }
    }
}

impl CellarConfig {
    /// Returns `bindable_per_account` converted to bytes (saturating).
    #[must_use]
    pub const fn bindable_bytes_limit(&self) -> u64 {
        self.bindable_per_account.saturating_mul(1024 * 1024)
    }

    /// Returns `meta_size_limit` converted to bytes (saturating).
    #[must_use]
    pub const fn meta_size_limit_bytes(&self) -> usize {
        self.meta_size_limit.saturating_mul(1024)
    }
}

/// `[maitre-d]` section.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct MaitreDConfig {
    /// Whether `/requirement` and `/register` are public (`"public"` | `"private"`).
    pub account_policy: AccessPolicy,
    /// Whether `/new-room` is public (`"public"` | `"private"`).
    pub room_policy: AccessPolicy,
    /// Session lifetime in seconds (default 30 days).
    pub session_ttl_secs: i64,
    /// Maximum number of concurrently running `banquette` tasks.
    pub banquette_limit: usize,
    /// Maximum number of rooms persisted on storage.
    pub banquette_capacity: usize,
    /// Seconds of inactivity before a `banquette` task scales to zero.
    pub banquette_idle_timeout: u64,
    /// Maximum ZIP body size accepted by `POST /maitre-d/import-room` in MiB.
    pub import_zip_limit: usize,
}

impl Default for MaitreDConfig {
    fn default() -> Self {
        Self {
            account_policy: AccessPolicy::Public,
            room_policy: AccessPolicy::Public,
            session_ttl_secs: 30 * 24 * 60 * 60,
            banquette_limit: 256,
            banquette_capacity: 4096,
            banquette_idle_timeout: 900,
            import_zip_limit: 64,
        }
    }
}

impl MaitreDConfig {
    /// Returns `import_zip_limit` converted to bytes (saturating).
    #[must_use]
    pub const fn import_zip_limit_bytes(&self) -> usize {
        self.import_zip_limit.saturating_mul(1024 * 1024)
    }
}

/// `[banquette]` section.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct BanquetteConfig {
    /// Maximum backup requests accepted per hour per room.
    pub backup_request_per_hour: u32,
    /// Manifest limits.
    pub manifest: ManifestConfig,
    /// Channel limits.
    pub channel: ChannelConfig,
    /// State limits.
    pub state: StateConfig,
    /// Ephemeral broadcast limits.
    pub ephemeral: EphemeralConfig,
}

impl Default for BanquetteConfig {
    fn default() -> Self {
        Self {
            backup_request_per_hour: 32,
            manifest: ManifestConfig::default(),
            channel: ChannelConfig::default(),
            state: StateConfig::default(),
            ephemeral: EphemeralConfig::default(),
        }
    }
}

/// `[banquette.manifest]` section.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct ManifestConfig {
    /// Maximum manifest size in KiB.
    pub size_limit: usize,
}

impl Default for ManifestConfig {
    fn default() -> Self {
        Self { size_limit: 256 }
    }
}

impl ManifestConfig {
    /// Returns `size_limit` in bytes.
    #[must_use]
    pub const fn size_limit_bytes(&self) -> usize {
        self.size_limit.saturating_mul(1024)
    }
}

/// `[banquette.channel]` section.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct ChannelConfig {
    /// Maximum payload size per append request in KiB.
    pub append_size_limit: usize,
    /// Maximum total payload size per channel in KiB.
    pub channel_size_limit: usize,
    /// Maximum number of channels per room.
    pub channel_limit: usize,
}

impl Default for ChannelConfig {
    fn default() -> Self {
        Self {
            append_size_limit: 64,
            channel_size_limit: 20480,
            channel_limit: 1024,
        }
    }
}

impl ChannelConfig {
    /// Returns `append_size_limit` in bytes.
    #[must_use]
    pub const fn append_size_limit_bytes(&self) -> usize {
        self.append_size_limit.saturating_mul(1024)
    }

    /// Returns `channel_size_limit` in bytes.
    #[must_use]
    pub const fn channel_size_limit_bytes(&self) -> usize {
        self.channel_size_limit.saturating_mul(1024)
    }
}

/// `[banquette.state]` section.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct StateConfig {
    /// Periodic dirty-buffer flush interval in milliseconds.
    pub flush_duration: u64,
    /// Maximum KV entries per state.
    pub kv_limit: usize,
    /// Maximum size of a single mutate delta in KiB.
    pub delta_size_limit: usize,
    /// Maximum number of snapshots per state.
    pub snapshot_limit: usize,
    /// Dirty KV buffer flush threshold.
    pub dirty_buffer: usize,
}

impl Default for StateConfig {
    fn default() -> Self {
        Self {
            flush_duration: 15000,
            kv_limit: 1024,
            delta_size_limit: 16,
            snapshot_limit: 8192,
            dirty_buffer: 32,
        }
    }
}

impl StateConfig {
    /// Returns `delta_size_limit` in bytes.
    #[must_use]
    pub const fn delta_size_limit_bytes(&self) -> usize {
        self.delta_size_limit.saturating_mul(1024)
    }
}

/// `[banquette.ephemeral]` section.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct EphemeralConfig {
    /// Maximum size of a single ephemeral TOML payload in KiB.
    pub payload_size_limit: usize,
}

impl Default for EphemeralConfig {
    fn default() -> Self {
        Self {
            payload_size_limit: 16,
        }
    }
}

impl EphemeralConfig {
    /// Returns `payload_size_limit` in bytes.
    #[must_use]
    pub const fn payload_size_limit_bytes(&self) -> usize {
        self.payload_size_limit.saturating_mul(1024)
    }
}
