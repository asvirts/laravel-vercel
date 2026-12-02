//! The `VercelService` bridge, driven the way `vercel_runtime::run` drives it:
//! with an `(AppState, Request)` tuple.
#![cfg(unix)]

use axum::body::Bytes;
use axum::extract::{Extension, OriginalUri};
use axum::http::{Request, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use http_body_util::{BodyExt, Full};
use laravel_vercel::{AppState, LogContext, VercelService};
use tower::ServiceExt;

fn app() -> Router {
    Router::new()
        .route(
            "/users/{id}",
            get(|uri: OriginalUri| async move { uri.0.to_string() }),
        )
        .route("/echo", post(|body: Bytes| async move { body }))
        .route(
            "/state",
            get(|Extension(_state): Extension<AppState>| async { "has state" }),
        )
        .route(
            "/json",
            get(|| async { Json(serde_json::json!({ "ok": true })) }),
        )
}

fn state() -> AppState {
    AppState::new(LogContext::new(None, None, None))
}

async fn call(request: Request<Full<Bytes>>) -> (StatusCode, String) {
    let response = VercelService::new(app())
        .oneshot((state(), request))
        .await
        .unwrap();
    let status = response.status();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8(body.to_vec()).unwrap())
}

fn empty() -> Full<Bytes> {
    Full::new(Bytes::new())
}

#[tokio::test]
async fn routes_original_paths() {
    let request = Request::get("/users/42?tab=posts").body(empty()).unwrap();
    assert_eq!(
        call(request).await,
        (StatusCode::OK, "/users/42?tab=posts".into())
    );
}

#[tokio::test]
async fn restores_paths_rewritten_to_the_function() {
    let request = Request::get("/index?tab=posts")
        .header("x-now-route-matches", "1=users%2F7")
        .body(empty())
        .unwrap();
    assert_eq!(
        call(request).await,
        (StatusCode::OK, "/users/7?tab=posts".into())
    );
}

#[tokio::test]
async fn streams_request_bodies_through() {
    let request = Request::post("/echo")
        .body(Full::new(Bytes::from_static(b"hello vercel")))
        .unwrap();
    assert_eq!(call(request).await, (StatusCode::OK, "hello vercel".into()));
}

#[tokio::test]
async fn exposes_app_state_extension() {
    let request = Request::get("/state").body(empty()).unwrap();
    assert_eq!(call(request).await, (StatusCode::OK, "has state".into()));
}

#[tokio::test]
async fn streams_json_responses() {
    let request = Request::get("/json").body(empty()).unwrap();
    assert_eq!(
        call(request).await,
        (StatusCode::OK, r#"{"ok":true}"#.into())
    );
}

#[tokio::test]
async fn unknown_routes_are_404() {
    let request = Request::get("/missing").body(empty()).unwrap();
    assert_eq!(call(request).await.0, StatusCode::NOT_FOUND);
}
