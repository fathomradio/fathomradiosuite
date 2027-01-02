//! The listener and `fathom devices` as programs: joining over TLS, and what
//! a device may do. Nothing here reaches a station or a sound card.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio_rustls::rustls::client::danger::{
    HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier,
};
use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use tokio_rustls::rustls::{
    ClientConfig, ClientConnection, DigitallySignedStruct, Error, SignatureScheme, StreamOwned,
};

/// The fingerprint is checked by the test itself.
#[derive(Debug)]
struct Any;

impl ServerCertVerifier for Any {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        Err(Error::General("only TLS 1.3 is offered".into()))
    }

    fn verify_tls13_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ECDSA_NISTP256_SHA256]
    }
}

/// One request over TLS. Returns the whole answer. The usual ciphers are
/// marked deprecated for reasons that do not matter here.
#[allow(deprecated)]
fn https(addr: SocketAddr, method: &str, path: &str, more: &str, body: &str) -> String {
    let mut config = ClientConfig::builder()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Any))
        .with_no_client_auth();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    let name = ServerName::IpAddress(addr.ip().into());
    let conn = ClientConnection::new(Arc::new(config), name).unwrap();
    let mut stream = StreamOwned::new(conn, TcpStream::connect(addr).unwrap());
    let length = body.len();
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nOrigin: https://{addr}\r\nConnection: close\r\n\
         Content-Type: application/json\r\nContent-Length: {length}\r\n{more}\r\n{body}"
    )
    .unwrap();
    let mut answer = Vec::new();
    // A close without a goodbye is still an answer.
    let _ = stream.read_to_end(&mut answer);
    String::from_utf8_lossy(&answer).into_owned()
}

struct Listener {
    child: Child,
    dir: PathBuf,
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn free() -> SocketAddr {
    let held = TcpListener::bind("127.0.0.1:0").unwrap();
    held.local_addr().unwrap()
}

fn fathom() -> Command {
    Command::new(env!("CARGO_BIN_EXE_fathom"))
}

fn devices(dir: &PathBuf, args: &[&str]) -> (bool, String) {
    let got = fathom()
        .arg("devices")
        .args(args)
        .arg("--dir")
        .arg(dir)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let text = [got.stdout, got.stderr].concat();
    (got.status.success(), String::from_utf8_lossy(&text).into())
}

#[test]
fn a_device_joins_with_a_code_and_looks_until_the_operator_lets_it_send() {
    let dir = std::env::temp_dir().join(format!("fathomcw-paired-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let config = dir.join("fathom.toml");
    // No station answers here, so nothing could be keyed even by mistake.
    std::fs::write(&config, format!("[send]\nstation = \"{}\"\n", free())).unwrap();
    let (addr, plain) = (free(), free());
    let child = fathom()
        .args(["serve", "--browser", "--config"])
        .arg(&config)
        .args(["--pair", &addr.to_string(), "--http", &plain.to_string()])
        .args(["--telnet", &free().to_string(), "--api-token", "secret"])
        .arg("--pair-dir")
        .arg(&dir)
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let listener = Listener { child, dir };
    let dir = &listener.dir;
    let end = Instant::now() + Duration::from_secs(20);
    while TcpStream::connect(addr).is_err() || TcpStream::connect(plain).is_err() {
        assert!(Instant::now() < end, "the listener did not start");
        std::thread::sleep(Duration::from_millis(50));
    }

    // A stranger sees the join page only.
    assert!(https(addr, "GET", "/", "", "").contains("location: /join"));
    assert!(https(addr, "GET", "/join", "", "").contains("Add this device"));
    for path in ["/api/health", "/api/session", "/ws", "/index.html"] {
        let got = https(addr, "GET", path, "", "");
        assert!(got.starts_with("HTTP/1.1 401"), "{path}: {got}");
    }

    // The operator adds a device, and at first lets it only look.
    let mut add = fathom()
        .args(["devices", "add", "--dir"])
        .arg(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut said = BufReader::new(add.stdout.take().unwrap()).lines();
    let mut word = |start: &str| loop {
        let line = said.next().expect("more output").unwrap();
        if let Some(rest) = line.strip_prefix(start) {
            return rest.trim().to_string();
        }
    };
    let code = word("Code ").split_whitespace().next().unwrap().to_string();
    let print = word("Fingerprint ");
    assert_eq!(fathom_pairing::client::look(addr).unwrap(), print);
    let body = format!("{{\"code\":\"{code}\",\"name\":\"Phone\"}}");
    let got = https(addr, "POST", "/join", "", &body);
    let cookie = got
        .lines()
        .find_map(|l| l.strip_prefix("set-cookie: "))
        .and_then(|c| c.split(';').next())
        .unwrap_or_else(|| panic!("{got}"));
    let cookie = format!("Cookie: {cookie}\r\n");
    let ask = |method, path, body| https(addr, method, path, &cookie, body);
    assert!(ask("GET", "/join/state", "").contains("waiting"));
    assert!(ask("GET", "/api/health", "").starts_with("HTTP/1.1 401"));
    add.stdin.take().unwrap().write_all(b"y\n\n").unwrap();
    assert!(add.wait().unwrap().success());
    assert!(ask("GET", "/api/health", "").contains("\"maySend\":false"));
    let speed = "{\"charWpm\":20,\"overallWpm\":20}";
    assert!(ask("POST", "/api/send/arm", speed).starts_with("HTTP/1.1 403"));

    // Looking does not include changing the radio, which needs the token.
    let tune = "{\"pitchHz\":600,\"sideband\":\"usb\",\"dialReference\":\"carrier\"}";
    assert!(ask("POST", "/api/tune", tune).starts_with("HTTP/1.1 401"));
    let more = format!("{cookie}x-api-token: secret\r\n");
    let got = https(addr, "POST", "/api/tune", &more, tune);
    assert!(!got.starts_with("HTTP/1.1 401"), "{got}");

    let (ok, text) = devices(dir, &["allow-send", "phone"]);
    assert!(ok, "{text}");
    assert!(ask("GET", "/api/health", "").contains("\"maySend\":true"));
    let (_, text) = devices(dir, &["list"]);
    assert!(text.contains("may send") && text.contains(&print), "{text}");
    assert!(!devices(dir, &["remove", "nobody"]).0);

    // Sending has no path on the plain port, even here and with the token.
    let mut open = TcpStream::connect(plain).unwrap();
    let length = speed.len();
    write!(
        open,
        "POST /api/send/arm HTTP/1.1\r\nHost: {plain}\r\nConnection: close\r\nx-api-token: secret\r\n\
         Content-Type: application/json\r\nContent-Length: {length}\r\n\r\n{speed}"
    )
    .unwrap();
    let mut got = String::new();
    open.read_to_string(&mut got).unwrap();
    assert!(got.starts_with("HTTP/1.1 405"), "{got}");

    assert!(devices(dir, &["remove", "Phone"]).0);
    assert!(ask("GET", "/api/health", "").starts_with("HTTP/1.1 401"));
}
