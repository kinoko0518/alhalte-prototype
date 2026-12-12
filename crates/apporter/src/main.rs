//! `apporter` CLI — low-level utilities for importing external VTT logs into Alhalte room ZIPs.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use alhalte_core::{Address64, ManifestId, UserId};
use apporter::{
    ApporterError, ChannelBuildOptions, build_ccfolia_channel, extract_ccfolia_assets,
    inspect_ccfolia_logs, pack_room_dir, parse_ccfolia_log_json, write_extracted_assets,
};
use clap::{Parser, Subcommand};

#[derive(Debug, Parser)]
#[command(
    name = "apporter",
    version,
    about = "Low-level importer utilities for converting CCFOLIA logs into Alhalte room ZIP components."
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Inspect CCFOLIA log JSON files (channels, speakers, timestamps, embedded/missing images).
    Inspect {
        /// Input CCFOLIA log JSON files.
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Output as JSON instead of TOML.
        #[arg(long)]
        json: bool,
    },

    /// Extract embedded base64 images, compute BLAKE3 TinIds, and write uploadable asset files + manifest.
    ExtractAssets {
        /// Input CCFOLIA log JSON files.
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Output directory where `<tin_id>.<ext>` files will be written.
        #[arg(long)]
        out_dir: PathBuf,
        /// Optional path to write the `hash_to_tin` and asset list manifest TOML.
        #[arg(long)]
        manifest: Option<PathBuf>,
    },

    /// Convert messages from CCFOLIA log JSON files into an Alhalte `channels/<16hex>.toml` file.
    CcfoliaChannel {
        /// Input CCFOLIA log JSON files.
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Target 64-bit Alhalte channel address (16 lowercase hex chars).
        #[arg(long)]
        address: String,
        /// Filter to only include messages matching these `channelName` or `channel` values (repeatable).
        #[arg(long = "channel")]
        channels: Vec<String>,
        /// Exclude messages matching these `channelName` or `channel` values (repeatable).
        #[arg(long = "exclude-channel")]
        exclude_channels: Vec<String>,
        /// Optional TOML file mapping `"speaker name" = "00000003"` (`ManifestId`).
        #[arg(long)]
        speaker_map: Option<PathBuf>,
        /// Optional 32-hex `UserId` to record as `account_id` on every message.
        #[arg(long)]
        account_id: Option<String>,
        /// Keep raw dice commands instead of wrapping `extend.roll` into `{{roll|...}}` markers.
        #[arg(long)]
        no_freeze_rolls: bool,
        /// Output path for the generated `channels/<16hex>.toml` file.
        #[arg(long, short)]
        out: PathBuf,
    },

    /// Validate a room directory (`manifests/`, `states/`, `channels/`, `snapshots/`, `account.toml`) and pack it into a room ZIP.
    Pack {
        /// Input room directory.
        dir: PathBuf,
        /// Output ZIP file path.
        #[arg(long, short)]
        out: PathBuf,
        /// Use Deflate compression instead of uncompressed Stored entries.
        #[arg(long)]
        deflate: bool,
    },
}

fn load_logs(files: &[PathBuf]) -> Result<Vec<(String, apporter::CcfoliaLogFile)>, ApporterError> {
    let mut out = Vec::with_capacity(files.len());
    for path in files {
        let raw = fs::read_to_string(path)?;
        let parsed = parse_ccfolia_log_json(&raw).map_err(|e| {
            ApporterError::InvalidInput(format!("failed to parse '{}': {e}", path.display()))
        })?;
        let label = path
            .file_name()
            .and_then(|s| s.to_str())
            .map(str::to_string)
            .unwrap_or_else(|| path.display().to_string());
        out.push((label, parsed));
    }
    Ok(out)
}

fn run(cli: Cli) -> Result<(), ApporterError> {
    match cli.command {
        Commands::Inspect { files, json } => {
            let loaded = load_logs(&files)?;
            let report = inspect_ccfolia_logs(&loaded);
            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                println!("{}", toml::to_string_pretty(&report)?);
            }
        }
        Commands::ExtractAssets {
            files,
            out_dir,
            manifest,
        } => {
            let loaded = load_logs(&files)?;
            let logs: Vec<_> = loaded.into_iter().map(|(_, l)| l).collect();
            let assets = extract_ccfolia_assets(&logs)?;
            let asset_manifest = write_extracted_assets(&assets, &out_dir)?;
            let manifest_toml = toml::to_string_pretty(&asset_manifest)?;
            if let Some(manifest_path) = manifest {
                if let Some(parent) = manifest_path.parent()
                    && !parent.as_os_str().is_empty()
                {
                    fs::create_dir_all(parent)?;
                }
                fs::write(&manifest_path, &manifest_toml)?;
            } else {
                print!("{manifest_toml}");
            }
            eprintln!(
                "Extracted {} unique assets ({} hash mappings) into {}",
                asset_manifest.assets.len(),
                asset_manifest.hash_to_tin.len(),
                out_dir.display()
            );
        }
        Commands::CcfoliaChannel {
            files,
            address,
            channels,
            exclude_channels,
            speaker_map,
            account_id,
            no_freeze_rolls,
            out,
        } => {
            let addr: Address64 = address.parse()?;
            let mut opts = ChannelBuildOptions::new(addr);
            opts.include_channels = channels;
            opts.exclude_channels = exclude_channels;
            opts.freeze_rolls = !no_freeze_rolls;
            if let Some(raw_uid) = account_id {
                opts.account_id = Some(raw_uid.parse::<UserId>()?);
            }
            if let Some(map_path) = speaker_map {
                let raw = fs::read_to_string(&map_path)?;
                let parsed: BTreeMap<String, String> = toml::from_str(&raw)?;
                for (name, mid_str) in parsed {
                    let mid: ManifestId = mid_str.parse()?;
                    opts.speaker_map.insert(name, mid);
                }
            }
            let loaded = load_logs(&files)?;
            let logs: Vec<_> = loaded.into_iter().map(|(_, l)| l).collect();
            let doc = build_ccfolia_channel(&logs, &opts)?;
            let serialized = doc.to_toml()?;
            if let Some(parent) = out.parent()
                && !parent.as_os_str().is_empty()
            {
                fs::create_dir_all(parent)?;
            }
            fs::write(&out, serialized)?;
            eprintln!(
                "Wrote {} messages to {} (address {})",
                doc.messages.len(),
                out.display(),
                addr
            );
        }
        Commands::Pack { dir, out, deflate } => {
            let zip_bytes = pack_room_dir(&dir, deflate)?;
            if let Some(parent) = out.parent()
                && !parent.as_os_str().is_empty()
            {
                fs::create_dir_all(parent)?;
            }
            fs::write(&out, &zip_bytes)?;
            eprintln!(
                "Packed room directory {} into {} ({} bytes)",
                dir.display(),
                out.display(),
                zip_bytes.len()
            );
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}
