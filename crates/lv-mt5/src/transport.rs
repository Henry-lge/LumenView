//! Getting packets to a server and back.
//!
//! The client only sees a [`Link`]. The usual one is a WebSocket over TLS; tests
//! and simulators can put their own [`Dial`] in its place.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use rustls::pki_types::ServerName;
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;

use crate::certificate::{CertificateDecision, CertificateFacts, Roots, recording_config};
use crate::error::{Error, Result};

/// Largest message that is accepted. Symbol lists and candles are large.
const LARGEST_MESSAGE: usize = 64 * 1024 * 1024;

/// Port if an address does not name one.
const DEFAULT_PORT: u16 = 443;

/// Host and port of a server.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Address {
    host: String,
    port: u16,
}

impl Address {
    /// Reads `host`, `host:port`, `[ipv6]` or `[ipv6]:port`.
    pub fn parse(text: &str) -> Result<Self> {
        let bad = || Error::InvalidInput("the address has to be host or host:port".into());
        let text = text.trim();
        let (host, port) = if let Some(rest) = text.strip_prefix('[') {
            let (host, port) = rest.split_once(']').ok_or_else(bad)?;
            host.parse::<std::net::Ipv6Addr>().map_err(|_| bad())?;
            let port = match port {
                "" => None,
                _ => Some(port.strip_prefix(':').ok_or_else(bad)?),
            };
            (host, port)
        } else if text.parse::<std::net::Ipv6Addr>().is_ok() {
            (text, None)
        } else {
            match text.split_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (text, None),
            }
        };
        let port = match port {
            Some(port) if port.bytes().all(|b| b.is_ascii_digit()) => port
                .parse()
                .ok()
                .filter(|port| *port != 0)
                .ok_or_else(bad)?,
            Some(_) => return Err(bad()),
            None => DEFAULT_PORT,
        };
        // Also rules out everything that could change the meaning of a URL.
        ServerName::try_from(host).map_err(|_| bad())?;
        Ok(Self {
            host: host.to_string(),
            port,
        })
    }

    /// Host name or IP address, without brackets.
    pub fn host(&self) -> &str {
        &self.host
    }

    /// Port.
    pub fn port(&self) -> u16 {
        self.port
    }
}

impl std::fmt::Display for Address {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.host.contains(':') {
            write!(f, "[{}]:{}", self.host, self.port)
        } else {
            write!(f, "{}:{}", self.host, self.port)
        }
    }
}

/// Two queues of whole packets. When one side drops its half, the link is gone.
pub struct Link {
    /// Packets to the server.
    pub outgoing: mpsc::UnboundedSender<Vec<u8>>,
    /// Packets from the server.
    pub incoming: mpsc::Receiver<Vec<u8>>,
}

/// A future that can be kept in a trait object.
pub type Dialing<'a> = Pin<Box<dyn Future<Output = Result<Link>> + Send + 'a>>;

/// Opens links.
pub trait Dial: Send + Sync {
    /// Connects to `address`.
    ///
    /// [`Error::ConnectionFailed`] lets the client try the next address; every
    /// other error ends the attempt.
    fn dial<'a>(&'a self, address: &'a Address) -> Dialing<'a>;
}

/// The usual way: WebSocket over TLS.
pub(crate) struct WebSocketDialer {
    pub(crate) decide: CertificateDecision,
    pub(crate) roots: Roots,
}

fn failed(error: impl std::fmt::Display) -> Error {
    Error::ConnectionFailed(error.to_string())
}

/// Connects up to the end of the TLS handshake. Nothing has been sent then.
async fn secure(
    address: &Address,
    roots: &Roots,
) -> Result<(TlsStream<TcpStream>, CertificateFacts, Duration)> {
    let (config, facts) = recording_config(&address.to_string(), roots)?;
    let name = ServerName::try_from(address.host.clone()).map_err(failed)?;
    let start = Instant::now();
    let tcp = TcpStream::connect((address.host.as_str(), address.port))
        .await
        .map_err(failed)?;
    let connect_time = start.elapsed();
    // Orders are small and must not wait for more data.
    tcp.set_nodelay(true).map_err(failed)?;
    let stream = TlsConnector::from(Arc::new(config))
        .connect(name, tcp)
        .await
        .map_err(failed)?;
    let facts = facts.lock().unwrap().take();
    let facts = facts.ok_or_else(|| failed("the server showed no certificate"))?;
    Ok((stream, facts, connect_time))
}

impl Dial for WebSocketDialer {
    fn dial<'a>(&'a self, address: &'a Address) -> Dialing<'a> {
        Box::pin(async move {
            let (stream, facts, _) = secure(address, &self.roots).await?;
            if !(self.decide)(&facts) {
                return Err(Error::CertificateRefused(Box::new(facts)));
            }
            let mut request = format!("wss://{address}/terminal")
                .into_client_request()
                .map_err(failed)?;
            let origin = HeaderValue::from_str(&format!("https://{address}")).map_err(failed)?;
            request.headers_mut().insert("Origin", origin);
            let config = WebSocketConfig::default()
                .max_message_size(Some(LARGEST_MESSAGE))
                .max_frame_size(Some(LARGEST_MESSAGE));
            let (socket, _) =
                tokio_tungstenite::client_async_with_config(request, stream, Some(config))
                    .await
                    .map_err(failed)?;

            let (mut sink, mut source) = socket.split();
            let (outgoing, mut to_send) = mpsc::unbounded_channel::<Vec<u8>>();
            let (received, incoming) = mpsc::channel(256);
            let reader = tokio::spawn(async move {
                while let Some(Ok(message)) = source.next().await {
                    match message {
                        Message::Binary(packet) => {
                            if received.send(packet.to_vec()).await.is_err() {
                                break;
                            }
                        }
                        Message::Close(_) => break,
                        _ => {}
                    }
                }
            });
            tokio::spawn(async move {
                while let Some(packet) = to_send.recv().await {
                    if sink.send(Message::binary(packet)).await.is_err() {
                        break;
                    }
                }
                let _ = tokio::time::timeout(Duration::from_secs(1), sink.close()).await;
                // Ends the other half too, so that the client sees one dead link.
                reader.abort();
            });
            Ok(Link { outgoing, incoming })
        })
    }
}

/// Result of [`check_address`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddressCheck {
    /// Time to open the TCP connection.
    pub connect_time: Duration,
    /// Facts about the certificate.
    pub certificate: CertificateFacts,
}

/// Looks at an address without logging in. Nothing is sent after the handshake.
pub async fn check_address(
    address: &Address,
    roots: &Roots,
    limit: Duration,
) -> Result<AddressCheck> {
    let (_, certificate, connect_time) = tokio::time::timeout(limit, secure(address, roots))
        .await
        .map_err(|_| failed("the address did not answer in time"))??;
    Ok(AddressCheck {
        connect_time,
        certificate,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        for (text, want) in [
            ("example.com", "example.com:443"),
            ("192.0.2.1:1950", "192.0.2.1:1950"),
            ("[2001:db8::1]:444", "[2001:db8::1]:444"),
            ("2001:db8::1", "[2001:db8::1]:443"),
        ] {
            assert_eq!(Address::parse(text).unwrap().to_string(), want);
        }
        for bad in [
            "",
            "a:b",
            "host:0",
            "host:70000",
            "a/b:443",
            "a@b",
            "[x]:1",
            "host:",
            ":443",
        ] {
            assert!(Address::parse(bad).is_err(), "{bad}");
        }
    }
}
