//! HTML pages.

use axum::Router;
use axum::response::Html;
use axum::routing::get;

/// Web routes.
pub fn routes() -> Router {
    Router::new().route("/", get(home))
}

async fn home() -> Html<&'static str> {
    Html(
        r#"<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8">
    <meta name="viewport" content="width=device-width, initial-scale=1">
    <title>Laravel Rust on Vercel</title>
    <link rel="icon" href="/favicon.svg">
    <link rel="stylesheet" href="/css/app.css">
  </head>
  <body>
    <main>
      <h1>Laravel Rust on Vercel</h1>
      <p>This page is rendered by Rust. The stylesheet and icon are static files served by Vercel's CDN.</p>
      <p><a href="/api/hello">/api/hello</a> shows what Vercel knows about your request.</p>
    </main>
  </body>
</html>
"#,
    )
}
