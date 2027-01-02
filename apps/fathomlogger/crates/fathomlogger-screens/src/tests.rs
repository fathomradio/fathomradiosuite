use super::*;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir(name: &str) -> Folder {
    let dir = std::env::temp_dir().join(format!("fathom-screens-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    Folder(dir)
}

fn start(dir: &Folder) -> Screens {
    Screens::start("127.0.0.1:0".parse().unwrap(), &dir.0, book()).unwrap()
}

/// A log of 60 contacts, newest first.
fn log() -> Log {
    Box::new(|text, most| {
        if text == "broken" {
            return Err("a file of the operator".into());
        }
        let all = (0..60).map(|n| Contact {
            call: format!("W1AMXY/{n}"),
            ..Contact::default()
        });
        Ok(all.filter(|c| c.call.contains(text)).take(most).collect())
    })
}

fn book() -> Book {
    Book {
        log: log(),
        write: Box::new(|_| panic!("this screen adds nothing")),
        dial: Box::new(|| None),
    }
}

fn find(screens: &Screens, cookie: &str, origin: &str, body: &str) -> (String, String) {
    let more = format!("Origin: {origin}\r\nContent-Type: application/json\r\n");
    ask(screens, "POST /log.json", cookie, &more, body)
}

/// One request, as a browser on this computer sends it.
fn ask(screens: &Screens, line: &str, cookie: &str, more: &str, body: &str) -> (String, String) {
    let addr = screens.addr();
    let mut stream = TcpStream::connect(addr).unwrap();
    let request = format!(
        "{line} HTTP/1.1\r\nHost: {addr}\r\nCookie: {cookie}\r\nConnection: close\r\nContent-Length: {}\r\n{more}\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).unwrap();
    let (head, body) = reply.split_once("\r\n\r\n").unwrap();
    (head.into(), body.into())
}

fn get(screens: &Screens, path: &str, cookie: &str) -> (String, String) {
    ask(screens, &format!("GET {path}"), cookie, "", "")
}

fn post(screens: &Screens, origin: &str, code: &str) -> (String, String) {
    let more = format!("Origin: {origin}\r\nContent-Type: application/json\r\n");
    let body = format!(r#"{{"code":"{code}","name":"Living room"}}"#);
    ask(screens, "POST /join", "", &more, &body)
}

fn own(screens: &Screens) -> String {
    format!("http://{}", screens.addr())
}

/// Let one screen in, and return its cookie and its number.
fn let_in(screens: &Screens) -> (String, String) {
    screens.invite(true).unwrap();
    let code = screens.view().invitation.unwrap().code;
    let (head, _) = post(screens, &own(screens), &code);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    let line = head
        .lines()
        .find(|l| l.to_lowercase().starts_with("set-cookie:"))
        .unwrap();
    assert!(line.contains("HttpOnly") && line.contains("SameSite=Strict"));
    let cookie = line[11..].split(';').next().unwrap().trim().to_string();
    let waits = get(screens, "/status.json", &cookie).1;
    assert!(waits.contains(r#""state":"waiting""#) && !waits.contains("K1ABC"));
    let asking = screens.view().asking;
    assert_eq!(asking[0].name, "Living room");
    assert!(screens.decide(&asking[0].id, true));
    (cookie, asking[0].id.clone())
}

fn line(call: &str) -> Line {
    Line {
        call: call.into(),
        mhz: "14.025".into(),
        mode: "CW".into(),
        ..Line::default()
    }
}

const MAP: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\"/>";

#[test]
fn a_screen_sees_only_what_was_chosen_for_it() {
    let folder = dir("chosen");
    let screens = start(&folder);
    screens.show(Some(MAP.into()), vec![line("K1ABC")]).unwrap();
    // Nobody is let in without the operator.
    let (_, out) = get(&screens, "/status.json", "");
    assert!(
        out.contains(r#""state":"out""#) && !out.contains("K1ABC"),
        "{out}"
    );
    assert!(get(&screens, "/map.svg", "").0.contains("403"));
    let (cookie, id) = let_in(&screens);
    let (_, both) = get(&screens, "/status.json", &cookie);
    assert!(
        both.contains("K1ABC") && both.contains(r#""map":1"#),
        "{both}"
    );
    let (head, map) = get(&screens, "/map.svg?v=1", &cookie);
    assert!(head.contains("image/svg+xml") && head.contains("default-src 'none'"));
    assert_eq!(map, MAP);
    assert!(screens.view().screens[0].here);

    assert!(screens.choose(&id, Show::Map));
    let (_, only) = get(&screens, "/status.json", &cookie);
    assert!(!only.contains("K1ABC") && only.contains(r#""map":1"#));
    assert!(screens.choose(&id, Show::Spots));
    let (_, only) = get(&screens, "/status.json", &cookie);
    assert!(only.contains("K1ABC") && only.contains(r#""map":0"#));
    assert!(get(&screens, "/map.svg", &cookie).0.contains("403"));
    assert!(screens.choose(&id, Show::Nothing));
    let (_, none) = get(&screens, "/status.json", &cookie);
    assert!(!none.contains("K1ABC") && none.contains(r#""map":0"#));
    assert!(screens.remove(&id) && !screens.choose(&id, Show::Both));
    assert!(get(&screens, "/status.json", &cookie)
        .1
        .contains(r#""state":"out""#));
}

#[test]
fn screens_are_remembered_and_chosen_one_by_one() {
    let folder = dir("kept");
    let (a, b, first) = {
        let screens = start(&folder);
        let (a, first) = let_in(&screens);
        let (b, _) = let_in(&screens);
        assert!(screens.choose(&first, Show::Spots));
        (a, b, first)
    };
    // Off means off: nothing listens any more. On again, both are back.
    let screens = start(&folder);
    screens.show(None, vec![line("K1ABC")]).unwrap();
    assert!(get(&screens, "/status.json", &a)
        .1
        .contains(r#""show":"spots""#));
    assert!(get(&screens, "/status.json", &b)
        .1
        .contains(r#""show":"both""#));
    let view = screens.view();
    assert_eq!(view.screens.len(), 2);
    assert!(view.invitation.is_none() && view.asking.is_empty());
    assert_eq!(view.screens[0].id, first);
}

#[test]
fn other_pages_and_addresses_get_nothing() {
    let folder = dir("others");
    let screens = start(&folder);
    screens.invite(true).unwrap();
    let code = screens.view().invitation.unwrap().code;
    for origin in ["https://example.com", "null", ""] {
        assert!(post(&screens, origin, &code).0.contains("403"), "{origin}");
    }
    assert!(post(&screens, &own(&screens), "AAAAAAAA").0.contains("403"));
    let mut stream = TcpStream::connect(screens.addr()).unwrap();
    stream
        .write_all(b"GET / HTTP/1.1\r\nHost: example.com\r\nConnection: close\r\n\r\n")
        .unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).unwrap();
    assert!(reply.contains("421"), "{reply}");
    for path in ["/log", "/screen.css/../x", "/status"] {
        assert!(get(&screens, path, "").0.contains("404"), "{path}");
    }
    // The page works without anything from elsewhere.
    let (_, page) = get(&screens, "/", "");
    assert!(!page.contains("//"), "{page}");
    for file in ["screen.js", "screen.css"] {
        assert!(page.contains(file));
        assert!(get(&screens, &format!("/{file}"), "").0.contains("200 OK"));
    }
    for public in ["0.0.0.0:0", "203.0.113.5:7340", "8.8.8.8:7340"] {
        assert!(Screens::start(public.parse().unwrap(), &folder.0, book()).is_err());
    }
}

#[test]
fn what_is_shown_is_limited() {
    let folder = dir("limits");
    let screens = start(&folder);
    assert!(screens.show(Some("<html>".into()), Vec::new()).is_err());
    let large = format!("<svg {}", " ".repeat(MAX_MAP));
    assert!(screens.show(Some(large), Vec::new()).is_err());
    screens
        .show(None, vec![line(&"A".repeat(500)); 500])
        .unwrap();
    let shown = lock(&screens.inner.shown);
    assert_eq!(shown.spots.len(), MAX_SPOTS);
    assert_eq!(shown.spots[0].call.len(), MAX_TEXT);
}

#[test]
fn on_a_network_it_is_encrypted_and_closes_with_the_address() {
    let folder = dir("network");
    let at = "127.0.0.1:0".parse().unwrap();
    let screens = Screens::start_where(at, &folder.0, book(), false, |_| true).unwrap();
    let first = screens.view();
    assert!(first.address.starts_with("https://") && first.problem.is_none());
    // No plain reply.
    let mut stream = TcpStream::connect(screens.addr()).unwrap();
    stream.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
    let mut reply = Vec::new();
    let _ = stream.read_to_end(&mut reply);
    assert!(!reply.starts_with(b"HTTP"));
    drop(screens);
    // The same certificate again, so that a screen warns once.
    let screens = Screens::start_where(at, &folder.0, book(), false, |_| false).unwrap();
    assert_eq!(screens.view().fingerprint, first.fingerprint);
    let end = Instant::now() + Duration::from_secs(5);
    while screens.view().problem.is_none() && Instant::now() < end {
        thread::sleep(Duration::from_millis(10));
    }
    assert!(screens.view().problem.unwrap().contains("network address"));
    assert!(TcpStream::connect(screens.addr()).is_err());
}

#[test]
fn the_log_is_read_only_by_a_screen_that_shows_it() {
    let folder = dir("log");
    let screens = start(&folder);
    screens.show(Some(MAP.into()), vec![line("K1ABC")]).unwrap();
    let (cookie, id) = let_in(&screens);
    let from = own(&screens);
    for show in [Show::Both, Show::Map, Show::Spots, Show::Nothing] {
        assert!(screens.choose(&id, show));
        let (head, body) = find(&screens, &cookie, &from, "{}");
        assert!(head.contains("403") && !body.contains("W1AMXY"), "{show:?}");
    }
    assert!(screens.choose(&id, Show::Log));
    let (_, status) = get(&screens, "/status.json", &cookie);
    assert!(status.contains(r#""show":"log""#) && !status.contains("K1ABC"));
    assert!(get(&screens, "/map.svg", &cookie).0.contains("403"));
    // Without the cookie, from another page, or as a link.
    assert!(find(&screens, "", &from, "{}").0.contains("403"));
    let other = find(&screens, &cookie, "https://example.com", "{}");
    assert!(other.0.contains("403") && !other.1.contains("W1AMXY"));
    assert!(get(&screens, "/log.json", &cookie).0.contains("404"));

    let count = |body: &str| body.matches("W1AMXY").count();
    let (_, first) = find(&screens, &cookie, &from, "{}");
    assert!(count(&first) == 50 && first.contains(r#""more":true"#));
    let (_, all) = find(&screens, &cookie, &from, r#"{"most":100000}"#);
    assert!(count(&all) == 60 && all.contains(r#""more":false"#));
    let (_, some) = find(&screens, &cookie, &from, r#"{"text":" /59 "}"#);
    assert_eq!(count(&some), 1);
    // Why it failed names a file of the operator, so it is not told.
    let (head, said) = find(&screens, &cookie, &from, r#"{"text":"broken"}"#);
    assert!(head.contains("500") && !said.contains("operator"));
    assert!(find(&screens, &cookie, &from, "nonsense").0.contains("400"));
    assert!(screens.remove(&id));
    assert!(find(&screens, &cookie, &from, "{}").0.contains("403"));
}

#[test]
fn only_a_screen_chosen_for_it_adds_contacts_and_each_once() {
    let folder = dir("write");
    let added = Arc::new(Mutex::new(Vec::new()));
    let list = Arc::clone(&added);
    let book = Book {
        log: log(),
        write: Box::new(move |entry| {
            if entry.call == "K1ABC" && !entry.again {
                return Written::Dupe("K1ABC at 19:44".into());
            }
            lock(&list).push(entry.clone());
            Written::Saved(entry.call.clone())
        }),
        dial: Box::new(|| {
            Some(Dial {
                mhz: "14.0250".into(),
                mode: "CW".into(),
            })
        }),
    };
    let screens = Screens::start("127.0.0.1:0".parse().unwrap(), &folder.0, book).unwrap();
    let (cookie, id) = let_in(&screens);
    let write = |cookie: &str, origin: &str, body: &str| {
        let more = format!("Origin: {origin}\r\nContent-Type: application/json\r\n");
        ask(&screens, "POST /write", cookie, &more, body)
    };
    let from = own(&screens);
    let one = r#"{"key":"1","call":"W1AMXY","mhz":"14.025","mode":"CW"}"#;
    for show in [Show::Both, Show::Map, Show::Spots, Show::Log, Show::Nothing] {
        assert!(screens.choose(&id, show));
        assert!(write(&cookie, &from, one).0.contains("403"), "{show:?}");
        assert!(!get(&screens, "/status.json", &cookie).1.contains("14.0250"));
    }
    assert!(screens.choose(&id, Show::Write));
    assert!(get(&screens, "/status.json", &cookie).1.contains("14.0250"));
    assert!(find(&screens, &cookie, &from, "{}").0.contains("200"));
    assert!(write("", &from, one).0.contains("403"));
    assert!(write(&cookie, "https://example.com", one).0.contains("403"));
    let long = format!(r#"{{"key":"2","call":"{}"}}"#, "A".repeat(81));
    for bad in ["nonsense", r#"{"call":"W1AMXY"}"#, &long] {
        assert!(write(&cookie, &from, bad).0.contains("400"), "{bad}");
    }
    assert!(lock(&added).is_empty());

    for _ in 0..3 {
        let (_, said) = write(&cookie, &from, one);
        assert_eq!(said, r#"{"kind":"saved","text":"W1AMXY"}"#);
    }
    assert_eq!(lock(&added).len(), 1);
    let dupe = r#"{"key":"3","call":"K1ABC"}"#;
    assert!(write(&cookie, &from, dupe).1.contains("dupe"));
    assert_eq!(lock(&added).len(), 1);
    let again = r#"{"key":"3","call":"K1ABC","again":true}"#;
    assert!(write(&cookie, &from, again).1.contains("saved"));
    assert_eq!(lock(&added).len(), 2);
}
