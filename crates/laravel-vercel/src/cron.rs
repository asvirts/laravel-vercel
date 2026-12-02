//! Protecting [Vercel Cron Job](https://vercel.com/docs/cron-jobs) endpoints.
//!
//! When the `CRON_SECRET` environment variable is set on a Vercel project,
//! Vercel sends `Authorization: Bearer <CRON_SECRET>` with every scheduled
//! invocation. These helpers reject any request to your scheduled-task routes
//! that does not carry that exact token.
//!
//! Two flavours are provided:
//!
//! * [`verify_cron_secret`], an [`axum::middleware::from_fn`] middleware that
//!   reads `CRON_SECRET` from the environment on each request:
//!
//!   ```
//!   use axum::{Router, middleware, routing::get};
//!   use laravel_vercel::verify_cron_secret;
//!
//!   let cron: Router = Router::new()
//!       .route("/cron/prune", get(|| async { "pruned" }))
//!       .route_layer(middleware::from_fn(verify_cron_secret));
//!   ```
//!
//! * [`CronSecretLayer`], a `tower` layer that can also be given the secret
//!   explicitly (handy in tests or when secrets come from elsewhere).
//!
//! Responses: `401 Unauthorized` (with `WWW-Authenticate: Bearer`) when the
//! header is missing or wrong, and `500 Internal Server Error` when no secret
//! is configured. The check fails closed: an unset or empty `CRON_SECRET`
//! never lets a request through.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use axum::body::Body;
use axum::extract::Request;
use axum::http::header::{AUTHORIZATION, WWW_AUTHENTICATE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use tower::{Layer, Service};

/// Environment variable holding the cron secret.
pub const CRON_SECRET_ENV: &str = "CRON_SECRET";

/// Axum middleware that requires `Authorization: Bearer $CRON_SECRET`.
///
/// Use it with [`axum::middleware::from_fn`]; see the
/// [module documentation](self).
pub async fn verify_cron_secret(request: Request, next: Next) -> Response {
    let secret = std::env::var(CRON_SECRET_ENV).ok();
    match check(request.headers(), secret.as_deref()) {
        Ok(()) => next.run(request).await,
        Err(rejection) => rejection.into_response(),
    }
}

/// Why a cron request was rejected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rejection {
    /// No secret is configured, so no request can be authorized.
    NotConfigured,
    /// The `Authorization` header is missing or not a bearer token.
    Missing,
    /// The bearer token does not match the secret.
    Invalid,
}

impl IntoResponse for Rejection {
    fn into_response(self) -> Response {
        match self {
            Rejection::NotConfigured => (
                StatusCode::INTERNAL_SERVER_ERROR,
                "cron secret is not configured",
            )
                .into_response(),
            Rejection::Missing | Rejection::Invalid => {
                let mut response = (StatusCode::UNAUTHORIZED, "unauthorized").into_response();
                response
                    .headers_mut()
                    .insert(WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
                response
            }
        }
    }
}

/// Validate the `Authorization` header against `secret`.
fn check(headers: &HeaderMap, secret: Option<&str>) -> Result<(), Rejection> {
    let secret = secret
        .filter(|secret| !secret.is_empty())
        .ok_or(Rejection::NotConfigured)?;
    let token = headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(bearer_token)
        .ok_or(Rejection::Missing)?;
    if constant_time_eq(token.as_bytes(), secret.as_bytes()) {
        Ok(())
    } else {
        Err(Rejection::Invalid)
    }
}

/// Extract the token from a `Bearer <token>` header value. The scheme is
/// case-insensitive, as required by RFC 9110.
fn bearer_token(value: &str) -> Option<&str> {
    let (scheme, token) = value.trim().split_once(' ')?;
    let token = token.trim();
    (scheme.eq_ignore_ascii_case("bearer") && !token.is_empty()).then_some(token)
}

/// Compare two byte strings without short-circuiting on the first
/// difference, so response timing does not reveal how much of a guessed token
/// was correct. (The length of the secret is not considered secret.)
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Where a [`CronSecretLayer`] gets its secret from.
#[derive(Clone, Debug)]
enum SecretSource {
    Env,
    Fixed(Arc<str>),
}

impl SecretSource {
    fn resolve(&self) -> Option<String> {
        match self {
            SecretSource::Env => std::env::var(CRON_SECRET_ENV).ok(),
            SecretSource::Fixed(secret) => Some(secret.to_string()),
        }
    }
}

/// A `tower` layer that requires `Authorization: Bearer <secret>` on every
/// request, with the same responses as [`verify_cron_secret`].
///
/// ```
/// use axum::{Router, routing::post};
/// use laravel_vercel::CronSecretLayer;
///
/// let app: Router = Router::new()
///     .route("/cron/report", post(|| async { "sent" }))
///     .route_layer(CronSecretLayer::from_env());
/// ```
#[derive(Clone, Debug)]
pub struct CronSecretLayer {
    source: SecretSource,
}

impl CronSecretLayer {
    /// Read the secret from `CRON_SECRET` on each request.
    pub fn from_env() -> Self {
        Self {
            source: SecretSource::Env,
        }
    }

    /// Use a fixed secret. An empty secret rejects every request.
    pub fn new(secret: impl Into<String>) -> Self {
        Self {
            source: SecretSource::Fixed(Arc::from(secret.into())),
        }
    }
}

impl<S> Layer<S> for CronSecretLayer {
    type Service = CronSecretService<S>;

    fn layer(&self, inner: S) -> Self::Service {
        CronSecretService {
            inner,
            source: self.source.clone(),
        }
    }
}

/// The service produced by [`CronSecretLayer`].
#[derive(Clone, Debug)]
pub struct CronSecretService<S> {
    inner: S,
    source: SecretSource,
}

impl<S> Service<Request<Body>> for CronSecretService<S>
where
    S: Service<Request<Body>, Response = Response> + Send + 'static,
    S::Error: Send + 'static,
    S::Future: Send + 'static,
{
    type Response = Response;
    type Error = S::Error;
    type Future = Pin<Box<dyn Future<Output = Result<Response, S::Error>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, request: Request<Body>) -> Self::Future {
        let secret = self.source.resolve();
        match check(request.headers(), secret.as_deref()) {
            Ok(()) => Box::pin(self.inner.call(request)),
            Err(rejection) => Box::pin(std::future::ready(Ok(rejection.into_response()))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn auth(value: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(AUTHORIZATION, HeaderValue::from_str(value).unwrap());
        headers
    }

    #[test]
    fn accepts_matching_token() {
        assert_eq!(check(&auth("Bearer s3cret"), Some("s3cret")), Ok(()));
        assert_eq!(check(&auth("bearer   s3cret "), Some("s3cret")), Ok(()));
    }

    #[test]
    fn rejects_wrong_or_malformed_tokens() {
        let secret = Some("s3cret");
        assert_eq!(check(&HeaderMap::new(), secret), Err(Rejection::Missing));
        assert_eq!(
            check(&auth("Basic s3cret"), secret),
            Err(Rejection::Missing)
        );
        assert_eq!(check(&auth("Bearer"), secret), Err(Rejection::Missing));
        assert_eq!(
            check(&auth("Bearer s3cre"), secret),
            Err(Rejection::Invalid)
        );
        assert_eq!(
            check(&auth("Bearer S3CRET"), secret),
            Err(Rejection::Invalid)
        );
    }

    #[test]
    fn fails_closed_without_secret() {
        assert_eq!(check(&auth("Bearer "), None), Err(Rejection::NotConfigured));
        assert_eq!(
            check(&auth("Bearer x"), Some("")),
            Err(Rejection::NotConfigured)
        );
    }
}
