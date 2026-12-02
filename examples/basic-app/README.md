# basic-app

A small Laravel Rust style app deployed to Vercel with `laravel-vercel`.

| Route | What it shows |
| --- | --- |
| `/` | An HTML page that loads `/css/app.css` and `/favicon.svg` from `public/` |
| `/api/hello` | The request's `VercelContext` (geolocation, request id, regions) as JSON |
| `/api/users/{id}` | Path parameters, which also work when Vercel rewrites to `/index` |
| `/cron/cleanup` | A scheduled task (`0 3 * * *`, set in `Cargo.toml`) protected by `CRON_SECRET` |

```sh
# Run locally on http://127.0.0.1:3000
CRON_SECRET=dev cargo run --bin vercel
curl -H 'Authorization: Bearer dev' localhost:3000/cron/cleanup

# Package for Vercel (on macOS/Windows add --zigbuild)
cargo run -p cargo-laravel-vercel -- laravel-vercel build
vercel deploy --prebuilt
```

To deploy from Git, set the Vercel project's **Root Directory** to
`examples/basic-app`. The included `vercel.json` installs Rust and builds the
CLI from this repository.
