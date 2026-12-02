//! The `tower::Service` that adapts an Axum service to `vercel_runtime::run`.

use std::convert::Infallible;
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

use axum::body::{Body, Bytes, HttpBody};
use axum::http::{Request, Response};
use tower::{Service, ServiceExt};
use vercel_runtime::axum::StreamingUtils;
use vercel_runtime::{AppState, ResponseBody};

use crate::normalize;

/// Adapts an Axum service (usually a [`Router`](axum::Router)) to the
/// `Service<(AppState, Request)>` shape that [`vercel_runtime::run`] expects.
///
/// For every request it:
///
/// 1. normalizes the URI (see [`normalize`](crate::normalize)),
/// 2. inserts the invocation's [`AppState`] into the request extensions,
/// 3. hands the body to Axum as a stream (it is not buffered), and
/// 4. converts the Axum response into a `vercel_runtime` response, streaming
///    `text/event-stream` and JSON bodies.
///
/// You rarely need this type directly: [`run`](crate::run) builds it for you.
#[derive(Clone, Debug)]
pub struct VercelService<S> {
    inner: S,
}

impl<S> VercelService<S> {
    /// Wrap an Axum-compatible service.
    pub fn new(inner: S) -> Self {
        Self { inner }
    }

    /// Return the wrapped service.
    pub fn into_inner(self) -> S {
        self.inner
    }
}

impl<S, B> Service<(AppState, Request<B>)> for VercelService<S>
where
    S: Service<Request<Body>, Response = Response<Body>, Error = Infallible>
        + Clone
        + Send
        + 'static,
    S::Future: Send + 'static,
    B: HttpBody<Data = Bytes> + Send + 'static,
    B::Error: Into<axum::BoxError>,
{
    type Response = Response<ResponseBody>;
    type Error = vercel_runtime::Error;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

    fn poll_ready(&mut self, _cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        // Readiness of the inner service is awaited per request via `oneshot`
        // on a clone, so this adapter is always ready.
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, (state, request): (AppState, Request<B>)) -> Self::Future {
        let inner = self.inner.clone();
        Box::pin(async move {
            let (mut parts, body) = request.into_parts();
            normalize::normalize_parts(&mut parts);
            parts.extensions.insert(state);
            let request = Request::from_parts(parts, Body::new(body));

            let response = match inner.oneshot(request).await {
                Ok(response) => response,
                Err(never) => match never {},
            };
            StreamingUtils::process_response(response).await
        })
    }
}
