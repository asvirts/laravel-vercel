//! The [`VercelContext`] extractor for Vercel's request headers.
//!
//! Vercel adds geolocation, request-id and forwarding headers to every request
//! it routes to a function. See
//! <https://vercel.com/docs/headers/request-headers> for the full list.

use std::convert::Infallible;
use std::net::{IpAddr, SocketAddr};

use axum::extract::FromRequestParts;
use axum::http::HeaderMap;
use axum::http::header::HOST;
use axum::http::request::Parts;
use percent_encoding::percent_decode_str;

/// Names of the request headers that [`VercelContext`] reads.
pub mod headers {
    /// Unique identifier of the request, prefixed with the regions that
    /// handled it, e.g. `cle1::iad1::abcde-1700000000000-0123456789ab`.
    pub const VERCEL_ID: &str = "x-vercel-id";
    /// ISO 3166-1 alpha-2 country code of the client.
    pub const IP_COUNTRY: &str = "x-vercel-ip-country";
    /// ISO 3166-2 region code of the client.
    pub const IP_COUNTRY_REGION: &str = "x-vercel-ip-country-region";
    /// City of the client, percent-encoded.
    pub const IP_CITY: &str = "x-vercel-ip-city";
    /// Two-letter continent code of the client.
    pub const IP_CONTINENT: &str = "x-vercel-ip-continent";
    /// Postal code of the client.
    pub const IP_POSTAL_CODE: &str = "x-vercel-ip-postal-code";
    /// Latitude of the client.
    pub const IP_LATITUDE: &str = "x-vercel-ip-latitude";
    /// Longitude of the client.
    pub const IP_LONGITUDE: &str = "x-vercel-ip-longitude";
    /// IANA time zone of the client.
    pub const IP_TIMEZONE: &str = "x-vercel-ip-timezone";
    /// The deployment URL that served the request.
    pub const DEPLOYMENT_URL: &str = "x-vercel-deployment-url";
    /// Client IP as seen by Vercel's edge.
    pub const REAL_IP: &str = "x-real-ip";
    /// Forwarded-for chain as recorded by Vercel.
    pub const VERCEL_FORWARDED_FOR: &str = "x-vercel-forwarded-for";
    /// Standard forwarded-for chain.
    pub const FORWARDED_FOR: &str = "x-forwarded-for";
    /// Host the client requested.
    pub const FORWARDED_HOST: &str = "x-forwarded-host";
    /// Protocol the client used (`https`).
    pub const FORWARDED_PROTO: &str = "x-forwarded-proto";
}

/// Information Vercel attaches to a request, parsed from its headers.
///
/// Every field is optional: headers are absent when running locally, and
/// geolocation is not available for every client. Extraction never fails.
///
/// ```
/// use laravel_vercel::VercelContext;
///
/// async fn whereami(ctx: VercelContext) -> String {
///     format!(
///         "Hello from {} ({})",
///         ctx.city.as_deref().unwrap_or("somewhere"),
///         ctx.country.as_deref().unwrap_or("??"),
///     )
/// }
/// # let _ = axum::Router::<()>::new().route("/", axum::routing::get(whereami));
/// ```
///
/// With the `serde` feature enabled the context implements
/// `serde::Serialize`.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[non_exhaustive]
pub struct VercelContext {
    /// `x-vercel-id`: the request id, including the regions that handled it.
    pub request_id: Option<String>,
    /// The client's IP address, from `x-real-ip`, then the first entry of
    /// `x-vercel-forwarded-for`, then the first entry of `x-forwarded-for`.
    pub client_ip: Option<IpAddr>,
    /// Every entry of `x-forwarded-for`, client first.
    pub forwarded_for: Vec<String>,
    /// `x-vercel-ip-country`, e.g. `US`.
    pub country: Option<String>,
    /// `x-vercel-ip-country-region`, e.g. `CA`.
    pub country_region: Option<String>,
    /// `x-vercel-ip-city`, percent-decoded, e.g. `San Francisco`.
    pub city: Option<String>,
    /// `x-vercel-ip-continent`, e.g. `NA`.
    pub continent: Option<String>,
    /// `x-vercel-ip-postal-code`.
    pub postal_code: Option<String>,
    /// `x-vercel-ip-latitude`.
    pub latitude: Option<f64>,
    /// `x-vercel-ip-longitude`.
    pub longitude: Option<f64>,
    /// `x-vercel-ip-timezone`, e.g. `America/Los_Angeles`.
    pub timezone: Option<String>,
    /// `x-forwarded-host`, falling back to `Host`.
    pub host: Option<String>,
    /// `x-forwarded-proto`, e.g. `https`.
    pub proto: Option<String>,
    /// `x-vercel-deployment-url`.
    pub deployment_url: Option<String>,
}

impl VercelContext {
    /// Parse the context from a header map.
    pub fn from_headers(map: &HeaderMap) -> Self {
        let forwarded_for = list(map, headers::FORWARDED_FOR);
        let client_ip = text(map, headers::REAL_IP)
            .and_then(|value| parse_ip(&value))
            .or_else(|| {
                list(map, headers::VERCEL_FORWARDED_FOR)
                    .first()
                    .and_then(|value| parse_ip(value))
            })
            .or_else(|| forwarded_for.first().and_then(|value| parse_ip(value)));

        Self {
            request_id: text(map, headers::VERCEL_ID),
            client_ip,
            forwarded_for,
            country: text(map, headers::IP_COUNTRY),
            country_region: text(map, headers::IP_COUNTRY_REGION),
            city: text(map, headers::IP_CITY).map(|city| {
                percent_decode_str(&city)
                    .decode_utf8()
                    .map(|decoded| decoded.into_owned())
                    .unwrap_or(city)
            }),
            continent: text(map, headers::IP_CONTINENT),
            postal_code: text(map, headers::IP_POSTAL_CODE),
            latitude: text(map, headers::IP_LATITUDE).and_then(|v| v.parse().ok()),
            longitude: text(map, headers::IP_LONGITUDE).and_then(|v| v.parse().ok()),
            timezone: text(map, headers::IP_TIMEZONE),
            host: text(map, headers::FORWARDED_HOST).or_else(|| text(map, HOST.as_str())),
            proto: text(map, headers::FORWARDED_PROTO),
            deployment_url: text(map, headers::DEPLOYMENT_URL),
        }
    }

    /// Whether the request came through Vercel's network (an `x-vercel-id`
    /// header is present). `false` when running locally.
    pub fn is_vercel(&self) -> bool {
        self.request_id.is_some()
    }

    /// The regions listed in `x-vercel-id`, edge region first and the
    /// function's region last, e.g. `["cle1", "iad1"]`.
    pub fn regions(&self) -> Vec<&str> {
        let Some(id) = self.request_id.as_deref() else {
            return Vec::new();
        };
        let mut segments: Vec<&str> = id.split("::").collect();
        segments.pop(); // the last segment is the unique request id
        segments
    }
}

impl<S> FromRequestParts<S> for VercelContext
where
    S: Send + Sync,
{
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        Ok(Self::from_headers(&parts.headers))
    }
}

/// A trimmed, non-empty UTF-8 header value.
fn text(map: &HeaderMap, name: &str) -> Option<String> {
    let value = map.get(name)?.to_str().ok()?.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

/// A comma-separated header split into trimmed, non-empty entries.
fn list(map: &HeaderMap, name: &str) -> Vec<String> {
    map.get_all(name)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Parse an IP address, tolerating an attached port (`1.2.3.4:80`,
/// `[::1]:80`).
fn parse_ip(value: &str) -> Option<IpAddr> {
    value
        .parse::<IpAddr>()
        .ok()
        .or_else(|| value.parse::<SocketAddr>().ok().map(|addr| addr.ip()))
}
