//! Scheduled tasks, invoked by Vercel Cron Jobs.
//!
//! The schedule lives in `[package.metadata.vercel]` in `Cargo.toml`. Every
//! route here requires `Authorization: Bearer $CRON_SECRET`.

use axum::routing::get;
use axum::{Extension, Json, Router, middleware};
use laravel_vercel::{AppState, verify_cron_secret};
use serde_json::{Value, json};

/// Cron routes, mounted under `/cron`.
pub fn routes() -> Router {
    Router::new()
        .route("/cleanup", get(cleanup))
        .route_layer(middleware::from_fn(verify_cron_secret))
}

/// Pretend to prune stale records. `AppState` is only present when running
/// under `laravel_vercel::run`, so it is optional here.
async fn cleanup(state: Option<Extension<AppState>>) -> Json<Value> {
    let pruned = 0;
    if let Some(Extension(state)) = state {
        state
            .log_context
            .info(&format!("cleanup finished, pruned {pruned} records"));
    }
    Json(json!({ "ok": true, "pruned": pruned }))
}
