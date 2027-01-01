use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use super::*;

const OURS: &str = "http://127.0.0.1:7350/0123/map.ts";

fn host() -> IpAddr {
    Ipv4Addr::LOCALHOST.into()
}

fn about(control: &str) -> String {
    format!(
        "<?xml version=\"1.0\"?><root xmlns=\"urn:schemas-upnp-org:device-1-0\"><device><deviceType>{PLAYER}</deviceType>\
        <friendlyName> Living\n room </friendlyName><manufacturer>Example</manufacturer><modelName>TV 1</modelName><UDN>uuid:1</UDN><serviceList>\
        <service><serviceType>{KINDS}1</serviceType><controlURL>/kinds</controlURL></service>\
        <service><serviceType>{TRANSPORT}1</serviceType><controlURL>{control}</controlURL></service></serviceList></device></root>"
    )
}

type Told = Arc<Mutex<Vec<(String, String)>>>;

/// A player that takes one request at a time. It gives its port and what it was told.
fn player(sink: &'static str, refuses: &'static str) -> (u16, Told) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let told = Told::default();
    let kept = Arc::clone(&told);
    thread::spawn(move || {
        let (mut uri, mut state) = (String::new(), "STOPPED");
        for to in listener.incoming() {
            let (mut to, mut all, mut part) = (to.unwrap(), Vec::new(), [0; 4096]);
            let (head, body) = loop {
                let n = to.read(&mut part).unwrap();
                all.extend_from_slice(&part[..n]);
                let text = String::from_utf8(all.clone()).unwrap();
                let Some((head, body)) = text.split_once("\r\n\r\n") else {
                    assert!(n > 0);
                    continue;
                };
                let long = head
                    .to_ascii_lowercase()
                    .split_once("content-length: ")
                    .map_or(0, |(_, l)| l.lines().next().unwrap().parse().unwrap());
                if body.len() >= long {
                    break (head.to_string(), body.to_string());
                }
            };
            let action = head.split('#').nth(1).and_then(|a| a.split('"').next());
            let (mut code, answer) = match action {
                None => (200, about("control/av")),
                Some("GetProtocolInfo") => (200, format!("<a><Sink>{sink}</Sink></a>")),
                Some("GetMediaInfo") => (200, format!("<a><CurrentURI>{uri}</CurrentURI></a>")),
                Some("GetTransportInfo") => (
                    200,
                    format!("<a><CurrentTransportState>{state}</CurrentTransportState></a>"),
                ),
                Some(other) => {
                    match other {
                        "SetAVTransportURI" => uri = said(&body, "CurrentURI").unwrap(),
                        "Play" => state = "PLAYING",
                        _ => state = "STOPPED",
                    }
                    (200, "<a/>".into())
                }
            };
            let answer = if action == Some(refuses) {
                code = 500;
                "<e><errorCode>714</errorCode><errorDescription>Illegal MIME-type</errorDescription></e>".into()
            } else {
                answer
            };
            if let Some(action) = action {
                kept.lock().unwrap().push((action.into(), body));
            }
            write!(
                to,
                "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                answer.len()
            )
            .unwrap();
        }
    });
    (port, told)
}

/// One that answers the search at the port it gives.
fn crowd(answers: Vec<String>) -> SocketAddr {
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let at = socket.local_addr().unwrap();
    thread::spawn(move || {
        let mut part = [0; 1024];
        let (n, who) = socket.recv_from(&mut part).unwrap();
        let asked = String::from_utf8(part[..n].to_vec()).unwrap();
        assert!(asked.starts_with("M-SEARCH * HTTP/1.1\r\n") && asked.ends_with("\r\n\r\n"));
        for answer in answers {
            socket.send_to(answer.as_bytes(), who).unwrap();
        }
    });
    at
}

fn found(port: u16) -> Player {
    let at = format!("http://127.0.0.1:{port}/tv/about.xml");
    let hello = |url: &str| format!("HTTP/1.1 200 OK\r\nLocation: {url}\r\nST: {PLAYER}\r\n\r\n");
    // The same one twice, one that names another computer, and noise.
    let all = vec![
        hello(&at),
        hello(&at),
        hello("http://192.0.2.1/x.xml"),
        "noise".into(),
    ];
    let wait = Duration::from_millis(600);
    let mut found = look(Ipv4Addr::LOCALHOST, crowd(all), wait).unwrap();
    assert_eq!(found.len(), 1);
    found.remove(0)
}

fn actions(told: &Told) -> Vec<String> {
    told.lock().unwrap().iter().map(|t| t.0.clone()).collect()
}

#[test]
fn a_player_is_found_and_told_what_to_play() {
    let (port, told) = player("http-get:*:video/mpeg:*,http-get:*:video/mp2t:*", "");
    let tv = found(port);
    assert_eq!(
        (tv.name.as_str(), tv.model.as_str()),
        ("Living room", "Example TV 1")
    );
    assert_eq!(
        tv.transport.control,
        format!("http://127.0.0.1:{port}/tv/control/av")
    );
    let url = tv.play(OURS).unwrap();
    assert_eq!(url, OURS.replace(".ts", ".mpg"));
    assert_eq!(
        actions(&told),
        ["GetProtocolInfo", "Stop", "SetAVTransportURI", "Play"]
    );
    let about = said(&told.lock().unwrap()[2].1, "CurrentURIMetaData").unwrap();
    assert_eq!(said(&about, "res").unwrap(), url);
    assert!(about.contains("http-get:*:video/mpeg:DLNA.ORG_OP=00"));
    assert_eq!(tv.doing(&url), Ok(Doing::Playing));
    tv.stop(&url).unwrap();
    assert_eq!(tv.doing(&url), Ok(Doing::Stopped));
}

#[test]
fn one_that_plays_something_else_is_left_alone() {
    let (port, told) = player("http-get:*:video/mp2t:*", "");
    let tv = found(port);
    assert_eq!(tv.play(OURS).unwrap(), OURS);
    assert_eq!(tv.doing("http://127.0.0.1/another"), Ok(Doing::Other));
    tv.stop("http://127.0.0.1/another").unwrap();
    assert_eq!(actions(&told).iter().filter(|a| *a == "Stop").count(), 1);
}

#[test]
fn a_refusal_is_told_in_its_words() {
    let (port, _) = player("", "SetAVTransportURI");
    let said = found(port).play(OURS).unwrap_err();
    assert_eq!(
        said,
        "Living room did not start: it says Illegal MIME-type (714)"
    );
}

#[test]
fn a_description_cannot_name_another_computer() {
    let at = "http://127.0.0.1:80/about.xml";
    assert!(read(&about("/av"), at, host()).is_some());
    for bad in [
        "http://192.0.2.1/av",
        "https://127.0.0.1/av",
        "http://127.0.0.1@192.0.2.1/av",
        "http://127.0.0.1.example/av",
        "/a v",
    ] {
        assert_eq!(read(&about(bad), at, host()), None, "{bad}");
    }
    let bomb = format!(
        "<!DOCTYPE a [<!ENTITY b \"c\">]>{}",
        about("/av").replace("<?xml version=\"1.0\"?>", "")
    );
    assert_eq!(read(&bomb, at, host()), None);
    assert_eq!(read("<root/>", at, host()), None);
}
