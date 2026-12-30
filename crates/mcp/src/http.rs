//! The server on `http://127.0.0.1:<port>/mcp`, for programs of this user only.

use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::Arc;

use axum::Router;
use axum::extract::Request;
use axum::http::{StatusCode, header};
use axum::middleware::{Next, from_fn};
use axum::response::{IntoResponse, Response};
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};

use crate::Server;

pub const PATH: &str = "/mcp";

/// Serves [`PATH`]. Every request needs `Authorization: Bearer <token>`.
///
/// Names other than this computer in `Host` are refused, and so is every
/// `Origin`: no web page has business here.
pub fn router(server: Server, token: &str) -> Router {
    let config = StreamableHttpServerConfig::default().enforce_origin_validation();
    let service: StreamableHttpService<Server, LocalSessionManager> =
        StreamableHttpService::new(move || Ok(server.clone()), Default::default(), config);
    let expected: Arc<str> = format!("Bearer {token}").into();
    Router::new().route_service(PATH, service).layer(from_fn(move |request: Request, next: Next| {
        let expected = expected.clone();
        async move { authorize(&expected, request, next).await }
    }))
}

async fn authorize(expected: &str, request: Request, next: Next) -> Response {
    let given = request.headers().get(header::AUTHORIZATION).map(|v| v.as_bytes()).unwrap_or_default();
    if same(given, expected.as_bytes()) { next.run(request).await } else { StatusCode::UNAUTHORIZED.into_response() }
}

/// Takes equally long wherever the first difference is.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |diff, (x, y)| diff | (x ^ y)) == 0
}

/// The access token stored at `path`, made up on the first call. Only the user
/// can read the file.
pub fn token(path: &Path) -> io::Result<String> {
    let mut options = OpenOptions::new();
    options.read(true).append(true).create(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    let mut token = String::new();
    file.read_to_string(&mut token)?;
    let token = token.trim();
    if token.is_empty() {
        let mut bytes = [0; 32];
        getrandom::fill(&mut bytes).map_err(io::Error::other)?;
        let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        file.write_all(token.as_bytes())?;
        return Ok(token);
    }
    if token.len() < 32 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "the access token is too short"));
    }
    Ok(token.to_owned())
}
