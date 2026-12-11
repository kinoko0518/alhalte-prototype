//! `alht` — Official Alhalte Restaurant server CLI (`serve` / `gbgc`).

#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::process::ExitCode;

use alhalte_bistrot::{BistrotError, DEFAULT_GC_MIN_AGE_SECS, build_app, load_config, run_gbgc};
use alhalte_maitre_d::{MaitreD, pepper_from_env};
use clap::{Parser, Subcommand};
use tracing_subscriber::EnvFilter;

#[derive(Debug, Parser)]
#[command(name = "alht", version, about = "Alhalte Restaurant server (bistrot)")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Start the Alhalte HTTP/SSE server.
    Serve {
        /// Path to Restaurant.toml (defaults to ./Restaurant.toml).
        config: Option<PathBuf>,
    },
    /// Run explicit garbage collection for unbound cellar tins and orphaned room channels/states.
    Gbgc {
        /// Path to Restaurant.toml (defaults to ./Restaurant.toml).
        config: Option<PathBuf>,
    },
}

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let cli = Cli::parse();
    match run(cli).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            tracing::error!(error = %err, "alht exited with error");
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

async fn run(cli: Cli) -> Result<(), BistrotError> {
    match cli.command {
        Commands::Serve { config } => {
            let cfg = load_config(config.as_deref())?;
            let pepper = pepper_from_env()?;
            let listen_addr = cfg.restaurant.listen.clone();

            let maitre = MaitreD::open(cfg, pepper)?;
            let reaper_handle = maitre.start_reaper(std::time::Duration::from_secs(30))?;
            let app = build_app(maitre.clone());

            let listener = tokio::net::TcpListener::bind(&listen_addr).await?;
            tracing::info!(listen = %listen_addr, "alht bistrot server listening");

            let shutdown_maitre = maitre.clone();
            axum::serve(listener, app)
                .with_graceful_shutdown(async move {
                    wait_for_shutdown_signal().await;
                    tracing::info!("shutdown signal received, flushing rooms...");
                    shutdown_maitre.shutdown_all().await;
                })
                .await?;

            reaper_handle.abort();
            maitre.shutdown_all().await;
            Ok(())
        }
        Commands::Gbgc { config } => {
            let cfg = load_config(config.as_deref())?;
            let summary = run_gbgc(&cfg, DEFAULT_GC_MIN_AGE_SECS)?;
            tracing::info!(
                deleted_tins = summary.cellar.deleted_tins,
                deleted_tmps = summary.cellar.deleted_tmps,
                rooms_scanned = summary.rooms_scanned,
                deleted_messages = summary.total_deleted_messages,
                deleted_states = summary.total_deleted_states,
                deleted_snapshots = summary.total_deleted_snapshots,
                "alht gbgc complete"
            );
            Ok(())
        }
    }
}

async fn wait_for_shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {}
        () = terminate => {}
    }
}
