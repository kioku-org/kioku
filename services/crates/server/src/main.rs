use axum::{
    http::{header, HeaderValue},
    response::Response,
    Router,
};
use std::{env, net::SocketAddr};
use tokio::net::TcpListener;

async fn dashboard_cache(mut response: Response) -> Response {
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    // The build places the JS and WASM together under a digest of both files.
    let policy = if response.status().is_success()
        && (content_type.contains("javascript") || content_type == "application/wasm")
    {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static(policy));
    response
        .headers_mut()
        .append(header::VARY, HeaderValue::from_static("Accept-Encoding"));
    response
}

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
    let bind = env::var("KIOKU_BIND_ADDR")
        .unwrap_or_else(|_| "0.0.0.0".into())
        .parse()?;
    let meeting_port = env::var("KIOKU_MEETING_PORT")
        .unwrap_or_else(|_| "8081".into())
        .parse()?;
    let local = |port| SocketAddr::from(([127, 0, 0, 1], port));
    let gateway = kioku_api_gateway::app()
        .await?
        .nest("/hivemind", kioku_hivemind::app().await?);
    let gateway = match env::var("KIOKU_DASHBOARD_DIR") {
        Ok(dir) if !dir.is_empty() => {
            anyhow::ensure!(
                std::path::Path::new(&dir).join("index.html").is_file(),
                "missing dashboard index.html"
            );
            let site = Router::new()
                .nest_service(
                    "/dashboard",
                    tower_http::services::ServeDir::new(dir).precompressed_gzip(),
                )
                .layer(axum::middleware::map_response(dashboard_cache));
            gateway.merge(site)
        }
        _ => gateway,
    };
    tokio::try_join!(
        serve(local(8001), kioku_admin::router(pool.clone())),
        serve(local(meeting_port), kioku_meeting::router(pool, redis)),
        serve(local(18888), kioku_mcp::router().0),
        serve(SocketAddr::new(bind, port), gateway),
    )?;
    Ok(())
}
