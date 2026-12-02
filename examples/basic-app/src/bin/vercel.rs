//! Vercel entrypoint, packaged by `cargo laravel-vercel build`.
//!
//! Run it locally with `cargo run --bin vercel` (listens on 127.0.0.1:3000).

#[tokio::main]
async fn main() -> Result<(), laravel_vercel::Error> {
    laravel_vercel::run(basic_app::app()).await
}
