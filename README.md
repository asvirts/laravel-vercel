<img src="assets/icon.svg" width="64" height="64" alt="">

# laravel-vercel

Deploy **Laravel Rust** (Axum/Tokio) applications — or any `axum::Router` — to
**Vercel Functions**, using Vercel's official
[`vercel_runtime`](https://crates.io/crates/vercel_runtime) and the
[Build Output API v3](https://vercel.com/docs/build-output-api).

| Crate | What it is |
| --- | --- |
| [`laravel-vercel`](crates/laravel-vercel) | Runtime adapter: `laravel_vercel::run(router)`, a `VercelContext` extractor, and `CRON_SECRET` middleware. |
| [`cargo-laravel-vercel`](crates/cargo-laravel-vercel) | Cargo subcommand: `cargo laravel-vercel build` compiles your app and writes `.vercel/output/`. |
| [`examples/basic-app`](examples/basic-app) | A small app with web/API/cron routes and static assets. |

## How it works

```text
            ┌──────────────── Vercel ────────────────┐
request ──▶ │ 1. { "handle": "filesystem" }           │──▶ .vercel/output/static/  (public/, Vite build)
            │ 2. { "src": "/(.*)", "dest": "/index" } │──▶ functions/index.func/bootstrap
            └─────────────────────────────────────────┘          │
                                                                 ▼
                                    vercel_runtime::run ─▶ laravel_vercel::VercelService ─▶ your axum::Router
```

`cargo laravel-vercel build` produces one function, `index`, that receives every
request not matched by a static file. Your binary calls `laravel_vercel::run`,
which hands each request to your router with the original path, Vercel's
per-invocation `AppState`, and a streamed body.

## Quickstart

### 1. Install the CLI

```sh
cargo install cargo-laravel-vercel
# before the first crates.io release, install from GitHub instead:
cargo install --locked --git https://github.com/asvirts/laravel-vercel cargo-laravel-vercel
```

### 2. Add the entrypoint

From your app's root (the directory with `Cargo.toml`):

```sh
cargo laravel-vercel init
```

This writes `src/bin/vercel.rs` and prints the `Cargo.toml` additions and Vercel
settings for your project. The entrypoint looks like:

```rust
// src/bin/vercel.rs
#[tokio::main]
async fn main() -> Result<(), laravel_vercel::Error> {
    laravel_vercel::run(my_app::app()).await // your axum::Router
}
```

It runs locally too: `cargo run --bin vercel` listens on `127.0.0.1:3000` (or
`$VERCEL_DEV_PORT`).

### 3. `Cargo.toml`

```toml
[dependencies]
laravel-vercel = "0.1"
axum = "0.8"
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }

# Optional: cron jobs and function settings (see "Configuration" below)
[package.metadata.vercel]
crons = [{ path = "/cron/cleanup", schedule = "0 3 * * *" }]

[package.metadata.vercel.function]
max-duration = 30

# Recommended: small, fast binaries
[profile.release]
codegen-units = 1
lto = "fat"
strip = true
```

Binaries under `src/bin/` are discovered automatically; add a `[[bin]]` section
only if you have turned `autobins` off or keep the file elsewhere.

### 4. Build and deploy

**Option A: let Vercel build it.** Vercel's build image does not ship Rust, so
install it in the Install Command. In **Project Settings → Build & Deployment**:

| Setting | Value |
| --- | --- |
| Framework Preset | `Other` |
| Install Command | `curl https://sh.rustup.rs -sSf \| sh -s -- -y --profile minimal && . "$HOME/.cargo/env" && cargo install cargo-laravel-vercel --locked` |
| Build Command | `. "$HOME/.cargo/env" && cargo laravel-vercel build` |
| Output Directory | leave empty (`.vercel/output` is picked up automatically) |
| Root Directory | the directory containing your app's `Cargo.toml` |

Or commit the same thing as `vercel.json`:

```json
{
  "$schema": "https://openapi.vercel.sh/vercel.json",
  "framework": null,
  "installCommand": "curl https://sh.rustup.rs -sSf | sh -s -- -y --profile minimal && . \"$HOME/.cargo/env\" && cargo install cargo-laravel-vercel --locked",
  "buildCommand": ". \"$HOME/.cargo/env\" && cargo laravel-vercel build"
}
```

Vercel's build machines are x86_64 Linux, so the default target needs no extra
setup there. If your project has a `package.json` with a `build` script, the
CLI installs Node dependencies when `node_modules/` is missing and runs the
build (for example Vite) first.

**Option B: build elsewhere, upload the output.** On Linux or in CI:

```sh
cargo laravel-vercel build
vercel deploy --prebuilt          # add --prod for production
```

From macOS or Windows, cross-compile with
[cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild):

```sh
cargo install cargo-zigbuild      # also needs zig: `brew install zig` / `pip install ziglang`
rustup target add x86_64-unknown-linux-gnu
cargo laravel-vercel build --zigbuild
# pin glibc to Vercel's Amazon Linux 2023 (glibc 2.34) if you link C libraries:
cargo laravel-vercel build --zigbuild --target x86_64-unknown-linux-gnu.2.34
```

## The `laravel-vercel` library

### `run`

```rust
pub async fn run(router: axum::Router) -> Result<(), laravel_vercel::Error>
```

Wraps the router in `laravel_vercel::VercelService`, a `tower::Service` that
plugs into `vercel_runtime::run`. For each request it:

- **Restores the original path.** Requests normally reach the function with
  their original path. If one arrives rewritten to the function path (`/index`),
  the path is rebuilt from the route's capture group, which Vercel forwards in
  `x-now-route-matches`. The query string is kept. Absolute-form request targets
  are converted to origin form. Paths that are already correct are not changed.
- Inserts the per-invocation `laravel_vercel::AppState` (structured logs through
  `state.log_context`, background work through `state.wait_until(...)`) into
  the request extensions.
- Streams the request body into Axum. Responses with `text/event-stream` or JSON
  content types are streamed back; other responses are buffered.

Use `run_service` instead if your app is a `tower` stack rather than a plain
`Router`.

### `VercelContext`

An extractor for Vercel's [request headers](https://vercel.com/docs/headers/request-headers).
It never rejects a request: every field is optional, and they are all empty
when running locally.

```rust
use laravel_vercel::VercelContext;

async fn hello(ctx: VercelContext) -> String {
    format!(
        "Hi from {}, {} (request {:?}, ip {:?})",
        ctx.city.as_deref().unwrap_or("?"),     // x-vercel-ip-city, percent-decoded
        ctx.country.as_deref().unwrap_or("?"),  // x-vercel-ip-country
        ctx.request_id,                         // x-vercel-id
        ctx.client_ip,                          // x-real-ip / x-vercel-forwarded-for / x-forwarded-for
    )
}
```

Fields: `request_id`, `client_ip`, `forwarded_for`, `country`,
`country_region`, `city`, `continent`, `postal_code`, `latitude`, `longitude`,
`timezone`, `host`, `proto` and `deployment_url`. Helper methods: `is_vercel()`
and `regions()`. Enable the `serde` feature to derive `Serialize`.

### Cron jobs: `verify_cron_secret`

When you set `CRON_SECRET` in your Vercel project, Vercel sends
`Authorization: Bearer <CRON_SECRET>` with each scheduled invocation. Protect
your scheduled-task routes with:

```rust
use axum::{Router, middleware, routing::get};
use laravel_vercel::verify_cron_secret;

let cron = Router::new()
    .route("/cron/cleanup", get(cleanup))
    .route_layer(middleware::from_fn(verify_cron_secret));
```

A missing, malformed or wrong token gets `401 Unauthorized` with
`WWW-Authenticate: Bearer`. If `CRON_SECRET` is unset or empty, every request is
rejected with `500`. Tokens are compared in constant time.
`CronSecretLayer::new(secret)` does the same check with an explicit secret, as
a `tower` layer.

## The `cargo laravel-vercel` CLI

### `build`

```text
cargo laravel-vercel build [OPTIONS]

      --bin <NAME>          Binary to deploy (default: a bin named `vercel`, or the only bin)
      --target <TRIPLE>     Target triple [default: x86_64-unknown-linux-gnu]
      --zigbuild            Use `cargo zigbuild` (cross-compiling from macOS/Windows)
      --skip-frontend       Don't run `<npm|pnpm|yarn|bun> run build`
      --public-dir <PATH>   Static assets directory [default: public]
      --manifest-path <PATH>  Cargo.toml of the app [default: Cargo.toml]
```

The build steps are:

1. **Frontend.** If `package.json` has a `build` script, the CLI picks the
   package manager from the `packageManager` field, then from the lockfile
   (`pnpm-lock.yaml`, `yarn.lock`, `bun.lock`/`bun.lockb`), falling back to npm.
   It runs `install` if `node_modules/` is missing, then `run build`.
2. **Compile.** `cargo build --release --package <pkg> --bin <bin> --target <triple>`,
   or `cargo zigbuild` with the same arguments.
3. **Output.** Only after both steps succeed, `.vercel/output/` is deleted and
   written again. The rest of `.vercel/`, such as `project.json`, is left alone.

```text
.vercel/output/
├── config.json                     {"version":3,"routes":[filesystem, /(.*) → /index],"crons":[…]}
├── static/                         everything in public/ (except Vite's dev-only `hot` file)
└── functions/index.func/
    ├── .vc-config.json             {"runtime":"executable","handler":"bootstrap",…}
    ├── bootstrap                   your binary, mode 0755
    └── public/build/manifest.json  Vite manifest(s), so server code can resolve hashed assets
```

`.vc-config.json` matches what Vercel's own Rust builder (`@vercel/rust`) emits
for `vercel_runtime` 2.x:

```json
{
  "runtime": "executable",
  "handler": "bootstrap",
  "architecture": "x86_64",
  "runtimeLanguage": "rust",
  "supportsResponseStreaming": true,
  "supportsWrapper": false
}
```

`vercel_runtime` 2.x talks to Vercel's function bridge over IPC. That is the
`executable` runtime, not the Lambda Runtime API used by `provided.al2023`, so
the CLI emits `executable`. `architecture` is `arm64` for `aarch64-*` targets.

### `init`

```text
cargo laravel-vercel init [--force] [--manifest-path <PATH>]
```

Writes `src/bin/vercel.rs` (it will not overwrite an existing file unless you
pass `--force`), then prints the dependencies your manifest is missing and the
Vercel build settings.

### Configuration

Settings come from `[package.metadata.vercel]` in `Cargo.toml` and/or a
`vercel-rust.toml` next to it. Both use the same schema, and a key set in
`vercel-rust.toml` overrides the same key from `Cargo.toml`:

```toml
# vercel-rust.toml
[[crons]]
path = "/cron/cleanup"      # must start with "/"
schedule = "0 3 * * *"      # 5-field cron expression, UTC

[function]
max-duration = 30           # seconds  → maxDuration
memory = 1024               # MB       → memory
regions = ["iad1"]          #          → regions
include = ["resources/views", "config/app.toml"]   # bundled into the function
```

Use `include` for files your app reads at runtime, such as templates,
translations or config. The function only contains `bootstrap` and these files.
Files in `public/` are served by the CDN and are **not** visible to your code,
except the Vite manifest, which is bundled automatically. Unknown keys are
rejected, which catches typos.

## Caveats for Laravel-style apps on serverless

- **Databases need pooling.** Each function instance holds its own connections,
  and instances scale out under load. Use a pooled endpoint (Neon's pooler,
  Supabase Supavisor or PgBouncer, PlanetScale, RDS Proxy), keep per-instance
  pools small (`max_connections` around 1–5), and create the pool once, for
  example in a `std::sync::OnceLock` or `tokio::sync::OnceCell`, so warm
  instances reuse it.
- **The filesystem is read-only and ephemeral.** Only `/tmp` is writable, and it
  does not persist or get shared between instances. Put uploads in object
  storage (Vercel Blob, S3), sessions and cache in Redis or the database, and
  logs on stdout or `AppState::log_context`. Do not write to `storage/` at
  runtime.
- **There are no long-running queue workers.** Each function handles requests
  and then stops. Use Vercel Cron Jobs for scheduled work (see above), a hosted
  queue that delivers over HTTP (Vercel Queues, QStash, SQS → HTTP), or a
  separate worker host. Use `AppState::wait_until` for short work after the
  response, such as flushing analytics. It is still limited by `maxDuration`.
- **Limits apply.** Request and response bodies are capped at 4.5 MB, and
  execution time at `maxDuration`.
- **Static files win.** The `filesystem` route comes first, so a file at
  `public/about` shadows a Rust route `/about`, and `public/index.html` replaces
  your `/` route.
- **Cron requests use `GET`.** Register cron routes with `get(...)`, and set
  `CRON_SECRET` in the project's environment variables.

## Development

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
```

To try the example locally:

```sh
cargo run -p basic-app --bin vercel                       # http://127.0.0.1:3000
cd examples/basic-app && cargo run -p cargo-laravel-vercel -- laravel-vercel build
```

The minimum supported Rust version is 1.88. CI also packages the example app on
Linux and smoke-tests the generated `bootstrap`.

## License

[MIT](LICENSE)
