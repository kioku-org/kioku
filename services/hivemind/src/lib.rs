mod config;
mod db;
mod errors;
mod handlers;
mod middleware;
mod repos;
mod router;
mod services;
mod types;
mod util;

use sqlx::PgPool;
use std::sync::Arc;

use crate::services::embedding::HivemindEmbedder;
use crate::services::vector::HivemindVectorStore;

/// Shared application state, injected into all handlers.
#[derive(Clone)]
pub(crate) struct AppState {
    pub db: PgPool,
    pub settings: config::Settings,
    pub vector_store: Arc<HivemindVectorStore>,
    pub services: AppServices,
}

/// Domain services, initialized once at startup.
#[derive(Clone)]
pub(crate) struct AppServices {
    pub auth: services::auth::AuthService,
}

async fn connect(settings: &config::Settings) -> anyhow::Result<Arc<HivemindVectorStore>> {
    let db = db::connect(settings).await?;
    let embedder = HivemindEmbedder::new(settings)?;
    Ok(Arc::new(HivemindVectorStore::new(db, embedder)))
}

async fn build(
    settings: config::Settings,
) -> anyhow::Result<(axum::Router, Arc<HivemindVectorStore>)> {
    let db = db::connect(&settings).await?;
    let embedder = HivemindEmbedder::new(&settings)?;
    let vector_store = Arc::new(HivemindVectorStore::new(db.clone(), embedder));
    let state = AppState {
        db,
        settings,
        vector_store: vector_store.clone(),
        services: AppServices {
            auth: services::auth::AuthService,
        },
    };
    Ok((router::build(state), vector_store))
}

/// HTTP surface for the server. Indexing runs independently on the worker.
pub async fn app() -> anyhow::Result<axum::Router> {
    Ok(build(config::load()).await?.0)
}

/// Persistent indexing loop for the worker. Dropping this future cancels
/// in-flight work, with unfinished leases reclaimed on restart.
pub async fn run_indexer() -> anyhow::Result<()> {
    connect(&config::load()).await?.run().await;
    Ok(())
}

pub async fn standalone() -> anyhow::Result<()> {
    let settings = config::load();
    let listener = tokio::net::TcpListener::bind((settings.host.as_str(), settings.port)).await?;
    let (app, indexer) = build(settings).await?;
    tracing::info!(address = %listener.local_addr()?, "Hivemind listening");
    tokio::select! {
        result = axum::serve(listener, app).with_graceful_shutdown(async { let _ = tokio::signal::ctrl_c().await; }) => result?,
        () = indexer.run() => anyhow::bail!("indexer stopped unexpectedly"),
    }
    Ok(())
}
