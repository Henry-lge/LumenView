//! TLS, certificates, WebSocket and the directory over real local sockets.

mod support;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use lv_mt5::transport::Dial;
use lv_mt5::{
    Access, Address, CertificateFacts, Directory, DirectoryIdentity, Error, Key, Place, Roots,
    Terminal, Zeroizing, check_address,
};
use rcgen::{BasicConstraints, CertificateParams, CertifiedIssuer, IsCa, KeyPair};
use rustls::ServerConfig;
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use support::{ACCOUNT, Broker, PASSWORD, SERVER, connection_key};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};

type Authority = CertifiedIssuer<'static, KeyPair>;

fn authority() -> Authority {
    let mut params = CertificateParams::new(vec![]).unwrap();
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    CertifiedIssuer::self_signed(params, KeyPair::generate().unwrap()).unwrap()
}

fn roots(authority: &Authority) -> Roots {
    Roots::Only(vec![authority.der().to_vec()])
}

fn provider() -> rustls::crypto::CryptoProvider {
    #[allow(deprecated)]
    rustls::crypto::ring::default_provider()
}

#[derive(Debug)]
struct Always(Arc<CertifiedKey>);

impl ResolvesServerCert for Always {
    fn resolve(&self, _: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        Some(self.0.clone())
    }
}

/// A server for `name`. With `forged`, it does not have the key of its certificate.
fn acceptor(
    authority: &Authority,
    name: &str,
    forged: bool,
    version: &'static rustls::SupportedProtocolVersion,
) -> TlsAcceptor {
    let own = KeyPair::generate().unwrap();
    let params = CertificateParams::new(vec![name.to_string()]).unwrap();
    let certificate = params.signed_by(&own, authority).unwrap();
    let used = if forged {
        KeyPair::generate().unwrap()
    } else {
        own
    };
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(used.serialize_der()));
    let key = provider().key_provider.load_private_key(key).unwrap();
    let certified = CertifiedKey::new(vec![certificate.der().clone()], key);
    let config = ServerConfig::builder_with_provider(Arc::new(provider()))
        .with_protocol_versions(&[version])
        .unwrap()
        .with_no_client_auth()
        .with_cert_resolver(Arc::new(Always(Arc::new(certified))));
    TlsAcceptor::from(Arc::new(config))
}

/// Puts the trading server of the other tests behind TLS and a WebSocket.
/// Returns its port and what each connection brought.
async fn trading_server(broker: Broker, tls: TlsAcceptor) -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    tokio::spawn(async move {
        while let Ok((tcp, _)) = listener.accept().await {
            let (tls, broker, log) = (tls.clone(), broker.clone(), log.clone());
            tokio::spawn(async move {
                let Ok(stream) = tls.accept(tcp).await else {
                    return;
                };
                let note = log.clone();
                #[allow(clippy::result_large_err)]
                let look = move |request: &Request, response: Response| {
                    let origin = request.headers()["Origin"].to_str().unwrap().to_string();
                    note.lock()
                        .unwrap()
                        .push(format!("{} {origin}", request.uri().path()));
                    Ok(response)
                };
                let Ok(socket) = tokio_tungstenite::accept_hdr_async(stream, look).await else {
                    log.lock().unwrap().push("nothing sent".into());
                    return;
                };
                let (mut sink, mut source) = socket.split();
                let address = Address::parse("192.0.2.1").unwrap();
                let mut link = broker.dial(&address).await.unwrap();
                // Neither of these may disturb the client.
                sink.send(Message::text("hello")).await.unwrap();
                sink.send(Message::Ping(vec![1].into())).await.unwrap();
                loop {
                    tokio::select! {
                        packet = link.incoming.recv() => {
                            let Some(packet) = packet else { break };
                            if sink.send(Message::binary(packet)).await.is_err() { break }
                        }
                        message = source.next() => match message {
                            Some(Ok(Message::Binary(packet))) => {
                                let _ = link.outgoing.send(packet.to_vec());
                            }
                            Some(Ok(Message::Pong(_))) => {}
                            _ => break,
                        },
                    }
                }
            });
        }
    });
    (port, seen)
}

type Seen = Arc<Mutex<Vec<CertificateFacts>>>;

fn network_access(place: Place, roots: Roots, accept: bool) -> (Access, Seen) {
    let seen = Seen::default();
    let log = seen.clone();
    let decide = Arc::new(move |facts: &CertificateFacts| {
        log.lock().unwrap().push(facts.clone());
        accept
    });
    let password = Zeroizing::new(PASSWORD.to_string());
    let mut access = Access::new(SERVER, ACCOUNT, password, place, decide);
    access.connection_key = connection_key();
    access.roots = roots;
    (access, seen)
}

fn local(port: u16) -> Address {
    Address::parse(&format!("127.0.0.1:{port}")).unwrap()
}

#[tokio::test]
async fn logs_in_over_the_network() {
    for version in [&rustls::version::TLS12, &rustls::version::TLS13] {
        let ca = authority();
        let broker = Broker::new();
        // Large enough to need many frames of the usual size.
        broker.state().symbols = (1..40_000)
            .map(|n| support::symbol(&format!("SYMBOL{}", n * 7919 % 1_000_003), n))
            .collect();
        let (port, seen) =
            trading_server(broker.clone(), acceptor(&ca, "127.0.0.1", false, version)).await;
        let (access, facts) = network_access(Place::Fixed(local(port)), roots(&ca), true);
        let terminal = Terminal::open(access, Arc::new(|_| {})).await.unwrap();
        assert_eq!(terminal.instruments().len(), 39_999);
        assert!(terminal.holdings().await.is_ok());
        assert_eq!(
            seen.lock().unwrap()[..],
            [format!("/terminal https://127.0.0.1:{port}")]
        );
        let facts = facts.lock().unwrap();
        assert!(facts[0].trusted && facts[0].other_names.is_empty());
        assert_eq!(facts[0].address, format!("127.0.0.1:{port}"));
    }
}

#[tokio::test]
async fn refused_certificate_gets_no_login() {
    let ca = authority();
    let broker = Broker::new();
    let tls = acceptor(&ca, "trade.example", false, &rustls::version::TLS13);
    let (port, seen) = trading_server(broker.clone(), tls).await;
    let (access, _) = network_access(Place::Fixed(local(port)), roots(&ca), false);
    let error = Terminal::open(access, Arc::new(|_| {}))
        .await
        .err()
        .unwrap();
    let Error::CertificateRefused(facts) = error else {
        panic!("{error:?}")
    };
    assert!(!facts.trusted);
    assert_eq!(facts.other_names, ["trade.example"]);
    assert_eq!(facts.fingerprint.len(), 64);
    assert!(facts.valid_until.ends_with('Z'));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(seen.lock().unwrap()[..], ["nothing sent"]);
    assert_eq!(broker.state().log.len(), 0);

    let check = check_address(&local(port), &roots(&ca), Duration::from_secs(5))
        .await
        .unwrap();
    assert_eq!(check.certificate, *facts);
    // An authority that is not trusted confirms no name at all.
    let check = check_address(&local(port), &Roots::Public, Duration::from_secs(5))
        .await
        .unwrap();
    assert!(!check.certificate.trusted && check.certificate.other_names.is_empty());
}

#[tokio::test]
async fn certificate_of_somebody_else_is_noticed() {
    for version in [&rustls::version::TLS12, &rustls::version::TLS13] {
        let ca = authority();
        let tls = acceptor(&ca, "127.0.0.1", true, version);
        let (port, _) = trading_server(Broker::new(), tls).await;
        let result = check_address(&local(port), &roots(&ca), Duration::from_secs(5)).await;
        assert!(
            matches!(result, Err(Error::ConnectionFailed(_))),
            "{result:?}"
        );
    }
}

/// Answers every request with the next body; returns address and requests.
async fn directory_server(
    ca: &Authority,
    bodies: Vec<(&'static str, String)>,
) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let tls = acceptor(ca, "127.0.0.1", false, &rustls::version::TLS13);
    let requests = Arc::new(Mutex::new(Vec::new()));
    let log = requests.clone();
    tokio::spawn(async move {
        for (status, body) in bodies {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut stream = tls.accept(tcp).await.unwrap();
            let mut request = Vec::new();
            while !String::from_utf8_lossy(&request).contains("&ver=2") {
                if stream.read_buf(&mut request).await.unwrap() == 0 {
                    break;
                }
            }
            log.lock()
                .unwrap()
                .push(String::from_utf8(request).unwrap());
            let head = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            stream.write_all((head + &body).as_bytes()).await.unwrap();
            let _ = stream.shutdown().await;
        }
    });
    (format!("https://127.0.0.1:{port}/network"), requests)
}

fn identity() -> DirectoryIdentity {
    let key = Key::new(std::array::from_fn(|at| at as u8));
    DirectoryIdentity {
        key,
        user_agent: "Invented/1.0".into(),
    }
}

fn listing(addresses: &[String]) -> String {
    let addresses = serde_json::to_string(addresses).unwrap();
    format!(
        r#"{{"result":[{{"company":"Example","results":[{{"name":"{SERVER}","access":{addresses},"is_demo":1}}]}}]}}"#
    )
}

#[tokio::test]
async fn directory_request_and_memory() {
    let ca = authority();
    let answers = vec![
        ("200 OK", listing(&["192.0.2.1:443".into()])),
        ("200 OK", r#"{"result":[]}"#.to_string()),
        ("200 OK", "<html>".to_string()),
        ("500 Oops", String::new()),
    ];
    let (url, requests) = directory_server(&ca, answers).await;
    let directory = Directory::with_endpoint(identity(), &url, &roots(&ca)).unwrap();
    let found = directory.find("example-demo").await.unwrap();
    assert_eq!((found.name.as_str(), found.demo), (SERVER, Some(true)));
    // Remembered, also without regard to case.
    assert_eq!(
        directory.search("EXAMPLE-DEMO").await.unwrap()[0].name,
        "Example"
    );
    {
        let requests = requests.lock().unwrap();
        assert_eq!(requests.len(), 1);
        let request = requests[0].to_lowercase();
        assert!(request.starts_with("post /network http/1.1"));
        assert!(request.contains("user-agent: invented/1.0\r\n"));
        assert!(request.contains("content-type: application/x-www-form-urlencoded\r\n"));
        assert!(request.contains("cookie: _fz_uniq="));
        let (_, body) = request.split_once("\r\n\r\n").unwrap();
        assert!(body.starts_with("company=example-demo&code=mt5&signature="));
    }
    assert_eq!(directory.find("Other").await, Err(Error::ServerNotListed));
    // Neither failure is remembered or taken for "not found".
    for _ in 0..2 {
        assert!(matches!(
            directory.find("Other").await,
            Err(Error::DirectoryUnavailable(_))
        ));
    }
    assert_eq!(requests.lock().unwrap().len(), 4);
}

#[tokio::test]
async fn connects_by_name_and_skips_dead_addresses() {
    let ca = authority();
    let broker = Broker::new();
    let tls = acceptor(&ca, "trade.example", false, &rustls::version::TLS13);
    let (port, _) = trading_server(broker.clone(), tls).await;
    // Bound and closed again, so nobody listens there.
    let dead = {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        listener.local_addr().unwrap().to_string()
    };
    let answers = vec![
        ("200 OK", listing(std::slice::from_ref(&dead))),
        // Asked again because the remembered address is dead.
        ("200 OK", listing(&[dead, format!("127.0.0.1:{port}")])),
    ];
    let (url, requests) = directory_server(&ca, answers).await;
    let directory = Directory::with_endpoint(identity(), &url, &roots(&ca)).unwrap();
    directory.find(SERVER).await.unwrap();
    let place = Place::Directory(directory);
    let (mut access, _) = network_access(place, roots(&ca), true);
    // The name for the login is the one from the directory.
    access.server = "example-demo".into();
    let terminal = Terminal::open(access, Arc::new(|_| {})).await.unwrap();
    assert_eq!(terminal.server_name(), SERVER);
    assert_eq!(requests.lock().unwrap().len(), 2);
}
