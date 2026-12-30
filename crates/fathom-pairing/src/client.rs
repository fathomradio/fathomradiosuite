// SPDX-License-Identifier: GPL-2.0-or-later

//! The other end of a listener, for an app that joins one.
//!
//! The certificate is trusted by its fingerprint alone, which the operator
//! compared once. No authority vouches for it, so a name or an address in it
//! means nothing here.

use std::fmt;
use std::io::{self, ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{verify_tls13_signature, CryptoProvider};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{
    CertificateError, ClientConfig, ClientConnection, DigitallySignedStruct, SignatureScheme,
    StreamOwned,
};
use serde::de::DeserializeOwned;
use serde::Serialize;

use crate::http::{lock, time_for, Timed, PATIENCE};
use crate::identity::provider;
use crate::secret::fingerprint;

/// The other end may be writing to a slow disk before it answers.
const ANSWER: Duration = Duration::from_secs(30);
const MAX_HEAD: usize = 8 * 1024;
const MAX_ANSWER: usize = 32 * 1024 * 1024;

/// Why a request had no useful answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// No answer. The request may or may not have been carried out.
    Lost(String),
    /// Another certificate answered. Nothing was sent to it.
    Stranger,
    /// It answered and said no.
    Refused {
        /// Such as 403.
        status: u16,
        /// What to show.
        text: String,
    },
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Lost(text) | Self::Refused { text, .. } => f.write_str(text),
            Self::Stranger => f.write_str("another certificate answered at this address"),
        }
    }
}

impl std::error::Error for Failure {}

/// Trusts one fingerprint, or any while the operator has yet to compare it.
#[derive(Debug)]
struct Pin {
    fingerprint: Option<String>,
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for Pin {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        match &self.fingerprint {
            Some(known) if *known != fingerprint(end_entity) => {
                Err(CertificateError::ApplicationVerificationFailure.into())
            }
            _ => Ok(ServerCertVerified::assertion()),
        }
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        // Only TLS 1.3 is offered.
        Err(CertificateError::BadSignature.into())
    }

    /// Proves that the other end holds the certificate's key.
    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let algorithms = &self.provider.signature_verification_algorithms;
        verify_tls13_signature(message, cert, dss, algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

type Stream = StreamOwned<ClientConnection, Timed>;

fn connect(
    addr: SocketAddr,
    pin: Option<&str>,
    line: &Mutex<Option<TcpStream>>,
) -> Result<Stream, Failure> {
    let lost = |e: io::Error| Failure::Lost(format!("{addr} does not answer: {e}"));
    let provider = provider();
    let mut config = ClientConfig::builder_with_provider(Arc::clone(&provider))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| lost(io::Error::other(e)))?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Pin {
            fingerprint: pin.map(Into::into),
            provider,
        }))
        .with_no_client_auth();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    let name = ServerName::IpAddress(addr.ip().into());
    let mut conn =
        ClientConnection::new(Arc::new(config), name).map_err(|e| lost(io::Error::other(e)))?;
    let stream = TcpStream::connect_timeout(&addr, PATIENCE).map_err(lost)?;
    let _ = stream.set_nodelay(true);
    *lock(line) = stream.try_clone().ok();
    let mut sock = Timed {
        stream,
        until: Instant::now() + PATIENCE,
    };
    while conn.is_handshaking() {
        conn.complete_io(&mut sock).map_err(|e| {
            let refused = e.get_ref().and_then(|e| e.downcast_ref::<rustls::Error>());
            match refused {
                Some(rustls::Error::InvalidCertificate(
                    CertificateError::ApplicationVerificationFailure,
                )) => Failure::Stranger,
                _ => lost(e),
            }
        })?;
    }
    Ok(StreamOwned::new(conn, sock))
}

/// The fingerprint of whoever listens at `addr`, for the operator to compare
/// before anything is sent.
///
/// # Errors
///
/// Nothing there answers over TLS.
pub fn look(addr: SocketAddr) -> Result<String, Failure> {
    let stream = connect(addr, None, &Mutex::default())?;
    stream
        .conn
        .peer_certificates()
        .and_then(<[_]>::first)
        .map(|der| fingerprint(der))
        .ok_or_else(|| Failure::Lost(format!("{addr} showed no certificate")))
}

/// Ends a client's request from another thread.
#[derive(Clone, Debug, Default)]
pub struct HangUp(Arc<Mutex<Option<TcpStream>>>);

impl HangUp {
    /// Close the connection now. A request that is waiting fails.
    pub fn now(&self) {
        if let Some(stream) = lock(&self.0).take() {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
}

/// One listener, reached again whenever the connection is lost.
pub struct Client {
    addr: SocketAddr,
    pin: String,
    cookie: Option<String>,
    stream: Option<Stream>,
    line: HangUp,
}

impl Client {
    /// Talk to `addr`, but only while it shows the certificate with this
    /// fingerprint.
    #[must_use]
    pub fn new(addr: SocketAddr, fingerprint: &str) -> Self {
        Self {
            addr,
            pin: fingerprint.into(),
            cookie: None,
            stream: None,
            line: HangUp::default(),
        }
    }

    /// Send this key with every request, as the cookie `name`.
    pub fn set_key(&mut self, name: &str, key: &str) {
        self.cookie = Some(format!("Cookie: {name}={key}\r\n"));
    }

    /// Ends this client's requests from elsewhere.
    #[must_use]
    pub fn hang_up(&self) -> HangUp {
        self.line.clone()
    }

    /// Send `body` and read the answer, both as JSON.
    ///
    /// A kept connection may have been closed since, so a request on one is
    /// sent once more on a new one. Only send what may arrive twice.
    ///
    /// # Errors
    ///
    /// See [`Failure`].
    pub fn post<T: DeserializeOwned>(
        &mut self,
        path: &str,
        body: &impl Serialize,
    ) -> Result<T, Failure> {
        let lost = |e: &dyn fmt::Display| Failure::Lost(format!("the answer was lost: {e}"));
        let body = serde_json::to_vec(body).map_err(|e| lost(&e))?;
        let mut request = format!(
            "POST {path} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{}\r\n",
            self.addr,
            body.len(),
            self.cookie.as_deref().unwrap_or_default()
        )
        .into_bytes();
        request.extend_from_slice(&body);
        if let Some(stream) = self.stream.take() {
            if let Ok(answer) = self.talk(stream, &request) {
                return answered(answer);
            }
        }
        let stream = connect(self.addr, Some(&self.pin), &self.line.0)?;
        answered(self.talk(stream, &request).map_err(|e| lost(&e))?)
    }

    fn talk(&mut self, mut stream: Stream, request: &[u8]) -> io::Result<(u16, Vec<u8>)> {
        stream.sock.until = Instant::now() + time_for(request.len());
        stream.write_all(request)?;
        stream.flush()?;
        stream.sock.until = Instant::now() + ANSWER;
        let (status, body, close) = read_answer(&mut stream, |stream, length| {
            stream.sock.until = Instant::now() + time_for(length);
        })?;
        if !close {
            self.stream = Some(stream);
        }
        Ok((status, body))
    }
}

fn answered<T: DeserializeOwned>((status, body): (u16, Vec<u8>)) -> Result<T, Failure> {
    #[derive(serde::Deserialize)]
    struct Said {
        error: String,
    }
    if status == 200 {
        return serde_json::from_slice(&body)
            .map_err(|_| Failure::Lost("the answer was not understood".into()));
    }
    let text = serde_json::from_slice::<Said>(&body)
        .map_or_else(|_| format!("the answer was {status}"), |said| said.error);
    Err(Failure::Refused { status, text })
}

fn read_answer<S: Read>(
    stream: &mut S,
    body_starts: impl Fn(&mut S, usize),
) -> io::Result<(u16, Vec<u8>, bool)> {
    let bad = || io::Error::from(ErrorKind::InvalidData);
    let mut got = Vec::new();
    let mut chunk = [0; 4096];
    let mut more = |stream: &mut S, got: &mut Vec<u8>| match stream.read(&mut chunk)? {
        0 => Err(io::Error::from(ErrorKind::UnexpectedEof)),
        n => {
            got.extend_from_slice(&chunk[..n]);
            Ok(())
        }
    };
    let head = loop {
        if let Some(at) = got.windows(4).position(|w| w == b"\r\n\r\n") {
            break at;
        }
        if got.len() > MAX_HEAD {
            return Err(bad());
        }
        more(stream, &mut got)?;
    };
    let text = std::str::from_utf8(&got[..head]).map_err(|_| bad())?;
    let mut lines = text.split("\r\n");
    let status = lines
        .next()
        .and_then(|line| line.strip_prefix("HTTP/1.1 "))
        .and_then(|rest| rest.get(..3)?.parse().ok())
        .ok_or_else(bad)?;
    let header = |name: &str| {
        lines
            .clone()
            .filter_map(|line| line.split_once(':'))
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.trim())
    };
    let length: usize = header("content-length")
        .and_then(|v| v.parse().ok())
        .ok_or_else(bad)?;
    let close = header("connection").is_some_and(|v| v.eq_ignore_ascii_case("close"));
    if length > MAX_ANSWER {
        return Err(bad());
    }
    let mut body = got.split_off(head + 4);
    body_starts(stream, length);
    while body.len() < length {
        more(stream, &mut body)?;
    }
    if body.len() > length {
        return Err(bad());
    }
    Ok((status, body, close))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::{Listener, Reply, Request, Site};
    use crate::identity;
    use std::net::IpAddr;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Counts what reaches it, and echoes the length of a body.
    #[derive(Default)]
    struct Echo(AtomicUsize);

    impl Site for Echo {
        fn answer(&self, request: &Request, _: IpAddr) -> Reply {
            self.0.fetch_add(1, Ordering::SeqCst);
            match request.path.as_str() {
                "/length" => Reply::json(&request.body.len()),
                "/back" => Reply::json(&"x".repeat(600_000)),
                _ => Reply::say("403 Forbidden", "not here"),
            }
        }

        fn known(&self, request: &Request) -> bool {
            request.cookie("key") == Some("right")
        }

        fn room(&self, request: &Request) -> usize {
            if self.known(request) {
                1_000_000
            } else {
                crate::http::MAX_REQUEST
            }
        }
    }

    fn serve(addr: &str) -> (Listener, Arc<Echo>, String) {
        let addr: SocketAddr = addr.parse().unwrap();
        let made = identity::make(addr.ip()).unwrap();
        let (tls, der) = identity::tls(&made).unwrap();
        let echo = Arc::new(Echo::default());
        let listener = Listener::start(addr, Some(tls), Arc::clone(&echo) as _).unwrap();
        (listener, echo, fingerprint(&der))
    }

    #[test]
    fn only_the_compared_certificate_is_told_anything() {
        let (listener, echo, print) = serve("127.0.0.1:0");
        assert_eq!(look(listener.addr()), Ok(print));
        let (_other, _, wrong) = serve("127.0.0.1:0");
        let mut client = Client::new(listener.addr(), &wrong);
        client.set_key("key", "right");
        assert_eq!(client.post::<usize>("/length", &1), Err(Failure::Stranger));
        assert_eq!(echo.0.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_long_body_needs_a_known_sender_and_a_lost_connection_is_made_again() {
        let (listener, echo, print) = serve("127.0.0.1:0");
        let addr = listener.addr();
        let long = "y".repeat(500_000);
        let mut stranger = Client::new(addr, &print);
        assert!(stranger.post::<usize>("/length", &long).is_err());
        assert_eq!(
            echo.0.load(Ordering::SeqCst),
            0,
            "refused before it is read"
        );

        let mut client = Client::new(addr, &print);
        client.set_key("key", "right");
        assert_eq!(client.post("/length", &long), Ok(500_002));
        assert_eq!(client.post::<String>("/back", &1).unwrap().len(), 600_000);
        assert_eq!(
            client.post::<usize>("/other", &1),
            Err(Failure::Refused {
                status: 403,
                text: "not here".into()
            })
        );
        // The kept connection ends, and the next request does not notice.
        client.hang_up().now();
        assert_eq!(client.post("/length", &1), Ok(1));
        drop(listener);
        let gone = client.post::<usize>("/length", &1);
        assert!(matches!(gone, Err(Failure::Lost(_))), "{gone:?}");
    }

    #[test]
    fn an_answer_of_any_kind_never_panics() {
        for text in [
            "",
            "HTTP/1.1",
            "HTTP/1.1 é\r\n\r\n",
            "HTTP/1.1 200 OK\r\n\r\n",
            "HTTP/1.1 200 OK\r\nContent-Length: -1\r\n\r\n",
            "HTTP/1.1 200 OK\r\nContent-Length: 99999999999\r\n\r\n",
            "HTTP/1.1 200 OK\r\nContent-Length: 1\r\n\r\nab",
            "HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nab",
        ] {
            assert!(
                read_answer(&mut text.as_bytes(), |_, _| {}).is_err(),
                "{text}"
            );
        }
    }
}
