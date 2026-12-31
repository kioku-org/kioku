mod auth;
mod config;
mod proxy;
mod ratelimit;
mod routes;
mod state;

use axum::middleware;
use config::Config;
use state::AppState;

use tower_http::cors::{AllowHeaders, AllowMethods, Any, CorsLayer};

pub async fn app() -> anyhow::Result<axum::Router> {
    let config = Config::from_env()?;
    let cors_origins = config.cors_origins.clone();
    let state = AppState::new(config).await?;

    let cors = if cors_origins == ["*".to_string()] {
        CorsLayer::new()
            .allow_origin(Any)
            .allow_methods(Any)
            .allow_headers(Any)
    } else {
        let origins: Vec<_> = cors_origins.iter().filter_map(|o| o.parse().ok()).collect();
        CorsLayer::new()
            .allow_origin(origins)
            .allow_credentials(true)
            .allow_methods(AllowMethods::mirror_request())
            .allow_headers(AllowHeaders::mirror_request())
    };

    let app = routes::router(&state)
        .layer(middleware::from_fn_with_state(
            state.clone(),
            ratelimit::middleware,
        ))
        .layer(cors)
        .layer(tower_http::trace::TraceLayer::new_for_http())
        .with_state(state);

    Ok(app)
}
