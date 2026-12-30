mod app;
mod auth;
mod clients;
mod config;
mod error;
mod tools;
mod transport;

use axum::{routing::get, Json, Router};
use config::Config;
use std::sync::Arc;
use tower_http::cors::CorsLayer;
use tower_http::trace::TraceLayer;

async fn health() -> Json<serde_json::Value> {
    Json(serde_json::json!({"status": "ok"}))
}

pub use tools::parser::{parse_meeting_url, ParseMeetingLinkResponse};
pub fn router() -> (Router, u16) {
    let config = Arc::new(Config::from_env());
    let http = reqwest::Client::new();
    let port = config.port;

    let app = Router::new()
        .route("/health", get(health))
        .merge(transport::mcp_routes(http, config))
        .layer(TraceLayer::new_for_http())
        .layer(CorsLayer::permissive());

    (app, port)
}
