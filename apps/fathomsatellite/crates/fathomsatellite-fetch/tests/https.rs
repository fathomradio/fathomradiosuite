//! Real requests to a made-up site on this computer.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{mpsc, Arc};

use fathomsatellite_fetch::{Get, Https, Login, Push, Want, MAX_BYTES};
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};

/// A site that gives `answers` in turn, its certificate, and what it is sent.
fn site(answers: Vec<Vec<u8>>) -> (String, CertificateDer<'static>, mpsc::Receiver<String>) {
    let made = rcgen::generate_simple_self_signed(["localhost".to_string()]).unwrap();
    let cert = made.cert.der().clone();
    let key = PrivatePkcs8KeyDer::from(made.signing_key.serialize_der());
    #[allow(deprecated)]
    let crypto = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(crypto)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![cert.clone()], key.into())
        .unwrap();
    let config = Arc::new(config);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "https://localhost:{}",
        listener.local_addr().unwrap().port()
    );
    let (tell, told) = mpsc::channel();
    std::thread::spawn(move || {
        let mut answers = answers.into_iter();
        for stream in listener.incoming() {
            let conn = rustls::ServerConnection::new(Arc::clone(&config)).unwrap();
            let mut tls = rustls::StreamOwned::new(conn, stream.unwrap());
            let mut head = Vec::new();
            let mut byte = [0];
            while !head.ends_with(b"\r\n\r\n") && matches!(tls.read(&mut byte), Ok(1)) {
                head.push(byte[0]);
            }
            if head.is_empty() {
                continue;
            }
            let text = String::from_utf8_lossy(&head).to_lowercase();
            let length = text.split("content-length: ").nth(1);
            let length = length.and_then(|l| l.lines().next()?.parse().ok());
            let mut body = vec![0; length.unwrap_or(0)];
            tls.read_exact(&mut body).unwrap();
            head.extend(body);
            let _ = tell.send(String::from_utf8(head).unwrap());
            let Some(answer) = answers.next() else { break };
            let _ = tls.write_all(&answer);
            tls.conn.send_close_notify();
            let _ = tls.flush();
        }
    });
    (url, cert, told)
}

fn reply(status: &str, headers: &str, body: &[u8]) -> Vec<u8> {
    let length = body.len();
    let head = format!(
        "HTTP/1.1 {status}\r\n{headers}Content-Length: {length}\r\nConnection: close\r\n\r\n"
    );
    [head.as_bytes(), body].concat()
}

fn want(url: &str) -> Want {
    Want {
        url: format!("{url}/a?b=c"),
        ..Want::default()
    }
}

#[test]
fn a_request_says_no_more_than_it_must() {
    let (url, cert, told) = site(vec![
        reply(
            "200 OK",
            "ETag: \"x\"\r\nLast-Modified: today\r\n",
            b"hello",
        ),
        reply("304 Not Modified", "", b""),
    ]);
    let https = Https::trusting(&[cert]);
    let first = https.get(&want(&url)).unwrap();
    assert_eq!((first.status, &*first.body), (200, &b"hello"[..]));
    assert_eq!(first.etag.as_deref(), Some("\"x\""));
    let head = told.recv().unwrap().to_lowercase();
    assert!(head.starts_with("get /a?b=c http/1.1\r\n"), "{head}");
    let mut names: Vec<&str> = head
        .lines()
        .skip(1)
        .filter_map(|l| l.split_once(':'))
        .map(|(name, _)| name)
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["accept", "accept-encoding", "host", "user-agent"]);

    let again = Want {
        login: Some("Bearer t".into()),
        etag: first.etag,
        modified: first.modified,
        ..want(&url)
    };
    assert_eq!(https.get(&again).unwrap().status, 304);
    let head = told.recv().unwrap().to_lowercase();
    for line in [
        "authorization: bearer t",
        "if-none-match: \"x\"",
        "if-modified-since: today",
    ] {
        assert!(head.contains(line), "{head}");
    }
}

#[test]
fn moves_are_told_and_not_followed() {
    let (url, cert, told) = site(vec![
        reply("302 Found", "Location: https://example.org/b\r\n", b"gone"),
        reply("503 Service Unavailable", "", b"later"),
    ]);
    let https = Https::trusting(&[cert]);
    let answer = https.get(&want(&url)).unwrap();
    assert_eq!((answer.status, answer.body.len()), (302, 0));
    assert_eq!(answer.moved.as_deref(), Some("https://example.org/b"));
    assert_eq!(https.get(&want(&url)).unwrap().status, 503);
    assert_eq!(told.iter().take(2).count(), 2);
}

#[test]
fn a_cut_or_endless_answer_is_a_failure_of_a_site_that_was_reached() {
    let cut = b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nhalf".to_vec();
    let big = vec![b' '; MAX_BYTES as usize + 1];
    let (url, cert, _told) = site(vec![cut, reply("200 OK", "", &big)]);
    let https = Https::trusting(&[cert]);
    for _ in 0..2 {
        assert!(https.get(&want(&url)).unwrap_err().reached);
    }
}

#[test]
fn a_site_must_prove_who_it_is_and_plain_http_is_refused() {
    let (url, _, told) = site(vec![reply("200 OK", "", b"trust me")]);
    let (_, other, _) = site(vec![]);
    let https = Https::trusting(&[other]);
    assert!(!https.get(&want(&url)).unwrap_err().reached);
    let plain = url.replace("https:", "http:");
    assert!(https.get(&want(&plain)).is_err());
    assert!(told.try_recv().is_err(), "nothing was sent");
}

#[test]
fn an_announcement_is_the_whole_text_and_nothing_more() {
    let (url, cert, told) = site(vec![
        reply("200 OK", "", b"{}"),
        reply("302 Found", "Location: https://example.org/b\r\n", b""),
    ]);
    let https = Https::trusting(&[cert]);
    let mut to = Push {
        url: format!("{url}/topic"),
        login: None,
    };
    assert_eq!(https.post(&to, "ISS rises, 49°").unwrap(), 200);
    let sent = told.recv().unwrap();
    let (head, body) = sent.split_once("\r\n\r\n").unwrap();
    assert_eq!(body, "ISS rises, 49°");
    assert!(head.starts_with("POST /topic HTTP/1.1\r\n"), "{head}");
    assert!(!head.to_lowercase().contains("authorization"));
    to.login = Some(Login::Token { token: "t".into() });
    assert_eq!(https.post(&to, "again").unwrap(), 302, "not followed");
    let head = told.recv().unwrap().to_lowercase();
    assert!(head.contains("authorization: bearer t"), "{head}");
}
