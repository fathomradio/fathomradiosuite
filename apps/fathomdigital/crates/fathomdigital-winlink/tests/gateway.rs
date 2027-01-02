//! Sessions with a made-up gateway on this computer. Nothing here reaches a
//! real one.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use fathomdigital_files::link::{bytes, Link};
use fathomdigital_winlink::book::{Book, Draft, State};
use fathomdigital_winlink::desk::{connect, wait, Ask, Plan, Way, Worker};
use fathomdigital_winlink::lzhuf::{compress, expand};
use fathomdigital_winlink::message::Message;
use fathomdigital_winlink::session::{Account, Summary};
use serde_json::{json, Value};

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("winlink-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn book(&self) -> Book {
        let book = Book::open(&self.0.join("winlink")).unwrap();
        book.allow_internet(true).unwrap();
        book
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn draft(subject: &str) -> Draft {
    Draft {
        call: "n0call".into(),
        to: vec!["K1ABC".into(), "someone@example.org".into()],
        subject: subject.into(),
        body: "All well.\n".repeat(60),
        ..Draft::default()
    }
}

/// The gateway's side of a connection.
struct Far(BufReader<TcpStream>);

impl Far {
    fn say(&mut self, text: &str) {
        self.0.get_mut().write_all(text.as_bytes()).unwrap();
    }

    fn line(&mut self) -> String {
        let mut line = Vec::new();
        self.0.read_until(b'\r', &mut line).unwrap();
        String::from_utf8(line).unwrap().trim().into()
    }

    fn door(&mut self) {
        self.say("Callsign :\r");
        assert_eq!(self.line(), "N0CALL");
        self.say("Password :\r");
        assert_eq!(self.line(), "CMSTelnet");
    }

    /// The start of a session, up to the client's last line.
    fn greet(&mut self) {
        self.say("[WL2K-5.0-B2FWIHJM$]\r;PQ: 23753528\rCMS>\r");
        assert_eq!(self.line(), ";FW: N0CALL");
        let sid = self.line();
        assert!(sid.starts_with("[FathomDigital-") && sid.ends_with("-B2FHM$]"));
        assert_eq!(self.line(), ";PR: 95074758");
        assert!(self.line().ends_with(" DE N0CALL"));
    }

    fn sum(lines: &[String]) -> String {
        let bytes = lines.iter().flat_map(|l| l.bytes().chain(*b"\r"));
        let sum = bytes.fold(0_u8, u8::wrapping_add);
        format!("F> {:02X}", sum.wrapping_neg())
    }

    /// The offers of the client: ID, length and packed length.
    fn offers(&mut self) -> Vec<(String, usize, usize)> {
        let mut lines = Vec::new();
        loop {
            let line = self.line();
            if line.starts_with("F>") {
                assert_eq!(line, Self::sum(&lines));
                break;
            }
            assert!(line.starts_with("FC EM "), "{line}");
            lines.push(line);
        }
        let read = |line: &String| {
            let words: Vec<&str> = line.split(' ').collect();
            let number = |at: usize| words[at].parse().unwrap();
            (words[2].to_string(), number(3), number(4))
        };
        lines.iter().map(read).collect()
    }

    /// One message in blocks: its place and its bytes.
    fn blocks(&mut self) -> (String, Vec<u8>) {
        let mut head = [0; 2];
        self.0.read_exact(&mut head).unwrap();
        assert_eq!(head[0], 1);
        let mut names = vec![0; head[1].into()];
        self.0.read_exact(&mut names).unwrap();
        let place = names.split(|b| *b == 0).nth(1).unwrap().to_vec();
        let mut data = Vec::new();
        loop {
            self.0.read_exact(&mut head).unwrap();
            if head[0] == 4 {
                let sum = data.iter().fold(head[1], |sum, b| sum.wrapping_add(*b));
                assert_eq!(sum, 0);
                return (String::from_utf8(place).unwrap(), data);
            }
            assert_eq!(head[0], 2);
            let mut block = vec![0; head[1].into()];
            self.0.read_exact(&mut block).unwrap();
            data.extend(block);
        }
    }

    fn offer(&mut self, messages: &[(&str, &[u8])]) {
        let lines: Vec<String> = messages
            .iter()
            .map(|(id, text)| format!("FC EM {id} {} {} 0", text.len(), compress(text).len()))
            .collect();
        self.say(&format!(";PM: a remark\r{}\r", lines.join("\r")));
        self.say(&format!("{}\r", Self::sum(&lines)));
    }

    fn send(&mut self, text: &[u8]) {
        let packed = compress(text);
        let mut bytes = b"\x01\x07Hello\x000\x00".to_vec();
        bytes[1] = 8;
        for block in packed.chunks(256) {
            bytes.extend([2, block.len() as u8]);
            bytes.extend(block);
        }
        let sum = packed.iter().fold(0_u8, |sum, b| sum.wrapping_add(*b));
        bytes.extend([4, sum.wrapping_neg()]);
        self.0.get_mut().write_all(&bytes).unwrap();
    }

    fn is_over(&mut self) -> bool {
        self.0.read(&mut [0]).unwrap_or(0) == 0
    }
}

fn gateway(play: impl FnOnce(&mut Far) + Send + 'static) -> (Way, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let server = listener.local_addr().unwrap().to_string();
    let thread = thread::spawn(move || {
        let stream = listener.accept().unwrap().0;
        stream
            .set_read_timeout(Some(Duration::from_secs(20)))
            .unwrap();
        play(&mut Far(BufReader::new(stream)));
    });
    let server = Some(server);
    (Way::Internet { server }, thread)
}

fn account(call: &str, password: Option<&str>) -> Account {
    let (call, password) = (call.into(), password.map(Into::into));
    Account { call, password }
}

fn plan(way: &Way, own: Account, also: &[Account]) -> Plan {
    Plan {
        way: way.clone(),
        own,
        also: also.to_vec(),
        peer: false,
    }
}

fn session(book: &Book, way: &Way) -> (Summary, Result<(), String>) {
    let plan = plan(way, account("N0CALL", Some("FooBar")), &[]);
    connect(book, &plan, &AtomicBool::new(false), |_, _, _| {})
}

fn incoming(id: &str, files: &str) -> Vec<u8> {
    let head = format!(
        "Mid: {id}\r\nDate: 2026/12/30 22:01\r\nType: Private\r\nFrom: SMTP:a@example.org\r\n\
         To: N0CALL\r\nSubject: Hello\r\nMbo: SMTP\r\nX-Unknown: 1\r\nBody: 9\r\n"
    );
    let body = "\r\nHi there\n\r\n";
    match files {
        "" => format!("{head}{body}"),
        name => format!("{head}File: 3 {name}\r\n{body}abc\r\n"),
    }
    .into_bytes()
}

fn states(book: &Book) -> Vec<State> {
    let list = book.list().unwrap();
    list.messages.into_iter().map(|m| m.state).collect()
}

#[test]
fn messages_go_both_ways() {
    let folder = Folder::new("both");
    let book = folder.book();
    let photo = folder.0.join("photo.bin");
    std::fs::write(&photo, [7; 700]).unwrap();
    let mut first = draft("Net tonight");
    first.files.push(photo);
    book.write(&first).unwrap();
    for n in 2..=6 {
        book.write(&draft(&format!("Report {n}"))).unwrap();
    }
    let (way, far) = gateway(|far| {
        far.door();
        far.greet();
        let offers = far.offers();
        assert_eq!(offers.len(), 5);
        far.say("FS +++++\r");
        for (at, (id, size, packed)) in offers.iter().enumerate() {
            let (place, data) = far.blocks();
            assert_eq!((&*place, data.len()), ("0", *packed));
            let text = expand(&data, *size).unwrap();
            let message = Message::decode(&text).unwrap();
            assert_eq!((&message.id, text.len()), (id, *size));
            assert_eq!(message.to, ["K1ABC", "SMTP:someone@example.org"]);
            assert_eq!((&*message.from, &*message.origin), ("N0CALL", "N0CALL"));
            assert_eq!(message.files.len(), usize::from(at == 0));
        }
        let (one, two) = (incoming("ONE", ""), incoming("TWO", "log.txt"));
        far.offer(&[("ONE", &one), ("TWO", &two), ("ONE", &one)]);
        assert_eq!(far.line(), "FS ++=");
        far.send(&one);
        far.send(&two);
        // The sixth message, in the next turn.
        assert_eq!(far.offers().len(), 1);
        far.say("FS Y\r");
        far.blocks();
        far.offer(&[("ONE", &one)]);
        assert_eq!(far.line(), "FS -");
        assert_eq!(far.line(), "FF");
        far.say("FQ\r");
        assert!(far.is_over());
    });
    let (summary, result) = session(&book, &way);
    far.join().unwrap();
    result.unwrap();
    assert_eq!((summary.sent, summary.received, summary.left), (6, 2, 1));
    let list = book.list().unwrap();
    let delivered = |s: &State| matches!(s, State::Delivered { .. });
    assert!(list.messages[..6].iter().all(|m| delivered(&m.state)));
    let two = &list.messages[7];
    assert!(matches!(two.state, State::Received { unread: true, .. }));
    assert_eq!((&*two.subject, &*two.from), ("Hello", "SMTP:a@example.org"));
    assert_eq!(book.read(two.number).unwrap().body, "Hi there\n");

    let to = folder.0.join("saved.txt");
    book.save(two.number, 0, &to).unwrap();
    assert_eq!(std::fs::read(&to).unwrap(), b"abc");
    assert!(book.save(two.number, 0, &to).is_err(), "never replaced");
    book.seen(two.number).unwrap();
    assert!(matches!(
        states(&book)[7],
        State::Received { unread: false, .. }
    ));
    // One that was removed is not taken again.
    book.remove(two.number).unwrap();
    let (way, far) = gateway(|far| {
        far.door();
        far.greet();
        assert_eq!(far.line(), "FF");
        far.offer(&[("TWO", b"x")]);
        assert_eq!(far.line(), "FS -");
        assert_eq!(far.line(), "FF");
        far.say("FF\r");
        assert_eq!(far.line(), "FQ");
    });
    session(&book, &way).1.unwrap();
    far.join().unwrap();
}

#[test]
fn a_message_waits_until_a_gateway_has_it_for_sure() {
    let folder = Folder::new("sure");
    let book = folder.book();
    book.write(&draft("Cut off")).unwrap();
    let (way, far) = gateway(|far| {
        far.door();
        far.greet();
        far.offers();
        far.say("FS +\r");
        far.blocks();
        // It hangs up without a word.
    });
    let (summary, result) = session(&book, &way);
    far.join().unwrap();
    assert!(result.unwrap_err().contains("closed the connection"));
    assert_eq!((summary.sent, states(&book)), (0, vec![State::Waiting]));
    let (way, far) = gateway(|far| {
        far.door();
        far.greet();
        far.offers();
        far.say("FS -\r");
        let one = incoming("ONE", "");
        far.offer(&[("ONE", &one)]);
        assert_eq!(far.line(), "FS +");
        far.send(&one);
        // Both are done, and it hangs up without the last word.
        assert_eq!(far.line(), "FF");
    });
    session(&book, &way).1.unwrap();
    far.join().unwrap();
    assert!(matches!(
        states(&book)[..],
        [State::Delivered { .. }, State::Received { .. }]
    ));
    // Before any turn of its own that is no good end.
    let (way, far) = gateway(|far| {
        far.door();
        far.greet();
        assert_eq!(far.line(), "FF");
    });
    assert!(session(&book, &way).1.is_err());
    far.join().unwrap();
}

#[test]
fn a_gateway_can_refuse_put_off_and_ask_for_a_part() {
    let folder = Folder::new("answers");
    let book = folder.book();
    for subject in ["No", "Later", "Part"] {
        book.write(&draft(subject)).unwrap();
    }
    let (way, far) = gateway(|far| {
        far.door();
        far.greet();
        let part = far.offers()[2].2;
        far.say("FS R=!100\r");
        let (place, data) = far.blocks();
        // The first six bytes and then the rest from there.
        assert_eq!((&*place, data.len()), ("100", part - 100));
        far.say("FF\r");
        assert_eq!(far.line(), "FQ");
    });
    session(&book, &way).1.unwrap();
    far.join().unwrap();
    assert!(matches!(
        states(&book)[..],
        [
            State::Refused { .. },
            State::Waiting,
            State::Delivered { .. }
        ]
    ));
    book.again(1).unwrap();
    assert_eq!(states(&book)[0], State::Waiting);
    assert!(book.again(3).is_err());
}

#[test]
fn a_wrong_password_and_an_odd_station_are_told() {
    let folder = Folder::new("login");
    let book = folder.book();
    book.write(&draft("Kept")).unwrap();
    let (way, far) = gateway(|far| {
        far.door();
        far.greet();
        far.offers();
        far.say("*** [1] Secure login failed - account password does not match.\r");
    });
    let why = session(&book, &way).1.unwrap_err();
    far.join().unwrap();
    assert!(why.contains("Secure login failed"), "{why}");
    let (way, far) = gateway(|far| {
        far.door();
        far.say("Welcome>\r[OLD-1.0-FHM$]\rBBS>\r");
        assert!(far.line().starts_with("***"));
    });
    let why = session(&book, &way).1.unwrap_err();
    far.join().unwrap();
    assert!(why.contains("does not know Winlink"), "{why}");
    let stop = AtomicBool::new(false);
    let (way, far) = gateway(|far| {
        far.door();
        far.say("[WL2K-5.0-B2FWIHJM$]\r;PQ: 23753528\rCMS>\r");
        assert!(far.line().starts_with("***"));
    });
    let plan = plan(&way, account("N0CALL", None), &[]);
    let why = connect(&book, &plan, &stop, |_, _, _| {}).1;
    far.join().unwrap();
    assert!(why.unwrap_err().contains("password"));
    assert_eq!(states(&book), [State::Waiting]);
}

#[test]
fn a_damaged_message_is_not_kept() {
    let folder = Folder::new("damaged");
    let book = folder.book();
    let (way, far) = gateway(|far| {
        far.door();
        far.greet();
        assert_eq!(far.line(), "FF");
        let one = incoming("ONE", "");
        far.offer(&[("ONE", &one)]);
        assert_eq!(far.line(), "FS +");
        far.0
            .get_mut()
            .write_all(b"\x01\x08Hello\x000\x00\x02\x02ab\x04\x00")
            .unwrap();
        assert!(far.line().starts_with("***"));
    });
    let why = session(&book, &way).1.unwrap_err();
    far.join().unwrap();
    assert!(why.contains("did not arrive whole"), "{why}");
    assert!(states(&book).is_empty());
}

#[test]
fn nothing_connects_while_the_internet_is_off() {
    let folder = Folder::new("off");
    let book = Book::open(&folder.0).unwrap();
    assert!(!book.list().unwrap().internet, "off is how it starts");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let server = Some(listener.local_addr().unwrap().to_string());
    let why = session(&book, &Way::Internet { server }).1.unwrap_err();
    assert!(why.contains("turned off"), "{why}");
    assert!(listener.accept().is_err(), "it was called anyway");
}

#[test]
fn a_window_starts_and_stops_a_session_and_writes_messages() {
    let folder = Folder::new("window");
    let (to, views) = mpsc::channel();
    let worker = Worker::start(&folder.0, move |view| {
        let _ = to.send(serde_json::to_value(view).unwrap());
    })
    .unwrap();
    let ask = |ask: Value| worker.ask(serde_json::from_value::<Ask>(ask).unwrap());
    let until = |done: &dyn Fn(&Value) -> bool| loop {
        let view = views.recv_timeout(Duration::from_secs(20)).unwrap();
        if done(&view) {
            break view;
        }
    };
    ask(json!({"op": "internet", "on": true})).unwrap();
    until(&|v| v["internet"] == json!(true));
    let write =
        json!({"op": "write", "call": "N0CALL", "to": ["K1ABC"], "subject": "Hi", "body": "x"});
    ask(write).unwrap();
    ask(json!({"op": "position", "call": "N0CALL", "lat": 1.5, "lon": -2.0, "comment": ""}))
        .unwrap();
    let view = until(&|v| v["messages"].as_array().is_some_and(|m| m.len() == 2));
    assert_eq!(view["messages"][1]["to"], json!(["QTH"]));
    assert_eq!(view["messages"][1]["state"], json!("waiting"));
    assert!(worker
        .read(2)
        .unwrap()
        .body
        .contains("LATITUDE: 01-30.0000N"));

    let (way, far) = gateway(|far| {
        far.door();
        // It says nothing more until the operator has enough.
        assert!(far.is_over());
    });
    let Way::Internet { server } = way else {
        unreachable!()
    };
    let call = json!({"op": "connect", "way": "internet", "server": server, "call": "N0CALL", "password": "x"});
    ask(call.clone()).unwrap();
    until(&|v| v["doing"]["what"] == json!("logging in"));
    assert!(ask(call).unwrap_err().contains("under way"));
    ask(json!({"op": "stop"})).unwrap();
    let view = until(&|v| v["doing"].is_null() && !v["problem"].is_null());
    assert_eq!(view["problem"], json!("stopped"));
    far.join().unwrap();
}

/// A TNC program with the AGWPE interface, and a gateway behind it.
fn tnc(play: impl FnOnce(&mut Far) + Send + 'static) -> (SocketAddr, JoinHandle<Vec<u8>>) {
    let radio = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = port.local_addr().unwrap();
    let thread = thread::spawn(move || {
        let mut app = port.accept().unwrap().0;
        let mut air = TcpStream::connect(radio.local_addr().unwrap()).unwrap();
        let far = radio.accept().unwrap().0;
        let far = thread::spawn(move || {
            far.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
            play(&mut Far(BufReader::new(far)));
        });
        let answer = |kind: u8, data: &[u8]| {
            let mut frame = vec![0; 36];
            frame[4] = kind;
            frame[8..13].copy_from_slice(b"K1ABC");
            frame[18..24].copy_from_slice(b"N0CALL");
            frame[28..32].copy_from_slice(&(data.len() as u32).to_le_bytes());
            frame.extend(data);
            frame
        };
        let mut back = app.try_clone().unwrap();
        let mut heard = air.try_clone().unwrap();
        let up = std::sync::Arc::new(AtomicBool::new(false));
        let is_up = std::sync::Arc::clone(&up);
        let receive = thread::spawn(move || {
            let mut buffer = [0; 200];
            while !is_up.load(Ordering::SeqCst) {
                thread::sleep(Duration::from_millis(5));
            }
            while let Ok(count @ 1..) = heard.read(&mut buffer) {
                back.write_all(&answer(b'D', &buffer[..count])).unwrap();
            }
        });
        let mut kinds = Vec::new();
        loop {
            let mut head = [0; 36];
            if app.read_exact(&mut head).is_err() {
                break;
            }
            let length = u32::from_le_bytes(head[28..32].try_into().unwrap());
            let mut data = vec![0; length as usize];
            app.read_exact(&mut data).unwrap();
            assert_eq!(&head[8..15], b"N0CALL\0");
            kinds.push(head[4]);
            match head[4] {
                b'X' => app.write_all(&answer(b'X', &[1])).unwrap(),
                b'v' => {
                    assert_eq!(data, b"\x01K1ABD\0\0\0\0\0");
                    let words = b"*** CONNECTED With Station K1ABC\r\0";
                    app.write_all(&answer(b'C', words)).unwrap();
                    up.store(true, Ordering::SeqCst);
                }
                b'D' => air.write_all(&data).unwrap(),
                b'Y' => app.write_all(&answer(b'Y', &[0; 4])).unwrap(),
                b'd' => {
                    app.write_all(&answer(b'd', b"*** DISCONNECTED\r\0"))
                        .unwrap();
                    break;
                }
                other => panic!("frame {other}"),
            }
        }
        let _ = air.shutdown(std::net::Shutdown::Both);
        receive.join().unwrap();
        far.join().unwrap();
        kinds.dedup();
        kinds
    });
    (addr, thread)
}

/// What the gateway does in the two tests by radio.
fn by_radio(far: &mut Far) {
    far.greet();
    let offers = far.offers();
    far.say("FS +\r");
    let (_, data) = far.blocks();
    assert_eq!(data.len(), offers[0].2);
    let one = incoming("ONE", "");
    far.offer(&[("ONE", &one)]);
    assert_eq!(far.line(), "FS +");
    far.send(&one);
    assert_eq!(far.line(), "FF");
    far.say("FF\r");
    assert_eq!(far.line(), "FQ");
}

#[test]
fn a_gateway_is_reached_through_a_packet_tnc() {
    let folder = Folder::new("packet");
    // Without the internet turned on.
    let book = Book::open(&folder.0).unwrap();
    book.write(&draft("By packet")).unwrap();
    let (tnc, thread) = tnc(by_radio);
    let way = Way::Packet {
        tnc,
        port: 0,
        to: "k1abc".into(),
        via: vec!["k1abd".into()],
    };
    let (summary, result) = session(&book, &way);
    result.unwrap();
    assert_eq!((summary.sent, summary.received), (1, 1));
    let kinds = thread.join().unwrap();
    assert_eq!((&kinds[..2], kinds.last()), (&b"Xv"[..], Some(&b'd')));
}

/// The modem's native port, and a gateway behind it.
fn modem(play: impl FnOnce(&mut Far) + Send + 'static) -> (SocketAddr, JoinHandle<Vec<String>>) {
    let radio = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = port.local_addr().unwrap();
    let thread = thread::spawn(move || {
        let mut app = port.accept().unwrap().0;
        let mut air = TcpStream::connect(radio.local_addr().unwrap()).unwrap();
        let far = radio.accept().unwrap().0;
        let far = thread::spawn(move || {
            far.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
            play(&mut Far(BufReader::new(far)));
        });
        let (mut ops, mut total, mut waiting) = (Vec::new(), 0, None);
        for line in BufReader::new(app.try_clone().unwrap()).lines() {
            let Ok(line) = line else { break };
            let ask: Value = serde_json::from_str(&line).unwrap();
            let op = ask["op"].as_str().unwrap().to_string();
            let reply = json!({"reply": op, "id": ask["id"], "call": "N0CALL"});
            writeln!(app, "{reply}").unwrap();
            match op.as_str() {
                "connect" => {
                    assert_eq!(ask["to"], json!("K1ABC"));
                    let up = json!({"event": "connected", "remote": "K1ABC", "caller": true});
                    writeln!(app, "{up}").unwrap();
                    let mut heard = air.try_clone().unwrap();
                    let mut back = app.try_clone().unwrap();
                    waiting = Some(thread::spawn(move || {
                        let mut buffer = [0; 200];
                        while let Ok(count @ 1..) = heard.read(&mut buffer) {
                            let data = STANDARD.encode(&buffer[..count]);
                            let event = json!({"event": "received", "base64": data});
                            writeln!(back, "{event}").unwrap();
                        }
                    }));
                }
                "write" => {
                    let data = STANDARD.decode(ask["base64"].as_str().unwrap()).unwrap();
                    air.write_all(&data).unwrap();
                    total += data.len();
                    writeln!(app, "{}", json!({"event": "acknowledged", "total": total})).unwrap();
                }
                "disconnect" => writeln!(app, "{}", json!({"event": "disconnected"})).unwrap(),
                _ => {}
            }
            ops.push(op);
        }
        let _ = air.shutdown(std::net::Shutdown::Both);
        waiting.unwrap().join().unwrap();
        far.join().unwrap();
        ops.dedup();
        ops
    });
    (addr, thread)
}

#[test]
fn a_gateway_is_reached_through_the_modem() {
    let folder = Folder::new("modem");
    let book = Book::open(&folder.0).unwrap();
    book.write(&draft("By modem")).unwrap();
    let (addr, thread) = modem(by_radio);
    let to = "K1ABC".to_string();
    let (summary, result) = session(&book, &Way::Modem { addr, to });
    result.unwrap();
    assert_eq!((summary.sent, summary.received), (1, 1));
    let ops = thread.join().unwrap();
    assert_eq!(ops, ["hello", "connect", "write", "disconnect"]);
}

/// A program that is stopped when the test ends.
struct Program(std::process::Child);

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Two stations on `FathomModem`'s channel simulator, N0CALL and K1ABC. Needs
/// a built modem:
/// `FATHOMMODEM=/path/to/fathommodem cargo test -p fathomdigital-winlink -- --ignored`
fn channel() -> (Program, SocketAddr, SocketAddr) {
    use std::process::{Command, Stdio};
    let program = std::env::var("FATHOMMODEM").expect("FATHOMMODEM names the modem");
    let words = "serve --sim --call N0CALL --sim-station K1ABC --port 0 --speed 20";
    let mut child = Command::new(program)
        .args(words.split(' '))
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let running = Program(child);
    let mut native = || loop {
        let line = lines.next().expect("the modem started").unwrap();
        if let Some((_, port)) = line.rsplit_once("native ") {
            return SocketAddr::from(([127, 0, 0, 1], port.parse().unwrap()));
        }
    };
    let (near, far) = (native(), native());
    // It may say more, and nobody has to read that.
    thread::spawn(move || lines.for_each(drop));
    (running, near, far)
}

#[test]
#[ignore = "needs a FathomModem program"]
fn two_stations_talk_over_the_simulated_channel() {
    let (near, far) = (Folder::new("caller"), Folder::new("called"));
    let (_running, caller, called) = channel();
    let ours = Book::open(&near.0).unwrap();
    let theirs = Book::open(&far.0).unwrap();
    for n in 0..2 {
        ours.write(&note("N0CALL", &["K1ABC"], &format!("There {n}")))
            .unwrap();
    }
    theirs
        .write(&note("K1ABC", &["N0CALL"], "And back"))
        .unwrap();
    theirs.write(&note("K1ABC", &["K1ABD"], "Not yet")).unwrap();
    let modem = |addr, to: &str| Way::Modem {
        addr,
        to: to.into(),
    };
    let answering = thread::spawn(move || {
        let (stop, way) = (AtomicBool::new(false), modem(called, ""));
        wait(&theirs, &way, "K1ABC", &stop, |_, _, _| {})
    });
    thread::sleep(Duration::from_millis(500));
    let mut plan = plan(&modem(caller, "K1ABC"), account("N0CALL", None), &[]);
    plan.peer = true;
    let (summary, result) = connect(&ours, &plan, &AtomicBool::new(false), |_, _, _| {});
    result.unwrap();
    assert_eq!((summary.sent, summary.received), (2, 1));
    let (summary, result) = answering.join().unwrap();
    result.unwrap();
    assert_eq!((summary.sent, summary.received), (1, 2));
}

#[test]
#[ignore = "needs a FathomModem program"]
fn a_gateway_is_reached_over_the_simulated_channel() {
    let folder = Folder::new("channel");
    let (_running, near, far) = channel();
    let mut link = Link::open(far).unwrap();
    link.ask(json!({"op": "hello"})).unwrap();
    let radio = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut air = TcpStream::connect(radio.local_addr().unwrap()).unwrap();
    let play = radio.accept().unwrap().0;
    let gateway = thread::spawn(move || {
        play.set_read_timeout(Some(Duration::from_secs(60)))
            .unwrap();
        by_radio(&mut Far(BufReader::new(play)));
    });
    let bridge = thread::spawn(move || {
        air.set_read_timeout(Some(Duration::from_millis(5)))
            .unwrap();
        let mut buffer = [0; 1000];
        let mut up = false;
        while !up {
            let event = link.next(Duration::from_secs(60)).unwrap().unwrap();
            up = event["event"] == json!("connected");
        }
        loop {
            match air.read(&mut buffer) {
                Ok(count @ 1..) => {
                    let data = STANDARD.encode(&buffer[..count]);
                    link.ask(json!({"op": "write", "base64": data})).unwrap();
                }
                Ok(0) => break,
                Err(_) => {}
            }
            let Some(event) = link.next(Duration::from_millis(5)).unwrap() else {
                continue;
            };
            match event["event"].as_str() {
                Some("received") => air.write_all(&bytes(&event)).unwrap(),
                Some("disconnected" | "failed") => break,
                _ => {}
            }
        }
    });
    let book = Book::open(&folder.0).unwrap();
    book.write(&draft("Over the channel")).unwrap();
    let to = "K1ABC".to_string();
    let (summary, result) = session(&book, &Way::Modem { addr: near, to });
    result.unwrap();
    assert_eq!((summary.sent, summary.received), (1, 1));
    gateway.join().unwrap();
    bridge.join().unwrap();
}

#[test]
fn the_window_can_name_each_way() {
    let ask = |ask: Value| serde_json::from_value::<Ask>(ask).unwrap();
    let packet = json!({"op": "connect", "call": "N0CALL", "password": "", "way": "packet",
        "tnc": "127.0.0.1:8000", "port": 1, "to": "K1ABC-10", "via": ["K1ABD"]});
    let Ask::Connect(Plan { way, .. }) = ask(packet) else {
        unreachable!()
    };
    let tnc = "127.0.0.1:8000".parse().unwrap();
    let (to, via) = ("K1ABC-10".to_string(), vec!["K1ABD".to_string()]);
    let port = 1;
    assert_eq!(way, Way::Packet { tnc, port, to, via });
    let modem = json!({"op": "connect", "call": "N0CALL", "password": "", "way": "modem",
        "addr": "127.0.0.1:8303", "to": "K1ABC"});
    assert!(matches!(
        ask(modem),
        Ask::Connect(Plan {
            way: Way::Modem { .. },
            peer: false,
            ..
        })
    ));
}

#[test]
fn messages_for_other_calls_are_asked_for_in_the_same_session() {
    let folder = Folder::new("also");
    let book = folder.book();
    let also = [
        account("ocann", Some("FOOBAR")),
        account("K1ABD", None),
        account("n0call", Some("again")),
        account(" ", None),
        account("OCANN", None),
    ];
    let stop = AtomicBool::new(false);
    let own = account("N0CALL", Some("FooBar"));
    let (way, far) = gateway(|far| {
        far.door();
        far.say("[WL2K-5.0-B2FWIHJM$]\r;PQ: 23753528\rCMS>\r");
        // Each with its own answer to the one challenge.
        assert_eq!(far.line(), ";FW: N0CALL OCANN|72768415 K1ABD");
        assert!(far.line().starts_with("[FathomDigital-"));
        assert_eq!(far.line(), ";PR: 95074758");
        far.line();
        assert_eq!(far.line(), "FF");
        far.say("FQ\r");
    });
    connect(&book, &plan(&way, own.clone(), &also), &stop, |_, _, _| {})
        .1
        .unwrap();
    far.join().unwrap();

    let odd = [account("no call", None)];
    let why = connect(&book, &plan(&way, own.clone(), &odd), &stop, |_, _, _| {}).1;
    assert!(why.unwrap_err().contains("no callsign"));
    let ask = json!({"op": "connect", "way": "internet", "call": "N0CALL", "password": "x",
        "also": [{"call": "OCANN", "password": "y"}]});
    let Ask::Connect(Plan { own, also, .. }) = serde_json::from_value(ask).unwrap() else {
        unreachable!()
    };
    assert!(own == account("N0CALL", Some("x")) && also == [account("OCANN", Some("y"))]);
}

/// A TNC program that carries the frames of two stations to each other. It
/// gives back the calls that were connected and hung up.
fn air() -> (SocketAddr, JoinHandle<Vec<String>>) {
    let port = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = port.local_addr().unwrap();
    let (to, came) = mpsc::channel::<(usize, [u8; 36], Vec<u8>)>();
    let thread = thread::spawn(move || {
        let mut apps = Vec::new();
        for at in 0..2 {
            let mut app = port.accept().unwrap().0;
            apps.push(app.try_clone().unwrap());
            let to = to.clone();
            thread::spawn(move || loop {
                let mut head = [0; 36];
                if app.read_exact(&mut head).is_err() {
                    return;
                }
                let mut data = vec![0; u32::from_le_bytes(head[28..32].try_into().unwrap()) as _];
                app.read_exact(&mut data).unwrap();
                to.send((at, head, data)).unwrap();
            });
        }
        drop(to);
        let mut log = Vec::new();
        for (at, mut head, data) in came {
            let text = |from: usize| {
                let bytes = head[from..from + 10].split(|b| *b == 0).next();
                String::from_utf8(bytes.unwrap().to_vec()).unwrap()
            };
            let (from, other) = (text(8), text(18));
            let kind = head[4];
            let mut give = |to: usize, data: &[u8]| {
                head[28..32].copy_from_slice(&(data.len() as u32).to_le_bytes());
                // One write, so that frames can come close together.
                let _ = apps[to].write_all(&[&head[..], data].concat());
            };
            match kind {
                b'X' => give(at, &[1]),
                b'Y' => give(at, &[0; 4]),
                b'C' => {
                    log.push(format!("{from} called {other}"));
                    give(1 - at, b"*** CONNECTED To Station N0CALL\r\0");
                    head[8..28].rotate_left(10);
                    let words = b"*** CONNECTED With Station K1ABC\r\0";
                    head[28..32].copy_from_slice(&(words.len() as u32).to_le_bytes());
                    apps[at].write_all(&[&head[..], words].concat()).unwrap();
                }
                b'D' => give(1 - at, &data),
                b'd' => {
                    log.push(format!("{from} hung up on {other}"));
                    give(1 - at, b"*** DISCONNECTED\r\0");
                    give(at, b"*** DISCONNECTED\r\0");
                }
                kind => panic!("frame {kind}"),
            }
        }
        log
    });
    (addr, thread)
}

fn packet(tnc: SocketAddr, to: &str) -> Way {
    let (to, via) = (to.into(), Vec::new());
    Way::Packet {
        tnc,
        port: 0,
        to,
        via,
    }
}

fn note(call: &str, to: &[&str], subject: &str) -> Draft {
    Draft {
        call: call.into(),
        to: to.iter().map(ToString::to_string).collect(),
        ..draft(subject)
    }
}

#[test]
fn two_stations_give_each_other_only_what_is_for_them() {
    let (near, far) = (Folder::new("near"), Folder::new("far"));
    let (ours, theirs) = (near.0.join("winlink"), far.0.join("winlink"));
    let (ours, theirs) = (Book::open(&ours).unwrap(), Book::open(&theirs).unwrap());
    for (book, call, other) in [(&ours, "N0CALL", "K1ABC"), (&theirs, "K1ABC", "N0CALL")] {
        book.write(&note(call, &["a@example.org"], "For the internet"))
            .unwrap();
        book.write(&note(call, &[other, "K1ABD"], "For two"))
            .unwrap();
        for n in 1..=6 {
            book.write(&note(call, &[other], &format!("{call} {n}")))
                .unwrap();
        }
    }
    let (tnc, air) = air();
    let (say, heard) = mpsc::channel();
    let answering = thread::spawn(move || {
        let stop = AtomicBool::new(false);
        let (summary, result) = wait(&theirs, &packet(tnc, ""), "K1ABC", &stop, |what, _, _| {
            let _ = say.send(what.to_string());
        });
        (theirs, summary, result)
    });
    assert_eq!(heard.recv().unwrap(), "waiting for a call to K1ABC");
    // The TNC has to know its callsign before anybody calls it.
    thread::sleep(Duration::from_millis(300));
    let mut plan = plan(&packet(tnc, "K1ABC"), account("N0CALL-7", None), &[]);
    plan.peer = true;
    let (summary, result) = connect(&ours, &plan, &AtomicBool::new(false), |_, _, _| {});
    result.unwrap();
    assert_eq!((summary.sent, summary.received), (6, 6));
    let (theirs, summary, result) = answering.join().unwrap();
    result.unwrap();
    assert_eq!((summary.sent, summary.received), (6, 6));
    assert_eq!(heard.recv().unwrap(), "N0CALL-7 called");
    for (book, other) in [(&ours, "K1ABC"), (&theirs, "N0CALL-7")] {
        let states = states(book);
        assert_eq!(states[..2], [State::Waiting, State::Waiting]);
        for state in &states[2..8] {
            let State::Delivered { station, .. } = state else {
                panic!("{state:?}")
            };
            assert_eq!(station.as_deref(), Some(other));
        }
        assert_eq!(states.len(), 14);
    }
    let log = air.join().unwrap();
    assert_eq!(log[0], "N0CALL-7 called K1ABC");
}

#[test]
fn waiting_for_a_call_ends_when_it_is_stopped_and_needs_a_radio() {
    let folder = Folder::new("waiting");
    let book = Book::open(&folder.0).unwrap();
    let stop = AtomicBool::new(false);
    let way = Way::Internet { server: None };
    let why = wait(&book, &way, "N0CALL", &stop, |_, _, _| {}).1;
    assert!(why.unwrap_err().contains("by radio"));
    let mut plan = plan(&way, account("N0CALL", None), &[]);
    plan.peer = true;
    let why = connect(&book, &plan, &stop, |_, _, _| {}).1;
    assert!(why.unwrap_err().contains("by radio"));

    let port = TcpListener::bind("127.0.0.1:0").unwrap();
    let way = packet(port.local_addr().unwrap(), "");
    let tnc = thread::spawn(move || {
        let mut app = port.accept().unwrap().0;
        let mut head = [0; 36];
        app.read_exact(&mut head).unwrap();
        let mut answer = head.to_vec();
        answer[28] = 1;
        answer.push(1);
        // And a call on a radio that the operator did not allow.
        let mut call = head.to_vec();
        call[0] = 3;
        call[4] = b'C';
        call[8..18].copy_from_slice(b"K1ABC\0\0\0\0\0");
        app.write_all(&[answer, call].concat()).unwrap();
        app.read_exact(&mut head).unwrap();
        assert_eq!((head[0], head[4], &head[18..23]), (3, b'd', &b"K1ABC"[..]));
        // Nothing else was said.
        assert_eq!(app.read(&mut head).unwrap(), 0);
    });
    let (result, ()) = thread::scope(|scope| {
        let waiting = scope.spawn(|| wait(&book, &way, "N0CALL", &stop, |_, _, _| {}).1);
        thread::sleep(Duration::from_millis(500));
        stop.store(true, Ordering::SeqCst);
        (waiting.join().unwrap(), ())
    });
    assert_eq!(result.unwrap_err(), "stopped");
    tnc.join().unwrap();
}
