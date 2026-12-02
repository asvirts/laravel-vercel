//! A small Laravel Rust style application: route files under `routes/`, one
//! `app()` function that assembles them, and a separate Vercel entrypoint in
//! `src/bin/vercel.rs`.

pub mod routes;

use axum::Router;

/// Build the application router.
pub fn app() -> Router {
    Router::new()
        .merge(routes::web::routes())
        .nest("/api", routes::api::routes())
        .nest("/cron", routes::cron::routes())
}
