//! The interface: what `npm run build` made in `web/dist`. It's inside the
//! program, except in debug builds, which read it from disk each time.

use std::sync::Arc;

use axum::Router;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header};
use axum::middleware::map_response;
use axum::response::{IntoResponse, Response};
use rust_embed::RustEmbed;
use tower_http::compression::CompressionLayer;

use crate::App;
use crate::error::ApiError;
use crate::types::ErrorCode;

#[derive(RustEmbed)]
#[folder = "../../web/dist"]
// So that Rust builds and is tested without Node.
#[allow_missing = true]
struct Files;

/// Nothing inline and nothing from elsewhere, so text that ends up in a page
/// by mistake can't run.
const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; font-src 'self'; \
     img-src 'self'; connect-src 'self'; form-action 'self'; base-uri 'none'; \
     frame-ancestors 'none'";

/// Answers whatever no other route does.
pub(crate) fn web() -> Router<Arc<App>> {
    Router::new()
        .fallback(file)
        .layer(CompressionLayer::new())
        .layer(map_response(async |mut response: Response| {
            let headers = response.headers_mut();
            for (name, value) in [
                (header::CONTENT_SECURITY_POLICY, POLICY),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                (header::REFERRER_POLICY, "same-origin"),
            ] {
                headers.insert(name, HeaderValue::from_static(value));
            }
            response
        }))
}

async fn file(method: Method, uri: Uri, headers: HeaderMap) -> Response {
    let path = uri.path().trim_start_matches('/');
    // Files with a hash in their name. A new version has other ones.
    let hashed = path.starts_with("assets/");
    let reads = [Method::GET, Method::HEAD].contains(&method);
    if !reads || path == "api" || path.starts_with("api/") {
        return nothing();
    }
    let (path, file) = match Files::get(path) {
        Some(file) => (path, file),
        None if hashed => return nothing(),
        // An address inside the app, which knows itself what to show there.
        None => match Files::get("index.html") {
            Some(file) => ("index.html", file),
            None => {
                let why = "This sooth was built without its interface. \
                     Run `npm ci && npm run build` in web/ first.";
                return (StatusCode::NOT_FOUND, why).into_response();
            }
        },
    };

    let hash = file.metadata.sha256_hash();
    let hex: String = hash.iter().map(|b| format!("{b:02x}")).collect();
    // Weak, because it's the same for the compressed file.
    let tag = format!("W/\"{hex}\"");
    let caching = if hashed {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    let about = [
        (header::ETAG, tag.clone()),
        (header::CACHE_CONTROL, caching.to_string()),
        (header::CONTENT_TYPE, content_type(path).to_string()),
    ];
    let known = headers.get(header::IF_NONE_MATCH);
    if known.is_some_and(|known| known.as_bytes() == tag.as_bytes()) {
        return (StatusCode::NOT_MODIFIED, about).into_response();
    }
    (about, file.data).into_response()
}

fn nothing() -> Response {
    ApiError::new(ErrorCode::NotFound, "there is nothing at this address").into_response()
}

fn content_type(path: &str) -> &'static str {
    match path.rsplit_once('.').map(|(_, end)| end) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("woff2") => "font/woff2",
        _ => "application/octet-stream",
    }
}
