#![recursion_limit = "256"]

mod auth;
mod bot_admin;
mod chat_media;
mod error;
mod keyword_replies;
mod managed_qq;
mod onebot;
mod qq_worker;
mod routes;
mod state;

use state::{AppState, Config};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,dice_server=debug".into()),
        )
        .with(tracing_subscriber::fmt::layer().json())
        .init();
    let config = Config::from_env()?;
    let bind = config.bind.clone();
    let state = AppState::new(config).await?;
    match onebot::prune_transport_event_receipts(&state).await {
        Ok(pruned) if pruned > 0 => tracing::info!(pruned, "pruned stale transport receipts"),
        Ok(_) => {}
        Err(error) => tracing::warn!(%error, "failed to prune stale transport receipts"),
    }
    tokio::spawn(qq_worker::run_manager(state.clone()));
    let app = routes::router(state);
    let listener = tokio::net::TcpListener::bind(&bind).await?;
    tracing::info!(%bind,"dice keeper server listening");
    let server = axum::serve(listener, app);
    tokio::select! {
        result = server => result?,
        result = shutdown_signal() => {
            result?;
            tracing::info!("shutdown signal received");
        }
    }
    Ok(())
}

#[cfg(unix)]
async fn shutdown_signal() -> anyhow::Result<()> {
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    tokio::select! {
        result = tokio::signal::ctrl_c() => result?,
        _ = terminate.recv() => {}
    }
    Ok(())
}

#[cfg(not(unix))]
async fn shutdown_signal() -> anyhow::Result<()> {
    tokio::signal::ctrl_c().await?;
    Ok(())
}
