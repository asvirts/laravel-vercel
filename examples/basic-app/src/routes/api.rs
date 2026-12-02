//! JSON API.

use axum::extract::Path;
use axum::routing::get;
use axum::{Json, Router};
use laravel_vercel::VercelContext;
use serde_json::{Value, json};

/// API routes, mounted under `/api`.
pub fn routes() -> Router {
    Router::new()
        .route("/hello", get(hello))
        .route("/users/{id}", get(user))
}

/// Echo the Vercel request context (geolocation, request id, client IP).
async fn hello(ctx: VercelContext) -> Json<Value> {
    Json(json!({
        "message": "Hello from Laravel Rust on Vercel",
        "on_vercel": ctx.is_vercel(),
        "regions": ctx.regions(),
        "context": ctx,
    }))
}

async fn user(Path(id): Path<u64>) -> Json<Value> {
    Json(json!({ "id": id, "name": format!("User {id}") }))
}
