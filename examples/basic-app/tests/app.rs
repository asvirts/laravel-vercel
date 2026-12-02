//! Exercise the example app's router directly, without the Vercel runtime.

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;

async fn get(uri: &str, headers: &[(&str, &str)]) -> (StatusCode, String) {
    let mut request = Request::get(uri);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let response = basic_app::app()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8(body.to_vec()).unwrap())
}

#[tokio::test]
async fn home_page_links_static_assets() {
    let (status, body) = get("/", &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains(r#"href="/css/app.css""#));
}

#[tokio::test]
async fn hello_reports_vercel_context() {
    let (status, body) = get(
        "/api/hello",
        &[
            ("x-vercel-id", "fra1::iad1::abc-123"),
            ("x-vercel-ip-country", "DE"),
            ("x-vercel-ip-city", "Frankfurt%20am%20Main"),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let json: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(json["on_vercel"], true);
    assert_eq!(json["regions"], serde_json::json!(["fra1", "iad1"]));
    assert_eq!(json["context"]["country"], "DE");
    assert_eq!(json["context"]["city"], "Frankfurt am Main");
}

#[tokio::test]
async fn users_route_uses_path_parameters() {
    let (status, body) = get("/api/users/7", &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains(r#""id":7"#));
}

#[tokio::test]
async fn cron_requires_secret() {
    // CRON_SECRET is not set in the test process, so the endpoint fails
    // closed whatever token is sent.
    let (status, _) = get(
        "/cron/cleanup",
        &[(header::AUTHORIZATION.as_str(), "Bearer x")],
    )
    .await;
    assert_ne!(status, StatusCode::OK);
}
