use axum::Router;
use std::{env, net::SocketAddr};
use tokio::net::TcpListener;

async fn serve(addr: SocketAddr, app: Router) -> anyhow::Result<()> {
    let socket = TcpListener::bind(addr).await?;
    tracing::info!(%addr,"listening");
    axum::serve(
        socket,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(kioku_storage::shutdown())
    .await?;
    Ok(())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();
    let pool = kioku_storage::connect().await?;
    kioku_storage::migrate(&pool).await?;
    kioku_admin::migrate(&pool).await?;
    let redis = redis::Client::open(env::var("REDIS_URL")?)?
        .get_connection_manager()
        .await?;
    let port = env::var("PORT").unwrap_or_else(|_| "8080".into()).parse()?;
    let local = |port| SocketAddr::from(([127, 0, 0, 1], port));
    let gateway = kioku_api_gateway::app()
        .await?
        .nest("/hivemind", kioku_hivemind::app().await?);
    tokio::try_join!(
        serve(local(8001), kioku_admin::router(pool.clone())),
        serve(local(8081), kioku_meeting::router(pool, redis)),
        serve(local(18888), kioku_mcp::router().0),
        serve(([0, 0, 0, 0], port).into(), gateway),
    )?;
    Ok(())
}
