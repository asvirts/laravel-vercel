use std::net::{IpAddr, Ipv4Addr};

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::routing::get;
use http_body_util::BodyExt;
use laravel_vercel::VercelContext;
use tower::ServiceExt;

/// Echo the extracted context back as its `Debug` form, so the test sees
/// exactly what a handler would.
fn app() -> Router {
    Router::new().route(
        "/ctx",
        get(|ctx: VercelContext| async move { format!("{ctx:?}") }),
    )
}

async fn extract(request: Request<Body>) -> VercelContext {
    // Extract directly too, and check the handler round-trip agrees with it.
    let expected = VercelContext::from_headers(request.headers());
    let response = app().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(std::str::from_utf8(&body).unwrap(), format!("{expected:?}"));
    expected
}

#[tokio::test]
async fn extracts_vercel_headers() {
    let request = Request::builder()
        .uri("/ctx")
        .header(
            "x-vercel-id",
            "cle1::iad1::abcde-1700000000000-0123456789ab",
        )
        .header("x-vercel-ip-country", "US")
        .header("x-vercel-ip-country-region", "CA")
        .header("x-vercel-ip-city", "San%20Francisco")
        .header("x-vercel-ip-continent", "NA")
        .header("x-vercel-ip-postal-code", "94107")
        .header("x-vercel-ip-latitude", "37.7749")
        .header("x-vercel-ip-longitude", "-122.4194")
        .header("x-vercel-ip-timezone", "America/Los_Angeles")
        .header("x-vercel-deployment-url", "my-app-abc123.vercel.app")
        .header("x-forwarded-for", "203.0.113.7, 10.0.0.1")
        .header("x-forwarded-host", "my-app.vercel.app")
        .header("x-forwarded-proto", "https")
        .header("host", "internal.local")
        .body(Body::empty())
        .unwrap();

    let ctx = extract(request).await;

    assert!(ctx.is_vercel());
    assert_eq!(
        ctx.request_id.as_deref(),
        Some("cle1::iad1::abcde-1700000000000-0123456789ab")
    );
    assert_eq!(ctx.regions(), vec!["cle1", "iad1"]);
    assert_eq!(ctx.country.as_deref(), Some("US"));
    assert_eq!(ctx.country_region.as_deref(), Some("CA"));
    assert_eq!(ctx.city.as_deref(), Some("San Francisco"));
    assert_eq!(ctx.continent.as_deref(), Some("NA"));
    assert_eq!(ctx.postal_code.as_deref(), Some("94107"));
    assert_eq!(ctx.latitude, Some(37.7749));
    assert_eq!(ctx.longitude, Some(-122.4194));
    assert_eq!(ctx.timezone.as_deref(), Some("America/Los_Angeles"));
    assert_eq!(
        ctx.deployment_url.as_deref(),
        Some("my-app-abc123.vercel.app")
    );
    assert_eq!(ctx.forwarded_for, vec!["203.0.113.7", "10.0.0.1"]);
    assert_eq!(
        ctx.client_ip,
        Some(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 7)))
    );
    assert_eq!(ctx.host.as_deref(), Some("my-app.vercel.app"));
    assert_eq!(ctx.proto.as_deref(), Some("https"));
}

#[tokio::test]
async fn prefers_x_real_ip_and_tolerates_ports() {
    let request = Request::builder()
        .uri("/ctx")
        .header("x-real-ip", "198.51.100.2:443")
        .header("x-vercel-forwarded-for", "192.0.2.1")
        .header("x-forwarded-for", "203.0.113.7")
        .body(Body::empty())
        .unwrap();

    let ctx = extract(request).await;
    assert_eq!(ctx.client_ip, Some("198.51.100.2".parse().unwrap()));

    let request = Request::builder()
        .uri("/ctx")
        .header("x-vercel-forwarded-for", "2001:db8::1, 10.0.0.1")
        .header("x-forwarded-for", "203.0.113.7")
        .body(Body::empty())
        .unwrap();
    let ctx = extract(request).await;
    assert_eq!(ctx.client_ip, Some("2001:db8::1".parse().unwrap()));
}

#[tokio::test]
async fn missing_headers_yield_an_empty_context() {
    let request = Request::builder()
        .uri("/ctx")
        .header("x-vercel-ip-latitude", "not-a-number")
        .header("x-forwarded-for", "not-an-ip")
        .body(Body::empty())
        .unwrap();

    let ctx = extract(request).await;

    assert!(!ctx.is_vercel());
    assert!(ctx.regions().is_empty());
    assert_eq!(ctx.country, None);
    assert_eq!(ctx.city, None);
    assert_eq!(ctx.latitude, None);
    assert_eq!(ctx.client_ip, None);
    assert_eq!(ctx.forwarded_for, vec!["not-an-ip"]);
    assert_eq!(ctx.host, None);
}

#[tokio::test]
async fn host_falls_back_to_host_header() {
    let request = Request::builder()
        .uri("/ctx")
        .header("host", "localhost:3000")
        .body(Body::empty())
        .unwrap();

    let ctx = extract(request).await;
    assert_eq!(ctx.host.as_deref(), Some("localhost:3000"));
}
