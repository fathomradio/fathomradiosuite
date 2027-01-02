// SPDX-License-Identifier: GPL-2.0-or-later

//! Clients on the TCP ports of two stations that share a simulated
//! channel. No radio is involved.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use fathommodem_hostif::kiss;
use fathommodem_hostif::server::{start, Server, ServerConfig, StationSetup};
use fathommodem_hostif::EngineConfig;
use fathommodem_link::Callsign;
use fathommodem_sim::ChannelConfig;

fn server() -> Server {
    let mut channel = ChannelConfig::clean(fathommodem_phy::AUDIO_RATE);
    channel.snr_db = Some(20.0);
    let station = |call: &str| StationSetup {
        engine: EngineConfig::new(Callsign::new(call).unwrap()),
        signing_key: None,
        base_port: 0,
    };
    let mut config = ServerConfig::new(station("N0CALL").engine, 0, channel);
    config.stations = vec![station("N0CALL"), station("K1AMXT")];
    config.speed = 40.0;
    start(config).unwrap()
}

struct Client {
    stream: TcpStream,
    got: Vec<u8>,
}

impl Client {
    fn new(addr: SocketAddr) -> Self {
        let stream = TcpStream::connect(addr).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_millis(50)))
            .unwrap();
        Self {
            stream,
            got: Vec::new(),
        }
    }

    fn send(&mut self, bytes: &[u8]) {
        self.stream.write_all(bytes).unwrap();
    }

    /// Read until `done` holds for what arrived so far.
    fn until(&mut self, what: &str, done: impl Fn(&[u8]) -> bool) -> String {
        let deadline = Instant::now() + Duration::from_secs(60);
        let mut buf = [0u8; 4096];
        while !done(&self.got) {
            assert!(
                Instant::now() < deadline,
                "waited for {what}; got {:?}",
                String::from_utf8_lossy(&self.got)
            );
            if let Ok(n) = self.stream.read(&mut buf) {
                assert!(n > 0, "closed while waiting for {what}");
                self.got.extend_from_slice(&buf[..n]);
            }
        }
        String::from_utf8_lossy(&self.got).into_owned()
    }

    /// Read what is left until the server closes the connection.
    fn read_rest(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut buf = [0u8; 4096];
        while Instant::now() < deadline {
            match self.stream.read(&mut buf) {
                Ok(0) => return,
                Ok(n) => self.got.extend_from_slice(&buf[..n]),
                Err(_) => {}
            }
        }
        panic!("still open");
    }

    fn until_text(&mut self, text: &str) -> String {
        let needle = text.as_bytes().to_vec();
        self.until(text, move |got| {
            got.windows(needle.len()).any(|w| w == needle)
        })
    }
}

#[test]
fn native_clients_exchange_datagrams() {
    let server = server();
    let ports = server.ports().to_vec();
    let mut a = Client::new(ports[0].native);
    let mut b = Client::new(ports[1].native);
    a.send(b"{\"op\":\"hello\",\"id\":1}\n");
    a.until_text("\"call\":\"N0CALL\"");
    // Make sure the other client is registered before anything is sent.
    b.send(b"{\"op\":\"status\"}\n");
    b.until_text("\"reply\":\"status\"");
    a.send(b"{\"op\":\"datagram\",\"id\":\"m1\",\"to\":\"K1AMXT\",\"text\":\"e2e4\"}\n");
    a.until_text("{\"event\":\"sent\",\"id\":\"m1\"}");
    let text = b.until_text("\"event\":\"datagram\"");
    assert!(
        text.contains(r#""from":"N0CALL","to":"K1AMXT","port":0,"text":"e2e4""#),
        "{text}"
    );
    a.send(b"{\"op\":\"fly\",\"id\":2}\n");
    a.until_text("{\"reply\":\"error\",\"id\":2,\"error\":\"unknown op\"}");
    server.shutdown();
}

#[test]
fn command_and_data_ports_carry_a_two_way_session() {
    let server = server();
    let ports = server.ports().to_vec();
    let mut a_cmd = Client::new(ports[0].command);
    let mut a_data = Client::new(ports[0].data);
    let mut b_cmd = Client::new(ports[1].command);
    let mut b_data = Client::new(ports[1].data);
    b_cmd.send(b"MYCALL\r");
    b_cmd.until_text("MYCALL K1AMXT\r");
    b_data.send(b"");
    a_cmd.send(b"VERSION\r");
    a_cmd.until_text("VERSION ");
    let message: Vec<u8> = (0..1500u32).map(|i| (i % 251) as u8).collect();
    a_data.send(&message);
    a_cmd.until_text("BUFFER 1500\r");
    a_cmd.send(b"CONNECT K1AMXT\r");
    a_cmd.until_text("PENDING\r");
    let expect = message.clone();
    b_data.until("the data", move |got| got == expect.as_slice());
    let text = a_cmd.until_text("DELIVERED 1500\r");
    assert!(text.contains("CONNECTED K1AMXT 2300\r"), "{text}");
    // The called station answers in the same session, as a mail
    // client would, and the calling one reads the answer.
    let answer: Vec<u8> = (0..900u32).map(|i| (i * 7 % 256) as u8).collect();
    b_data.send(&answer);
    let expect = answer.clone();
    a_data.until("the answer", move |got| got == expect.as_slice());
    let text = b_cmd.until_text("DELIVERED 900\r");
    assert!(text.contains("CONNECTED N0CALL 2300\r"), "{text}");
    assert!(text.contains("TURN SEND\r"), "{text}");
    // A second message from the caller follows on in the same session.
    a_data.send(b"one more");
    let expect: Vec<u8> = message.iter().chain(b"one more").copied().collect();
    b_data.until("the second message", move |got| got == expect.as_slice());
    a_cmd.send(b"DISCONNECT\r");
    let text = a_cmd.until_text("DISCONNECTED\r");
    assert!(text.contains("DISCONNECTING\r"), "{text}");
    assert!(text.contains("TURN RECEIVE\r"), "{text}");
    assert!(text.contains("DELIVERED 1508\r"), "{text}");
    assert!(text.contains("BUFFER 0\r"), "{text}");
    b_cmd.until_text("DISCONNECTED\r");
    a_cmd.send(b"STATE\r");
    a_cmd.until_text("STATE IDLE\r");
    a_cmd.send(b"WHAT\r");
    a_cmd.until_text("FAULT unknown command\r");
    server.shutdown();
}

#[test]
fn kiss_frames_cross_as_datagrams() {
    let server = server();
    let ports = server.ports().to_vec();
    let mut a = Client::new(ports[0].kiss);
    let mut b = Client::new(ports[1].kiss);
    // Make sure both clients are registered.
    let mut probe = Client::new(ports[1].native);
    probe.send(b"{\"op\":\"status\"}\n");
    probe.until_text("\"reply\":\"status\"");
    let payload = vec![1, kiss::FEND, 2, kiss::FESC, 3];
    let mut wire = Vec::new();
    kiss::Frame::data(payload.clone()).encode(&mut wire);
    a.send(&wire);
    let expect = wire.clone();
    b.until("a KISS frame", move |got| got == expect.as_slice());
    let mut frames = Vec::new();
    kiss::Decoder::new().push(&b.got, &mut frames);
    assert_eq!(frames, [kiss::Frame::data(payload)]);
    server.shutdown();
}

#[test]
fn only_clients_that_ask_get_transfer_reports() {
    let server = server();
    let ports = server.ports().to_vec();
    let mut asks = Client::new(ports[0].native);
    let mut quiet = Client::new(ports[0].native);
    let mut far = Client::new(ports[1].native);
    asks.send(b"{\"op\":\"transfers\",\"on\":true,\"id\":1}\n");
    asks.until_text("{\"reply\":\"transfers\",\"id\":1,\"on\":true}");
    far.send(b"{\"op\":\"transfers\",\"on\":true}\n");
    far.until_text("\"reply\":\"transfers\"");
    quiet.send(b"{\"op\":\"status\"}\n");
    quiet.until_text("\"reply\":\"status\"");

    asks.send(b"{\"op\":\"broadcast\",\"id\":\"f\",\"name\":\"net.txt\",\"text\":\"net at 1900\",\"compress\":false}\n");
    let text = asks.until_text("\"state\":\"sent\"");
    assert!(
        text.contains("\"event\":\"transfer\",\"schema\":2,"),
        "{text}"
    );
    // Each report is stamped with the wall clock when it was passed on.
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    for report in text
        .lines()
        .filter(|l| l.contains("\"event\":\"transfer\""))
    {
        let utc: u64 = report
            .split("\"utc_ms\":")
            .nth(1)
            .and_then(|rest| rest.trim_end_matches('}').split(',').next())
            .and_then(|v| v.parse().ok())
            .unwrap_or_else(|| panic!("no utc_ms in {report}"));
        assert!(utc <= now_ms && now_ms - utc < 120_000, "{report}");
    }
    assert!(text.contains("\"state\":\"queued\""), "{text}");
    let text = far.until_text("\"state\":\"verified\"");
    assert!(text.contains("\"peer\":\"N0CALL\""), "{text}");
    let text = far.until_text("\"event\":\"file\"");
    let reports: Vec<&str> = text
        .lines()
        .filter(|l| l.contains("\"transfer\""))
        .collect();
    assert!(
        reports.iter().all(|l| !l.contains("net at 1900")),
        "{reports:?}"
    );

    // The client that did not ask sees the broadcast end as before, and
    // no transfer reports.
    let text = quiet.until_text("{\"event\":\"sent\"");
    assert!(!text.contains("\"event\":\"transfer\""), "{text}");
    server.shutdown();
}

#[test]
fn transfers_go_on_when_observers_disconnect() {
    // The client that asked for the broadcast, and one other observer,
    // drop off mid-transfer. The broadcast still goes out and is
    // verified at the other station, the remaining observers keep their
    // reports, and a client that arrives later gets reports from then on.
    let server = server();
    let ports = server.ports().to_vec();
    let mut asker = Client::new(ports[0].native);
    let mut leaver = Client::new(ports[0].native);
    let mut stays = Client::new(ports[0].native);
    let mut far = Client::new(ports[1].native);
    for (client, id) in [
        (&mut asker, 1),
        (&mut leaver, 2),
        (&mut stays, 3),
        (&mut far, 4),
    ] {
        client.send(format!("{{\"op\":\"transfers\",\"on\":true,\"id\":{id}}}\n").as_bytes());
        client.until_text(&format!(
            "{{\"reply\":\"transfers\",\"id\":{id},\"on\":true}}"
        ));
    }

    // Several kilobytes take several overs, so the observers leave while
    // it is on the air.
    let bulletin = "net news for the week, all welcome. ".repeat(120);
    asker.send(
        format!(
            "{{\"op\":\"broadcast\",\"id\":\"f\",\"name\":\"net.txt\",\"text\":\"{bulletin}\",\"compress\":false}}\n"
        )
        .as_bytes(),
    );
    asker.until_text("\"state\":\"queued\"");
    leaver.until_text("\"state\":\"transmitting\"");
    drop(asker);
    drop(leaver);

    let mut late = Client::new(ports[0].native);
    late.send(b"{\"op\":\"transfers\",\"on\":true,\"id\":5}\n");
    late.until_text("{\"reply\":\"transfers\",\"id\":5,\"on\":true}");

    let text = stays.until_text("\"state\":\"sent\"");
    assert!(text.contains("\"state\":\"queued\""), "{text}");
    far.until_text("\"state\":\"verified\"");
    far.until_text("\"event\":\"file\"");
    // The first broadcast may be over by the time it asked, so it hears of
    // another one.
    let first = text
        .lines()
        .find(|line| line.contains("\"state\":\"queued\""))
        .and_then(|line| line.split("\"transfer\":").nth(1)?.split(',').next())
        .unwrap();
    stays.send(
        b"{\"op\":\"broadcast\",\"id\":\"g\",\"name\":\"more.txt\",\"text\":\"73\",\"compress\":false}\n",
    );
    let text = late.until("the second broadcast", |got| {
        String::from_utf8_lossy(got)
            .lines()
            .any(|line| !line.contains(first) && line.contains("\"state\":\"sent\""))
    });
    assert!(
        !text
            .lines()
            .any(|line| line.contains(first) && line.contains("\"state\":\"queued\"")),
        "only reports from after it asked: {text}"
    );

    // The station still answers.
    let mut after = Client::new(ports[0].native);
    after.send(b"{\"op\":\"status\",\"id\":6}\n");
    after.until_text("\"reply\":\"status\"");
    server.shutdown();
}

#[test]
fn a_session_is_reported_queued_before_it_connects() {
    let server = server();
    let ports = server.ports().to_vec();
    let mut near = Client::new(ports[0].native);
    near.send(b"{\"op\":\"transfers\",\"on\":true,\"id\":1}\n");
    near.until_text("{\"reply\":\"transfers\",\"id\":1,\"on\":true}");
    near.send(b"{\"op\":\"send\",\"id\":2,\"to\":\"K1AMXT\",\"text\":\"hello\"}\n");
    let text = near.until_text("\"state\":\"delivered\"");
    let states: Vec<&str> = text
        .lines()
        .filter(|l| l.contains("\"transfer\":\"s1-tx\""))
        .filter_map(|l| l.split("\"state\":\"").nth(1))
        .filter_map(|rest| rest.split('"').next())
        .collect();
    assert_eq!(states.first(), Some(&"queued"), "{text}");
    assert_eq!(states.last(), Some(&"delivered"), "{text}");
    server.shutdown();
}

#[test]
fn broadcasts_are_signed_when_there_is_a_key_and_clients_can_choose() {
    use fathommodem_broadcast::SigningKey;
    let key = SigningKey::from_seed(&[0x5a; 32]);
    let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let public = hex(&key.public_key());
    let mut channel = ChannelConfig::clean(fathommodem_phy::AUDIO_RATE);
    channel.snr_db = Some(20.0);
    let station = |call: &str, signing_key| StationSetup {
        engine: EngineConfig::new(Callsign::new(call).unwrap()),
        signing_key,
        base_port: 0,
    };
    let mut config = ServerConfig::new(station("N0CALL", None).engine, 0, channel);
    config.stations = vec![station("N0CALL", Some(key)), station("K1AMXT", None)];
    let list = format!("{public} Net control\n");
    config.known_keys = Some(fathommodem_hostif::KnownKeys::parse(&list).unwrap());
    config.speed = 40.0;
    let server = start(config).unwrap();
    let ports = server.ports().to_vec();
    let mut a = Client::new(ports[0].native);
    let mut a_cmd = Client::new(ports[0].command);
    let mut a_data = Client::new(ports[0].data);
    let mut b = Client::new(ports[1].native);
    a.send(b"{\"op\":\"hello\"}\n");
    a.until_text(&format!("\"public_key\":\"{public}\""));
    b.send(b"{\"op\":\"hello\"}\n");
    let text = b.until_text("\"max_send\"");
    assert!(!text.contains("public_key"), "{text}");
    // A station without a key cannot be asked to sign.
    b.send(b"{\"op\":\"broadcast\",\"id\":1,\"name\":\"a\",\"text\":\"x\",\"sign\":true}\n");
    b.until_text("{\"reply\":\"error\",\"id\":1,\"error\":\"no signing key\"}");
    a.send(b"{\"op\":\"broadcast\",\"name\":\"one\",\"text\":\"x\"}\n");
    a.send(b"{\"op\":\"broadcast\",\"name\":\"two\",\"text\":\"x\",\"sign\":false}\n");
    a.send(b"{\"op\":\"broadcast\",\"name\":\"three\",\"text\":\"x\",\"sign\":true}\n");
    b.until_text("\"name\":\"three\"");
    // The command port signs too.
    a_data.send(b"net at 1900");
    a_cmd.until_text("BUFFER 11\r");
    a_cmd.send(b"BROADCAST four\r");
    b.until_text("\"name\":\"four\"");
    let text = b.until("the last line", |got| got.ends_with(b"\n"));
    let signature = |name: &str| {
        text.lines()
            .find(|l| l.contains(&format!("\"name\":\"{name}\"")))
            .and_then(|l| l.split("\"signature\":\"").nth(1))
            .and_then(|l| l.split('"').next())
            .unwrap()
            .to_string()
    };
    let valid = format!("valid {public}");
    assert_eq!(signature("one"), valid);
    let named = "\"known_key\":true,\"signer\":\"Net control\"";
    // Every signed file is named and the unsigned one is not.
    assert_eq!(text.matches(named).count(), 3, "{text}");
    assert_eq!(text.matches("known_key").count(), 3, "{text}");
    assert_eq!(signature("two"), "unsigned");
    assert_eq!(signature("three"), valid);
    assert_eq!(signature("four"), valid);
    // The secret half never reaches a client.
    let secret = hex(&[0x5a; 32]);
    for client in [&a, &a_cmd, &b] {
        assert!(!String::from_utf8_lossy(&client.got).contains(&secret));
    }
    server.shutdown();
}

#[test]
fn only_clients_that_ask_hear_when_the_channel_is_busy() {
    let mut channel = ChannelConfig::clean(fathommodem_phy::AUDIO_RATE);
    channel.snr_db = Some(20.0);
    let station = |call: &str| StationSetup {
        engine: EngineConfig::new(Callsign::new(call).unwrap()),
        signing_key: None,
        base_port: 0,
    };
    let mut config = ServerConfig::new(station("N0CALL").engine, 0, channel);
    config.stations = vec![station("N0CALL"), station("K1AMXT")];
    // Slow enough for an over of a few seconds to be seen on the air.
    config.speed = 8.0;
    let server = start(config).unwrap();
    let ports = server.ports().to_vec();
    let mut near = Client::new(ports[0].native);
    let mut far = Client::new(ports[1].native);
    let mut quiet = Client::new(ports[1].native);
    for client in [&mut near, &mut far] {
        client.send(b"{\"op\":\"monitor\",\"on\":true,\"id\":1}\n");
        client.until_text("{\"reply\":\"monitor\",\"id\":1,\"on\":true,\"busy\":false}");
    }
    quiet.send(b"{\"op\":\"status\"}\n");
    quiet.until_text("\"reply\":\"status\"");
    let text = "net at 1900 ".repeat(60);
    let request =
        format!("{{\"op\":\"broadcast\",\"name\":\"a\",\"compress\":false,\"text\":\"{text}\"}}\n");
    near.send(request.as_bytes());
    far.until_text("{\"event\":\"busy\",\"busy\":true}");
    far.until_text("{\"event\":\"busy\",\"busy\":false}");
    quiet.until_text("\"event\":\"file\"");
    near.until_text("\"event\":\"sent\"");
    // A station's own over is not another signal, a simulated station has no
    // sound card, and a client that did not ask hears nothing of this.
    for client in [&near, &quiet] {
        let got = String::from_utf8_lossy(&client.got);
        assert!(!got.contains("\"event\":\"busy\""), "{got}");
        assert!(!got.contains("\"level\""), "{got}");
    }
    // After asking for no more, there is no more.
    far.send(b"{\"op\":\"monitor\",\"on\":false}\n");
    far.until_text("{\"reply\":\"monitor\",\"on\":false}");
    let before = String::from_utf8_lossy(&far.got)
        .matches("\"event\":\"busy\"")
        .count();
    near.send(b"{\"op\":\"broadcast\",\"name\":\"b\",\"text\":\"x\"}\n");
    far.until_text("\"name\":\"b\"");
    let after = String::from_utf8_lossy(&far.got)
        .matches("\"event\":\"busy\"")
        .count();
    assert_eq!(before, after);
    server.shutdown();
}

/// Two stations whose unfinished broadcasts are kept in `dir`.
fn keeping(dir: &std::path::Path) -> Server {
    let mut channel = ChannelConfig::clean(fathommodem_phy::AUDIO_RATE);
    channel.snr_db = Some(20.0);
    let station = |call: &str| StationSetup {
        engine: EngineConfig::new(Callsign::new(call).unwrap()),
        signing_key: None,
        base_port: 0,
    };
    let mut config = ServerConfig::new(station("N0CALL").engine, 0, channel);
    config.stations = vec![station("N0CALL"), station("K1AMXT")];
    config.speed = 40.0;
    config.save_broadcasts = Some(dir.to_path_buf());
    start(config).unwrap()
}

fn saved_in(dir: &std::path::Path) -> Vec<(u32, usize)> {
    std::fs::read(dir.join("K1AMXT.fmrc")).map_or(Vec::new(), |bytes| {
        let saved = fathommodem_broadcast::Checkpoint::parse(&bytes).unwrap();
        saved.files().collect()
    })
}

#[test]
fn an_unfinished_broadcast_waits_for_a_decision_after_a_restart() {
    let dir = std::env::temp_dir().join(format!("fathommodem-saved-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut seed = 1u32;
    let noise: String = std::iter::repeat_with(|| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        char::from(b'a' + (seed >> 24) as u8 % 26)
    })
    .take(24_000)
    .collect();
    let request = format!(
        "{{\"op\":\"broadcast\",\"name\":\"plan\",\"compress\":false,\"text\":\"{noise}\"}}\n"
    );

    // Stop both stations when one has heard part of the file.
    let server = keeping(&dir);
    let ports = server.ports().to_vec();
    let mut near = Client::new(ports[0].native);
    near.send(request.as_bytes());
    let deadline = Instant::now() + Duration::from_secs(60);
    while saved_in(&dir).is_empty() {
        assert!(Instant::now() < deadline, "nothing was saved");
        std::thread::sleep(Duration::from_millis(20));
    }
    server.shutdown();
    let left = saved_in(&dir);
    assert_eq!(left.len(), 1);
    let (id, packets) = (format!("b{:08x}", left[0].0), left[0].1);

    // Another restart changes nothing: it still waits.
    keeping(&dir).shutdown();
    assert_eq!(saved_in(&dir), left);

    let server = keeping(&dir);
    let ports = server.ports().to_vec();
    let mut far = Client::new(ports[1].native);
    let mut near = Client::new(ports[0].native);
    far.send(b"{\"op\":\"saved\",\"id\":1}\n");
    far.until_text(&format!(
        "{{\"reply\":\"saved\",\"id\":1,\"kept\":true,\"transfers\":[{{\"transfer\":\"{id}\",\"packets\":{packets}}}]}}"
    ));
    // A wrong or malformed ID never means all of them.
    far.send(b"{\"op\":\"discard\",\"id\":2,\"transfer\":\"b00000000\"}\n");
    far.until_text("{\"reply\":\"error\",\"id\":2,\"error\":\"no such saved broadcast\"}");
    far.send(b"{\"op\":\"discard\",\"id\":3,\"transfer\":7}\n");
    far.until_text("\"id\":3,\"error\":\"transfer must be a transfer ID\"");

    // Resuming works once. A second request finds nothing left to resume.
    let resume = format!("{{\"op\":\"resume\",\"id\":4,\"transfer\":\"{id}\"}}\n");
    far.send(resume.as_bytes());
    far.until_text("{\"reply\":\"resume\",\"id\":4,\"transfers\":1}");
    far.send(b"{\"op\":\"resume\",\"id\":5}\n");
    far.until_text("\"id\":5,\"error\":\"no such saved broadcast\"");
    // The rest arrives, and one whole file is reported.
    near.send(request.as_bytes());
    far.until_text("\"event\":\"file\"");
    let text = far.until("the last line", |got| got.ends_with(b"\n"));
    assert_eq!(text.matches("\"event\":\"file\"").count(), 1);
    assert!(text.contains(&noise), "the file changed");
    server.shutdown();
    assert!(saved_in(&dir).is_empty(), "a finished file is still saved");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn saved_broadcasts_can_be_discarded_and_a_damaged_file_is_set_aside() {
    use fathommodem_broadcast::{build, BuildOptions, Checkpoint, Receiver, Sender};

    let dir = std::env::temp_dir().join(format!("fathommodem-discard-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("K1AMXT.fmrc");
    let mut receiver = Receiver::new();
    for contents in [[1u8; 3000], [2; 3000]] {
        let options = BuildOptions {
            compress: false,
            ..BuildOptions::default()
        };
        let file = build(&contents, "plan", "N0CALL", options).unwrap();
        let mut sender = Sender::new(&file, 144).unwrap();
        let mut packet = Vec::new();
        sender.data_packet(0, &mut packet);
        receiver.push(&packet).unwrap();
    }
    std::fs::write(&path, receiver.checkpoint()).unwrap();
    let ids: Vec<u32> = saved_in(&dir).iter().map(|(id, _)| *id).collect();
    assert_eq!(ids.len(), 2);

    let server = keeping(&dir);
    let mut client = Client::new(server.ports()[1].native);
    let one = format!(
        "{{\"op\":\"discard\",\"id\":1,\"transfer\":\"b{:08x}\"}}\n",
        ids[0]
    );
    client.send(one.as_bytes());
    client.until_text("{\"reply\":\"discard\",\"id\":1,\"transfers\":1}");
    server.shutdown();
    assert_eq!(saved_in(&dir), [(ids[1], 1)]);

    let server = keeping(&dir);
    let mut client = Client::new(server.ports()[1].native);
    client.send(b"{\"op\":\"discard\",\"id\":2}\n");
    client.until_text("{\"reply\":\"discard\",\"id\":2,\"transfers\":1}");
    client.send(b"{\"op\":\"saved\",\"id\":3}\n");
    client.until_text("\"id\":3,\"kept\":true,\"transfers\":[]");
    server.shutdown();
    assert_eq!(
        std::fs::read(&path).unwrap(),
        Checkpoint::default().to_bytes()
    );

    std::fs::write(&path, b"FMRC and then nonsense").unwrap();
    keeping(&dir).shutdown();
    assert!(!path.exists());
    assert_eq!(
        std::fs::read(dir.join("K1AMXT.damaged")).unwrap(),
        b"FMRC and then nonsense"
    );
    std::fs::remove_dir_all(&dir).unwrap();

    // A station that keeps nothing says so.
    let server = self::server();
    let mut client = Client::new(server.ports()[1].native);
    client.send(b"{\"op\":\"saved\"}\n");
    client.until_text("{\"reply\":\"saved\",\"kept\":false}");
    client.send(b"{\"op\":\"resume\"}\n");
    client.until_text("does not keep unfinished broadcasts");
    server.shutdown();
}

/// Two stations whose sessions are kept in `dir`, over a channel at
/// `snr_db`.
fn keeping_sessions(dir: &std::path::Path, snr_db: f64, speed: f64) -> Server {
    let mut channel = ChannelConfig::clean(fathommodem_phy::AUDIO_RATE);
    channel.snr_db = Some(snr_db);
    let station = |call: &str| {
        let mut engine = EngineConfig::new(Callsign::new(call).unwrap());
        engine.station.resumable = true;
        StationSetup {
            engine,
            signing_key: None,
            base_port: 0,
        }
    };
    let mut config = ServerConfig::new(station("N0CALL").engine, 0, channel);
    config.stations = vec![station("N0CALL"), station("K1AMXT")];
    config.speed = speed;
    config.save_sessions = Some(dir.to_path_buf());
    start(config).unwrap()
}

/// The text of every `received` event in `got`.
fn received_text(got: &str) -> String {
    got.lines()
        .filter(|l| l.starts_with("{\"event\":\"received\""))
        .map(|l| {
            let text = l.split("\"text\":\"").nth(1).unwrap();
            text.split('"').next().unwrap().to_string()
        })
        .collect()
}

#[test]
fn a_session_goes_on_after_the_programs_restart() {
    let dir = std::env::temp_dir().join(format!("fathommodem-sessions-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    // Letters at random, which hardly compress.
    let mut seed = 5u32;
    let log: String = std::iter::repeat_with(|| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        char::from(b'a' + (seed >> 24) as u8 % 26)
    })
    .take(30_000)
    .collect();

    // Slow enough that a busy computer stops it before all of it is over.
    let server = keeping_sessions(&dir, 20.0, 10.0);
    let ports = server.ports().to_vec();
    let mut near = Client::new(ports[0].native);
    let mut far = Client::new(ports[1].native);
    near.send(
        format!("{{\"op\":\"connect\",\"id\":1,\"to\":\"K1AMXT\",\"resumable\":true,\"text\":\"{log}\"}}\n")
            .as_bytes(),
    );
    let reply = near.until("the reply", |got| got.ends_with(b"\"}\n"));
    let session = reply.split("\"session\":\"").nth(1).unwrap();
    let session = session.split('"').next().unwrap().to_string();
    assert!(session.starts_with("K1AMXT-"), "{session}");
    // Stop while the other station has some of it.
    far.until("two parts", |got| {
        String::from_utf8_lossy(got).matches("\"received\"").count() >= 2 && got.ends_with(b"\n")
    });
    server.shutdown();
    far.read_rest();
    let first = received_text(&String::from_utf8_lossy(&far.got));
    assert!(!first.is_empty() && first.len() < log.len());

    // Started again, each lists it and does nothing.
    let server = keeping_sessions(&dir, 20.0, 40.0);
    let ports = server.ports().to_vec();
    let mut near = Client::new(ports[0].native);
    let mut far = Client::new(ports[1].native);
    near.send(b"{\"op\":\"saved\",\"id\":2}\n");
    let listed = near.until_text("\"waiting\":");
    assert!(
        listed.contains(&format!(
            "{{\"reply\":\"saved\",\"id\":2,\"kept\":false,\"sessions\":[{{\"session\":\"{session}\",\"peer\":\"K1AMXT\""
        )),
        "{listed}"
    );
    far.send(b"{\"op\":\"saved\"}\n");
    far.until_text(&format!("\"received\":{},\"waiting\":0}}]", first.len()));
    // Another ID, or one that is not text, is refused.
    for bad in ["\"K1AMXT-0000000000000001\"", "7"] {
        near.send(format!("{{\"op\":\"resume\",\"session\":{bad}}}\n").as_bytes());
    }
    near.until_text("no such saved session");
    near.until_text("session must be a session ID");

    near.send(format!("{{\"op\":\"resume\",\"id\":3,\"session\":\"{session}\"}}\n").as_bytes());
    near.until_text("\"event\":\"resumed\"");
    near.until_text("\"event\":\"delivered\",\"id\":3");
    near.send(b"{\"op\":\"disconnect\"}\n");
    near.until_text("\"event\":\"disconnected\"");
    far.until_text("\"event\":\"disconnected\"");
    let got = String::from_utf8_lossy(&far.got).into_owned();
    assert!(got.contains(&format!("\"received\":{}}}", first.len())));
    assert!(first + &received_text(&got) == log, "the data changed");
    far.send(b"{\"op\":\"saved\",\"id\":4}\n");
    far.until_text("\"id\":4,\"kept\":false,\"sessions\":[]");
    server.shutdown();
    for call in ["N0CALL", "K1AMXT"] {
        let left = std::fs::read(dir.join(format!("{call}.fmrs"))).unwrap();
        assert!(left.is_empty(), "a finished session is still saved");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_dropped_session_stays_until_it_is_discarded() {
    let dir = std::env::temp_dir().join(format!("fathommodem-dropped-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let server = keeping_sessions(&dir, 20.0, 40.0);
    let mut near = Client::new(server.ports()[0].native);
    near.send(b"{\"op\":\"connect\",\"to\":\"K1AMXT\",\"resumable\":true,\"text\":\"CQ FN31\"}\n");
    near.until_text("\"event\":\"delivered\"");
    // The station gives its callsign once more, and keeps it until then.
    near.send(b"{\"op\":\"abort\"}\n");
    near.until_text("\"event\":\"identified\"");
    near.send(b"{\"op\":\"saved\"}\n");
    near.until_text("\"peer\":\"K1AMXT\",\"sent\":7,\"received\":0,\"waiting\":0}]");
    // Another callsign has its own sessions, and the first one's wait.
    near.send(b"{\"op\":\"mycall\",\"call\":\"K1ABC\"}\n{\"op\":\"saved\",\"id\":1}\n");
    near.until_text("\"id\":1,\"kept\":false,\"sessions\":[]");
    near.send(b"{\"op\":\"status\"}\n");
    near.until_text("\"reply\":\"status\"");
    near.send(b"{\"op\":\"mycall\",\"call\":\"N0CALL\"}\n");
    near.until_text("\"reply\":\"mycall\",\"call\":\"N0CALL\"");
    near.send(b"{\"op\":\"saved\",\"id\":4}\n");
    near.until_text("\"id\":4,\"kept\":false,\"sessions\":[{\"session\":\"K1AMXT-");
    let listed = near.until("the whole line", |got| got.ends_with(b"\n"));
    let session = listed.split("\"session\":\"").last().unwrap();
    let session = session.split('"').next().unwrap();
    near.send(format!("{{\"op\":\"discard\",\"id\":5,\"session\":\"{session}\"}}\n").as_bytes());
    near.until_text(&format!(
        "{{\"reply\":\"discard\",\"id\":5,\"session\":\"{session}\"}}"
    ));
    near.send(b"{\"op\":\"saved\",\"id\":6}\n");
    near.until_text("\"id\":6,\"kept\":false,\"sessions\":[]");
    server.shutdown();

    // A damaged file is set aside.
    let path = dir.join("N0CALL.fmrs");
    std::fs::write(&path, b"not a session").unwrap();
    keeping_sessions(&dir, 20.0, 40.0).shutdown();
    assert_eq!(std::fs::read(&path).unwrap(), b"");
    assert_eq!(
        std::fs::read(dir.join("N0CALL.damaged-sessions")).unwrap(),
        b"not a session"
    );
    std::fs::remove_dir_all(&dir).unwrap();

    // A station that keeps none refuses to open one.
    let server = self::server();
    let mut client = Client::new(server.ports()[0].native);
    client.send(b"{\"op\":\"connect\",\"to\":\"K1AMXT\",\"resumable\":true}\n");
    client.until_text("this station does not keep sessions");
    server.shutdown();
}

/// A program that serves callers turns answering on for as long as it is
/// connected. Without it the station is silent again.
#[test]
fn a_station_answers_while_a_client_wants_it() {
    let mut config = ServerConfig::new(
        EngineConfig::new(Callsign::new("N0CALL").unwrap()),
        0,
        ChannelConfig::clean(fathommodem_phy::AUDIO_RATE),
    );
    config.stations[0].engine.listen = false;
    let server = start(config).unwrap();
    let port = server.ports()[0].native;
    let want = br#"{"op":"listen","on":true,"while_connected":true}"#;
    let mut watcher = Client::new(port);
    let mut answers = |expected: bool| {
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            watcher.got.clear();
            watcher.send(b"{\"op\":\"status\"}\n");
            let text = watcher.until_text("\"queued\"");
            if text.contains(&format!("\"listen\":{expected}")) {
                return;
            }
            assert!(Instant::now() < until, "{text}");
        }
    };
    answers(false);
    let mut files = Client::new(port);
    let mut mail = Client::new(port);
    for client in [&mut files, &mut mail] {
        client.send(want);
        client.send(b"\n");
        client.until_text("\"on\":true");
    }
    answers(true);
    drop(files);
    std::thread::sleep(Duration::from_millis(100));
    answers(true);
    drop(mail);
    answers(false);
    server.shutdown();
}
