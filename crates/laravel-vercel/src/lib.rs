//! # laravel-vercel
//!
//! Run a Laravel Rust style application — or any [`axum::Router`] — on [Vercel Functions](https://vercel.com/docs/functions)
//! using the official [`vercel_runtime`] crate.
//!
//! ```no_run
//! use axum::{Router, routing::get};
//!
//! #[tokio::main]
//! async fn main() -> Result<(), laravel_vercel::Error> {
//!     let app = Router::new().route("/", get(|| async { "Hello from Vercel" }));
//!     laravel_vercel::run(app).await
//! }
//! ```
//!
//! The same binary runs locally (it listens on `127.0.0.1:3000`, or on
//! `$VERCEL_DEV_PORT`) and on Vercel, where `vercel_runtime` speaks Vercel's
//! function IPC protocol.
//!
//! Pair it with the `cargo-laravel-vercel` CLI, which compiles the binary and
//! writes a [Build Output API v3](https://vercel.com/docs/build-output-api)
//! bundle to `.vercel/output/`.
//!
//! ## What this crate adds on top of `vercel_runtime`
//!
//! * [`run`] / [`run_service`]: bridge an Axum service to `vercel_runtime::run`
//!   without buffering request bodies, restoring the original request path
//!   when Vercel rewrites a catch-all route to the function (see [`normalize`]).
//! * [`VercelContext`]: an extractor for Vercel's geolocation and
//!   forwarding headers.
//! * [`verify_cron_secret`] / [`CronSecretLayer`]: protect
//!   [cron job](https://vercel.com/docs/cron-jobs) endpoints with the
//!   `CRON_SECRET` bearer token.
//! * The per-invocation [`AppState`] (logging and `wait_until`) is inserted into
//!   request extensions, so handlers can take `Extension<AppState>`.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod bridge;
pub mod context;
pub mod cron;
mod error;
pub mod normalize;

pub use bridge::VercelService;
pub use context::VercelContext;
pub use cron::{CRON_SECRET_ENV, CronSecretLayer, CronSecretService, verify_cron_secret};
pub use error::Error;
/// Per-invocation runtime state from `vercel_runtime`: structured logging via
/// `log_context` and background work via `wait_until`.
pub use vercel_runtime::{AppState, LogContext};

/// Re-export of the underlying runtime crate, for advanced use.
pub use vercel_runtime;

use std::convert::Infallible;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, Response};

/// Run an Axum [`Router`] on Vercel's Rust runtime.
///
/// This is the entrypoint for your `src/bin/vercel.rs` (or whichever binary
/// `cargo laravel-vercel build` packages). It never returns under normal
/// operation; it resolves when the runtime is asked to shut down.
///
/// # Errors
///
/// Returns [`Error::Runtime`] if the runtime fails to start, for example when
/// the local port is already in use.
pub async fn run(router: Router) -> Result<(), Error> {
    run_service(router).await
}

/// Run any Axum-compatible [`tower::Service`] on Vercel's Rust runtime.
///
/// Use this instead of [`run`] when your application is wrapped in extra
/// `tower` layers that turn it into something other than a plain [`Router`].
///
/// # Errors
///
/// Returns [`Error::Runtime`] if the runtime fails to start.
pub async fn run_service<S>(service: S) -> Result<(), Error>
where
    S: tower::Service<Request<Body>, Response = Response<Body>, Error = Infallible>
        + Clone
        + Send
        + 'static,
    S::Future: Send + 'static,
{
    vercel_runtime::run(VercelService::new(service))
        .await
        .map_err(Error::Runtime)
}
