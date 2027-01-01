// SPDX-License-Identifier: GPL-2.0-or-later

//! A radio made up after the packets that the connection expects. It cannot
//! show that a real one agrees.

use super::*;
use crate::native::{Model, Options, Port};

const US: &str = "operator";
const SECRET: &str = "not a secret~";

#[derive(Clone, Copy, Default)]
struct Mood {
    /// Takes nobody.
    full: bool,
    /// Loses every third CI-V packet and swaps some others.
    lossy: bool,
    /// Falls silent after the first CI-V question.
    dies: bool,
}

/// What happened at the radio.
#[derive(Default, Debug, PartialEq)]
struct Log {
    opened: bool,
    closed: bool,
    left: bool,
    goodbyes: u32,
    asked_again: u32,
    questions: Vec<Vec<u8>>,
}

/// One socket of the radio.
struct End {
    socket: UdpSocket,
    peer: Option<SocketAddr>,
    ours: u32,
    theirs: u32,
    next: u16,
    sent: Vec<Vec<u8>>,
    answered: bool,
}

impl End {
    fn new(socket: UdpSocket, ours: u32) -> Self {
        socket
            .set_read_timeout(Some(Duration::from_millis(2)))
            .unwrap();
        Self {
            socket,
            peer: None,
            ours,
            theirs: 0,
            next: 1,
            sent: Vec::new(),
            answered: false,
        }
    }

    fn packet(&self, kind: u8, number: u16, body: &[u8]) -> Vec<u8> {
        let mut out = ((16 + body.len()) as u32).to_le_bytes().to_vec();
        out.extend([kind, 0]);
        out.extend(number.to_le_bytes());
        out.extend(self.ours.to_be_bytes());
        out.extend(self.theirs.to_be_bytes());
        out.extend(body);
        out
    }

    fn raw(&self, packet: &[u8]) {
        let _ = self.socket.send_to(packet, self.peer.unwrap());
    }

    fn keep(&mut self, body: &[u8]) -> Vec<u8> {
        let packet = self.packet(0, self.next, body);
        self.next += 1;
        self.sent.push(packet.clone());
        packet
    }

    fn send(&mut self, body: &[u8]) {
        let packet = self.keep(body);
        self.raw(&packet);
    }

    /// A packet that is not of the upkeep.
    fn receive(&mut self, log: &mut Log) -> Option<Vec<u8>> {
        let mut buffer = [0; 2048];
        let (length, from) = self.socket.recv_from(&mut buffer).ok()?;
        let p = buffer[..length].to_vec();
        self.peer = Some(from);
        assert_eq!(p[..4], (length as u32).to_le_bytes());
        match p[4] {
            3 => {
                self.theirs = u32::from_be_bytes(p[8..12].try_into().unwrap());
                self.raw(&self.packet(4, 0, &[]));
            }
            6 => self.raw(&self.packet(6, 1, &[])),
            7 if p[16] == 0 => {
                let mut answer = self.packet(7, sequence(&p), &p[16..]);
                answer[16] = 1;
                self.raw(&answer);
            }
            7 => self.answered = true,
            5 => log.goodbyes += 1,
            1 => {
                let (first, last) = if length == 16 {
                    (sequence(&p), sequence(&p))
                } else {
                    (
                        u16::from_le_bytes([p[16], p[17]]),
                        u16::from_le_bytes([p[18], p[19]]),
                    )
                };
                log.asked_again += 1;
                for n in first..=last {
                    self.raw(&self.sent[usize::from(n) - 1]);
                }
            }
            _ if length > 16 => {
                assert_eq!(p[8..12], self.theirs.to_be_bytes());
                assert_eq!(p[12..16], self.ours.to_be_bytes());
                return Some(p);
            }
            _ => {}
        }
        None
    }
}

fn answer(question: &[u8]) -> Vec<Vec<u8>> {
    let frame = |body: &[u8]| [&[0xfe, 0xfe, 0xe0, 0xa4], body, &[0xfd]].concat();
    match &question[4..question.len() - 1] {
        [0x03] => vec![frame(&[0x03, 0x00, 0x40, 0x07, 0x14, 0x00])],
        [0x04] => vec![frame(&[0x04, 0x01, 0x01])],
        [0x27, 0x10] => vec![frame(&[0x27, 0x10, 1])],
        [0x27, 0x11, 1] => {
            // A whole line in one frame, longer than a byte can count.
            let head = [
                0x27, 0, 0, 1, 1, 1, 0x00, 0x00, 0x00, 0x14, 0x00, 0x00, 0x00, 0x35, 0x14, 0x00, 0,
            ];
            vec![frame(&[0xfb]), frame(&[&head[..], &[80; 475]].concat())]
        }
        _ => vec![frame(&[0xfb])],
    }
}

fn radio(mood: Mood) -> (Login, JoinHandle<Log>) {
    // Two ports in a row.
    let (control, civ) = loop {
        let control = UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = control.local_addr().unwrap().port();
        if let Some(civ) = port
            .checked_add(1)
            .filter(|p| *p < u16::MAX)
            .and_then(|p| UdpSocket::bind(("127.0.0.1", p)).ok())
        {
            break (control, civ);
        }
    };
    let login = Login {
        addr: control.local_addr().unwrap(),
        user: US.into(),
        password: SECRET.into(),
    };
    let radio = thread::spawn(move || {
        let (mut control, mut civ) = (End::new(control, 0x1111), End::new(civ, 0x2222));
        let mut log = Log::default();
        let token = [0, 7, 1, 2, 3, 4];
        let until = Instant::now() + Duration::from_secs(20);
        let mut count = 0;
        let mut held: Option<Vec<u8>> = None;
        while log.goodbyes < 4 && Instant::now() < until {
            if mood.dies && !log.questions.is_empty() {
                break;
            }
            if let Some(p) = control.receive(&mut log) {
                let mut body = vec![0; 48];
                match (p.len(), p[21]) {
                    (128, 0) => {
                        let good = p[64..80] == hidden(US) && p[80..96] == hidden(SECRET);
                        body = vec![0; 80];
                        body[10..16].copy_from_slice(&token);
                        if !good {
                            body[32..36].copy_from_slice(&[0xff, 0xff, 0xff, 0xfe]);
                        }
                        control.send(&body);
                    }
                    (64, what) => {
                        assert_eq!(p[26..32], token);
                        log.left |= what == LEAVE;
                        body[5] = what;
                        control.send(&body);
                        if what == 2 {
                            let mut body = vec![0; 152];
                            body[50..66].copy_from_slice(&[9; 16]);
                            body[66..72].copy_from_slice(b"IC-705");
                            control.send(&body);
                        }
                    }
                    (144, 3) if mood.full => {
                        let mut body = vec![0; 64];
                        body[32..36].copy_from_slice(&[0xff; 4]);
                        control.send(&body);
                    }
                    (144, 3) => {
                        assert_eq!(p[32..48], [9; 16]);
                        assert_eq!(p[64..72], *b"IC-705\0\0");
                        assert_eq!(p[96..112], hidden(US));
                        let port = civ.socket.local_addr().unwrap().port();
                        assert_eq!(p[126..128], port.to_be_bytes());
                        let mut body = vec![0; 128];
                        body[10..16].copy_from_slice(&token);
                        body[80] = 1;
                        control.send(&body);
                    }
                    other => panic!("{other:?}"),
                }
            }
            if let Some(p) = civ.receive(&mut log) {
                if p[16] == 0xc0 {
                    log.opened |= p[21] == 5;
                    log.closed |= p[21] == 0;
                    continue;
                }
                assert_eq!(p[16], 0xc1);
                let question = p[21..].to_vec();
                // An idle packet has its number as well.
                civ.send(&[]);
                for reply in answer(&question) {
                    let [a, b] = (reply.len() as u16).to_le_bytes();
                    let packet = civ.keep(&[&[0xc1, a, b, 0, 0][..], &reply].concat());
                    count += 1;
                    match count % 3 {
                        0 if mood.lossy => {}
                        1 if mood.lossy => held = Some(packet),
                        _ => civ.raw(&packet),
                    }
                }
                civ.send(&[]);
                if let Some(late) = held.take() {
                    civ.raw(&late);
                    // And once more, as the radio does when it is asked twice.
                    civ.raw(&late);
                }
                log.questions.push(question);
            }
            for end in [&control, &civ] {
                if end.peer.is_some() && end.theirs != 0 {
                    end.raw(&end.packet(7, 1, &[0, 1, 2, 3, 4]));
                }
            }
        }
        // Pings go out while the login is not done. They are answered later.
        if log.left && !mood.full {
            assert!(control.answered && civ.answered);
        }
        log
    });
    (login, radio)
}

fn options(login: Login) -> Options {
    Options {
        model: Model::Ic705,
        port: Port::Network(login),
        civ_address: None,
    }
}

#[test]
fn a_radio_on_the_network_is_read_and_given_back() {
    for lossy in [false, true] {
        let (login, radio) = radio(Mood {
            lossy,
            ..Mood::default()
        });
        let mut session = options(login).connect().unwrap();
        for _ in 0..4 {
            assert_eq!(session.frequency_hz().unwrap(), 14_074_000);
            assert_eq!(session.mode().unwrap(), "USB");
        }
        session.start_scope().unwrap();
        let until = Instant::now() + Duration::from_secs(2);
        let sweep = loop {
            assert!(Instant::now() < until);
            if let Some(sweep) = session
                .read_scope(Instant::now() + Duration::from_millis(50))
                .unwrap()
            {
                break sweep;
            }
        };
        assert_eq!((sweep.low_hz, sweep.levels.len()), (14_000_000, 475));
        session.stop_scope().unwrap();
        drop(session);
        let log = radio.join().unwrap();
        assert!(log.opened && log.closed && log.left, "{log:?}");
        assert_eq!(log.goodbyes, 4);
        assert_eq!(log.asked_again > 0, lossy, "{log:?}");
        // Nothing that keys: no CI-V 1C, and no sound.
        assert!(log.questions.iter().all(|q| q[4] != 0x1c));
    }
}

#[test]
fn a_wrong_password_and_a_radio_in_use_are_told() {
    let (mut login, _radio) = radio(Mood::default());
    login.password = "wrong".into();
    let err = options(login).connect().err().unwrap();
    assert_eq!(err.kind(), ErrorKind::PermissionDenied);
    let (login, _radio) = radio(Mood {
        full: true,
        ..Mood::default()
    });
    let err = options(login).connect().err().unwrap();
    assert!(err.to_string().contains("another program"), "{err}");
}

#[test]
fn a_radio_that_goes_away_is_noticed() {
    let (login, radio) = radio(Mood {
        dies: true,
        ..Mood::default()
    });
    let mut session = options(login).connect().unwrap();
    let _ = session.frequency_hz();
    radio.join().unwrap();
    let until = Instant::now() + SILENCE * 2;
    while session.frequency_hz().err().unwrap().kind() != ErrorKind::NotConnected {
        assert!(Instant::now() < until);
    }
}

#[test]
fn only_a_private_address_and_a_login_that_fits_are_taken() {
    let login = |addr: &str, user: &str, password: &str| {
        Login {
            addr: addr.parse().unwrap(),
            user: user.into(),
            password: password.into(),
        }
        .validate()
    };
    login("192.168.1.20:50001", "a", "0123456789abcdef").unwrap();
    for (addr, user, password) in [
        ("198.51.100.7:50001", "a", "b"),
        ("[fd00::1]:50001", "a", "b"),
        ("192.168.1.20:0", "a", "b"),
        ("192.168.1.20:50001", "", "b"),
        ("192.168.1.20:50001", "a", "0123456789abcdefg"),
        ("192.168.1.20:50001", "a", "é"),
    ] {
        assert!(login(addr, user, password).is_err(), "{addr} {user}");
    }
    let shown = format!(
        "{:?}",
        options(Login {
            addr: "192.168.1.20:50001".parse().unwrap(),
            user: US.into(),
            password: SECRET.into(),
        })
    );
    assert!(!shown.contains(SECRET) && !shown.contains(US));
}

#[test]
fn packets_are_put_in_order_and_a_lost_one_is_left_out() {
    let now = Instant::now();
    let mut order = Order::default();
    let put = |order: &mut Order, n: u16| order.put(n, n.to_le_bytes().to_vec());
    let take = |order: &mut Order, at| order.take(at).map(|d| u16::from_le_bytes([d[0], d[1]]));
    // The numbers start anew after 65535.
    put(&mut order, 65534);
    put(&mut order, 1);
    put(&mut order, 0);
    put(&mut order, 1);
    assert_eq!(take(&mut order, now), Some(65534));
    assert_eq!(take(&mut order, now), None);
    assert_eq!(order.missing(), Some((65535, 65535)));
    assert_eq!(order.missing(), None);
    put(&mut order, 65535);
    for n in [65535, 0, 1] {
        assert_eq!(take(&mut order, now), Some(n));
    }
    // Too late.
    put(&mut order, 0);
    assert_eq!(take(&mut order, now), None);
    put(&mut order, 4);
    assert_eq!(take(&mut order, now), None);
    assert_eq!(order.missing(), Some((2, 3)));
    assert_eq!(take(&mut order, now + GAP), Some(4));
}
