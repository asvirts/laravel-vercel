//! Request URI normalization for requests routed through Vercel.
//!
//! `cargo laravel-vercel build` emits a catch-all route,
//! `{ "src": "/(.*)", "dest": "/index" }`, that sends every request that is
//! not a static file to the single `index` function. Depending on how the
//! request reached the function, the URI your router sees can differ from the
//! one the browser requested:
//!
//! * The path may be the rewrite destination (`/index`) instead of the
//!   original path. Vercel passes the route's capture groups in the
//!   `x-now-route-matches` header (form-encoded, e.g. `1=users%2F42`), which
//!   is used to restore `/users/42`.
//! * The request target may be in absolute form (`https://host/path`). It is
//!   rewritten to origin form (`/path?query`), and the authority is copied to
//!   the `Host` header when that header is missing.
//! * An empty path becomes `/`.
//!
//! The query string is always preserved. Requests that already carry their
//! original path pass through unchanged, so normalization is safe to apply
//! unconditionally.

use axum::http::header::HOST;
use axum::http::request::Parts;
use axum::http::uri::{PathAndQuery, Uri};
use axum::http::{HeaderMap, HeaderValue};
use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};

/// The path of the function that `cargo laravel-vercel build` emits.
pub const FUNCTION_PATH: &str = "/index";

/// Header in which Vercel forwards the capture groups of the matched route.
pub const ROUTE_MATCHES_HEADER: &str = "x-now-route-matches";

/// Characters that must be escaped when a decoded route capture is turned
/// back into a URI path. `%` is left alone so already-encoded sequences
/// survive, and `/` is kept as a segment separator.
const PATH_ESCAPE: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'`')
    .add(b'{')
    .add(b'}');

/// Normalize the URI (and, for absolute-form targets, the `Host` header) of a
/// request in place. See the [module documentation](self) for the rules.
pub fn normalize_parts(parts: &mut Parts) {
    if parts.headers.get(HOST).is_none()
        && let Some(authority) = parts.uri.authority()
        && let Ok(value) = HeaderValue::from_str(authority.as_str())
    {
        parts.headers.insert(HOST, value);
    }

    if let Some(uri) = normalize_uri(&parts.uri, &parts.headers) {
        parts.uri = uri;
    }
}

/// Compute the normalized form of `uri`, or `None` if it is already normal.
pub fn normalize_uri(uri: &Uri, headers: &HeaderMap) -> Option<Uri> {
    let path = match uri.path() {
        "" => "/",
        path => path,
    };

    let restored = if is_function_path(path) {
        original_path_from_route_matches(headers)
    } else {
        None
    };
    let path = restored.as_deref().unwrap_or(path);

    let path_and_query = match uri.query() {
        Some(query) => format!("{path}?{query}"),
        None => path.to_owned(),
    };

    let already_normal = uri.scheme().is_none()
        && uri.authority().is_none()
        && uri.path_and_query().map(PathAndQuery::as_str) == Some(path_and_query.as_str());
    if already_normal {
        return None;
    }

    Uri::builder().path_and_query(path_and_query).build().ok()
}

fn is_function_path(path: &str) -> bool {
    path.strip_suffix('/').unwrap_or(path) == FUNCTION_PATH
}

/// Rebuild the original request path from the first capture group in the
/// `x-now-route-matches` header.
fn original_path_from_route_matches(headers: &HeaderMap) -> Option<String> {
    let raw = headers.get(ROUTE_MATCHES_HEADER)?.to_str().ok()?;
    let (_, capture) = form_urlencoded::parse(raw.as_bytes()).find(|(key, _)| key == "1")?;
    let capture = capture.trim_start_matches('/');
    let encoded = utf8_percent_encode(capture, PATH_ESCAPE).to_string();
    Some(format!("/{encoded}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.insert(*name, HeaderValue::from_str(value).unwrap());
        }
        map
    }

    #[test]
    fn leaves_normal_requests_alone() {
        let uri: Uri = "/users/42?tab=posts".parse().unwrap();
        assert_eq!(normalize_uri(&uri, &HeaderMap::new()), None);
    }

    #[test]
    fn restores_path_from_route_matches() {
        let uri: Uri = "/index?page=2".parse().unwrap();
        let h = headers(&[(ROUTE_MATCHES_HEADER, "1=users%2F42")]);
        assert_eq!(normalize_uri(&uri, &h).unwrap(), "/users/42?page=2");
    }

    #[test]
    fn restores_root_from_empty_capture() {
        let uri: Uri = "/index".parse().unwrap();
        let h = headers(&[(ROUTE_MATCHES_HEADER, "1=")]);
        assert_eq!(normalize_uri(&uri, &h).unwrap(), "/");
    }

    #[test]
    fn escapes_characters_that_are_invalid_in_a_path() {
        let uri: Uri = "/index".parse().unwrap();
        let h = headers(&[(ROUTE_MATCHES_HEADER, "1=docs%2Fhello+world")]);
        assert_eq!(normalize_uri(&uri, &h).unwrap(), "/docs/hello%20world");
    }

    #[test]
    fn keeps_function_path_without_route_matches() {
        let uri: Uri = "/index".parse().unwrap();
        assert_eq!(normalize_uri(&uri, &HeaderMap::new()), None);
    }

    #[test]
    fn ignores_route_matches_on_other_paths() {
        let uri: Uri = "/about".parse().unwrap();
        let h = headers(&[(ROUTE_MATCHES_HEADER, "1=somewhere-else")]);
        assert_eq!(normalize_uri(&uri, &h), None);
    }

    #[test]
    fn converts_absolute_form_and_sets_host() {
        let request = axum::http::Request::builder()
            .uri("https://example.vercel.app/hello?x=1")
            .body(())
            .unwrap();
        let (mut parts, ()) = request.into_parts();
        normalize_parts(&mut parts);
        assert_eq!(parts.uri, "/hello?x=1");
        assert_eq!(parts.headers[HOST], "example.vercel.app");
    }

    #[test]
    fn does_not_override_existing_host() {
        let request = axum::http::Request::builder()
            .uri("https://internal.example/hello")
            .header(HOST, "public.example")
            .body(())
            .unwrap();
        let (mut parts, ()) = request.into_parts();
        normalize_parts(&mut parts);
        assert_eq!(parts.headers[HOST], "public.example");
    }
}
