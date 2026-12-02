//! `verify_cron_secret` (env-driven `from_fn` middleware) and
//! `CronSecretLayer` (explicit secret), exercised through a router with
//! `tower::ServiceExt::oneshot`.
//!
//! The environment-driven tests share one process-wide variable, so they all
//! live in a single `#[tokio::test]` to avoid racing each other.

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use axum::middleware;
use axum::routing::get;
use http_body_util::BodyExt;
use laravel_vercel::{CRON_SECRET_ENV, CronSecretLayer, verify_cron_secret};
use tower::ServiceExt;

const SECRET: &str = "test-cron-secret-0123456789";

fn env_app() -> Router {
    Router::new()
        .route("/cron/cleanup", get(|| async { "cleaned" }))
        .route_layer(middleware::from_fn(verify_cron_secret))
        .route("/public", get(|| async { "public" }))
}

fn layer_app(secret: &str) -> Router {
    Router::new()
        .route("/cron/cleanup", get(|| async { "cleaned" }))
        .route_layer(CronSecretLayer::new(secret))
}

fn request(path: &str, authorization: Option<&str>) -> Request<Body> {
    let mut builder = Request::builder().uri(path);
    if let Some(value) = authorization {
        builder = builder.header(header::AUTHORIZATION, value);
    }
    builder.body(Body::empty()).unwrap()
}

async fn send(app: Router, request: Request<Body>) -> (StatusCode, Option<String>, String) {
    let response = app.oneshot(request).await.unwrap();
    let status = response.status();
    let www_authenticate = response
        .headers()
        .get(header::WWW_AUTHENTICATE)
        .map(|value| value.to_str().unwrap().to_owned());
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        www_authenticate,
        String::from_utf8(body.to_vec()).unwrap(),
    )
}

#[tokio::test]
async fn verify_cron_secret_reads_cron_secret_from_env() {
    let bearer = format!("Bearer {SECRET}");

    // SAFETY: this is the only test in this binary touching the environment,
    // and nothing else reads it concurrently.
    unsafe { std::env::remove_var(CRON_SECRET_ENV) };

    // Not configured: fail closed, even with a token.
    let (status, _, _) = send(env_app(), request("/cron/cleanup", Some(&bearer))).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);

    // SAFETY: see above.
    unsafe { std::env::set_var(CRON_SECRET_ENV, SECRET) };

    // Valid token.
    let (status, _, body) = send(env_app(), request("/cron/cleanup", Some(&bearer))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "cleaned");

    // Missing token.
    let (status, www_authenticate, _) = send(env_app(), request("/cron/cleanup", None)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(www_authenticate.as_deref(), Some("Bearer"));

    // Invalid token.
    let (status, www_authenticate, body) = send(
        env_app(),
        request("/cron/cleanup", Some("Bearer not-the-secret")),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(www_authenticate.as_deref(), Some("Bearer"));
    assert_ne!(body, "cleaned");

    // Wrong scheme.
    let (status, _, _) = send(
        env_app(),
        request("/cron/cleanup", Some(&format!("Basic {SECRET}"))),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Routes outside the `route_layer` are unaffected.
    let (status, _, body) = send(env_app(), request("/public", None)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "public");

    // SAFETY: see above.
    unsafe { std::env::remove_var(CRON_SECRET_ENV) };
}

#[tokio::test]
async fn layer_accepts_valid_token() {
    let (status, _, body) = send(
        layer_app(SECRET),
        request("/cron/cleanup", Some(&format!("Bearer {SECRET}"))),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "cleaned");
}

#[tokio::test]
async fn layer_rejects_missing_token() {
    let (status, www_authenticate, _) =
        send(layer_app(SECRET), request("/cron/cleanup", None)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(www_authenticate.as_deref(), Some("Bearer"));
}

#[tokio::test]
async fn layer_rejects_invalid_token() {
    let (status, _, _) = send(
        layer_app(SECRET),
        request("/cron/cleanup", Some("Bearer wrong")),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn layer_with_empty_secret_rejects_everything() {
    let (status, _, _) = send(layer_app(""), request("/cron/cleanup", Some("Bearer "))).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
}

#[tokio::test]
async fn unknown_routes_still_404() {
    let (status, _, _) = send(layer_app(SECRET), request("/nope", None)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
