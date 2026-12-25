//! Operator-opened, callsign-only DX cluster and skimmer sessions. No reconnect or
//! post queue.
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use fathomlogger_core::{Activation, Band, Callsign, Mode, UtcTime};
use fathomlogger_spots::{Spot, SpotSource};
use serde::{Deserialize, Serialize};

use crate::{bus::Bus, desk};

fn parse(line: &str, now: i64) -> Option<Spot> {
    let line = line.trim_end_matches(['\r', '\n', '\x07', ' ']);
    if !line.bytes().all(|c| (32..=126).contains(&c)) {
        return None;
    }
    let (reporter, body) = line.strip_prefix("DX de ")?.split_once(':')?;
    let reporter = reporter.trim();
    if reporter.is_empty() || reporter.len() > 32 {
        return None;
    }
    let mut words = body.split_ascii_whitespace();
    let freq = words.next()?;
    let (khz, fraction) = freq.split_once('.').unwrap_or((freq, ""));
    if khz.is_empty()
        || !khz.bytes().all(|c| c.is_ascii_digit())
        || fraction.len() > 3
        || !fraction.bytes().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    let freq_hz = format!("{khz}{fraction:0<3}").parse().ok()?;
    Band::from_hz(freq_hz)?;
    let call = Callsign::parse(words.next()?).ok()?;
    let stamp = words.next_back()?.strip_suffix('Z')?;
    if stamp.len() != 4 {
        return None;
    }
    let time = UtcTime::parse_adif(stamp).ok()?;
    let minute = i64::from(time.hour()) * 60 + i64::from(time.minute());
    let mut spotted_at_ms = now.div_euclid(86_400_000) * 86_400_000 + minute * 60_000;
    if spotted_at_ms > now + 60_000 {
        spotted_at_ms -= 86_400_000;
    }
    let comment = words.collect::<Vec<_>>().join(" ");
    let mode = comment
        .split_ascii_whitespace()
        .next()
        .map(Mode::parse)
        .filter(|m| !matches!(m, Mode::Other(_)));
    Some(Spot {
        source: SpotSource::TelnetDxCluster,
        spotter: reporter.into(),
        call,
        freq_hz,
        mode,
        activations: Activation::in_comment(&comment),
        comment,
        spotted_at_ms,
        dxcc: None,
        entity: None,
        continent: None,
        state: None,
        home: None,
        grid: None,
        cqz: None,
        ituz: None,
        cq_country: None,
        iota: None,
    })
}

fn command(call: &str, hz: u64, note: &str) -> Result<String, String> {
    let call = Callsign::parse(call).map_err(|e| e.to_string())?;
    Band::from_hz(hz).ok_or("Enter an amateur frequency")?;
    if note.len() > 30 || !note.bytes().all(|c| (32..=126).contains(&c)) {
        return Err("Use up to 30 printable ASCII characters for a public spot".into());
    }
    let khz = format!("{}.{:03}", hz / 1000, hz % 1000);
    Ok(format!(
        "{}\r\n",
        format!("DX {khz} {call} {}", note.trim()).trim_end()
    ))
}

/// What a connection gives.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Spots from people. It also takes the operator's own.
    #[default]
    Cluster,
    /// Spots from CW and digital skimmers, such as the Reverse Beacon Network.
    /// Nothing is ever sent there but the login.
    Rbn,
}

impl Kind {
    pub fn source(self) -> SpotSource {
        match self {
            Self::Cluster => SpotSource::TelnetDxCluster,
            Self::Rbn => SpotSource::Rbn,
        }
    }
}

/// One connection, for the window.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkRow {
    pub session: u32,
    /// `N0CALL @ cluster.example:7300`
    pub label: String,
    pub kind: Kind,
    /// The operator's spots go here.
    pub posts: bool,
}

struct Link {
    row: LinkRow,
    endpoint: String,
    socket: Arc<TcpStream>,
}

/// More would only repeat the same spots.
const MOST_LINKS: usize = 6;
/// Spots are shown together this often. A skimmer feed sends many a second.
const TOGETHER: Duration = Duration::from_millis(400);
const MOST_TOGETHER: usize = 500;

#[derive(Default)]
struct Links {
    last: u32,
    open: Vec<Link>,
}

impl Links {
    fn has(&self, session: u32) -> bool {
        self.open.iter().any(|link| link.row.session == session)
    }

    /// Keep one cluster for the operator's own spots, while there is one.
    fn settle(&mut self) {
        if !self.open.iter().any(|link| link.row.posts) {
            let first = self.open.iter_mut().find(|l| l.row.kind == Kind::Cluster);
            if let Some(link) = first {
                link.row.posts = true;
            }
        }
    }

    fn rows(&self) -> Vec<LinkRow> {
        self.open.iter().map(|link| link.row.clone()).collect()
    }
}

#[derive(Default)]
pub struct Cluster(Arc<Mutex<Links>>);

impl Cluster {
    pub fn connect(
        &self,
        endpoint: &str,
        login: &str,
        kind: Kind,
        bus: Arc<Mutex<Bus>>,
        show: impl Fn(&mut Bus) + Send + 'static,
    ) -> Result<(), String> {
        crate::net::allowed()?;
        let login = Callsign::parse(login).map_err(|e| e.to_string())?;
        let endpoint = endpoint.trim().to_ascii_lowercase();
        let room = |links: &Links| {
            if links.open.iter().any(|link| link.endpoint == endpoint) {
                return Err(format!("{endpoint} is connected already"));
            }
            if links.open.len() >= MOST_LINKS {
                return Err(format!(
                    "At most {MOST_LINKS} connections. Disconnect one first"
                ));
            }
            Ok(())
        };
        room(&self.0.lock().unwrap())?;
        let address = endpoint
            .to_socket_addrs()
            .map_err(|e| e.to_string())?
            .next()
            .ok_or("Enter a cluster host and port")?;
        let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(5))
            .map_err(|e| e.to_string())?;
        stream
            .set_write_timeout(Some(Duration::from_secs(2)))
            .map_err(|e| e.to_string())?;
        let mut links = self.0.lock().unwrap();
        room(&links)?;
        // It may have been switched while the connection was made.
        crate::net::allowed()?;
        write!(stream, "{login}\r\n").map_err(|e| e.to_string())?;
        let socket = Arc::new(stream);
        links.last += 1;
        let session = links.last;
        links.open.push(Link {
            row: LinkRow {
                session,
                label: format!("{login} @ {endpoint}"),
                kind,
                posts: false,
            },
            endpoint,
            socket: socket.clone(),
        });
        links.settle();
        {
            let mut b = bus.lock().unwrap();
            b.clusters_now(links.rows());
            show(&mut b);
        }
        drop(links);

        let (tell, spots) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = read_spots(&*socket, |mut spot| {
                spot.source = kind.source();
                let _ = tell.send(spot);
            });
        });
        // It ends with the reader. A late spot must not outlive its
        // connection, so the session is looked up each time.
        let all = self.0.clone();
        std::thread::spawn(move || {
            while let Ok(first) = spots.recv() {
                let until = Instant::now() + TOGETHER;
                let mut batch = vec![first];
                while batch.len() < MOST_TOGETHER {
                    let left = until.saturating_duration_since(Instant::now());
                    match spots.recv_timeout(left) {
                        Ok(spot) => batch.push(spot),
                        Err(_) => break,
                    }
                }
                let links = all.lock().unwrap();
                if !links.has(session) {
                    return;
                }
                let mut b = bus.lock().unwrap();
                if b.cluster_spots(batch, desk::now_ms()) {
                    show(&mut b);
                }
            }
            let mut links = all.lock().unwrap();
            if links.has(session) {
                links.open.retain(|link| link.row.session != session);
                links.settle();
                let mut b = bus.lock().unwrap();
                b.clusters_now(links.rows());
                show(&mut b);
            }
        });
        Ok(())
    }

    /// End one connection, or every one.
    pub fn disconnect(&self, session: Option<u32>, bus: &Mutex<Bus>, show: impl Fn(&Bus)) {
        let mut links = self.0.lock().unwrap();
        let ends = |link: &Link| session.is_none_or(|s| s == link.row.session);
        if !links.open.iter().any(ends) {
            return;
        }
        for link in links.open.iter().filter(|link| ends(link)) {
            let _ = link.socket.shutdown(Shutdown::Both);
        }
        links.open.retain(|link| !ends(link));
        links.settle();
        let mut b = bus.lock().unwrap();
        b.clusters_now(links.rows());
        show(&b);
    }

    /// Send the operator's spots to this cluster from now on.
    pub fn post_to(
        &self,
        session: u32,
        bus: &Mutex<Bus>,
        show: impl Fn(&Bus),
    ) -> Result<(), String> {
        let mut links = self.0.lock().unwrap();
        let takes = |link: &Link| link.row.session == session && link.row.kind == Kind::Cluster;
        if !links.open.iter().any(takes) {
            return Err("That cluster is not connected".into());
        }
        for link in &mut links.open {
            link.row.posts = link.row.session == session;
        }
        let mut b = bus.lock().unwrap();
        b.clusters_now(links.rows());
        show(&b);
        Ok(())
    }

    pub fn post(&self, session: u32, call: &str, hz: u64, note: &str) -> Result<(), String> {
        let line = command(call, hz, note)?;
        let links = self.0.lock().unwrap();
        let link = links.open.iter().find(|link| link.row.posts);
        let link = link.ok_or("Cluster disconnected")?;
        if session != link.row.session {
            return Err("The cluster session changed. Review the spot again.".into());
        }
        let mut socket = &*link.socket;
        socket.write_all(line.as_bytes()).map_err(|e| {
            let _ = socket.shutdown(Shutdown::Both);
            e.to_string()
        })
    }
}

fn read_spots(input: impl Read, mut receive: impl FnMut(Spot)) -> io::Result<()> {
    let mut reader = BufReader::new(input);
    let mut line = Vec::new();
    loop {
        line.clear();
        reader.by_ref().take(2049).read_until(b'\n', &mut line)?;
        if line.len() > 2048 || !line.ends_with(b"\n") {
            return Ok(());
        }
        if let Some(spot) = std::str::from_utf8(&line)
            .ok()
            .and_then(|s| parse(s, desk::now_ms()))
        {
            receive(spot);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn public_command_is_one_line_and_preserves_hertz() {
        assert_eq!(
            command("k1amxt", 14_025_013, "").unwrap(),
            "DX 14025.013 K1AMXT\r\n"
        );
        for note in [
            "ok\rquit",
            "ok\nDX",
            "\x1b",
            "1234567890123456789012345678901",
        ] {
            assert!(command("K1ABC", 7_024_000, note).is_err());
        }
        assert!(command("K1ABC\nquit", 7_024_000, "").is_err());
        assert!(command("K1ABC", 0, "").is_err());
    }

    #[test]
    fn cluster_reports_keep_utc_and_unknown_modes() {
        let s = parse("DX de W1AMXY:  7024.1 K1ABC CQ 2359Z\x07\r\n", 86_400_001).unwrap();
        assert_eq!(s.spotted_at_ms, 86_340_000);
        assert_eq!(s.freq_hz, 7_024_100);
        assert_eq!(s.mode, None);
        assert!(parse("DX de W1AMXY: 7024 K1ABC 2560Z", 0).is_none());
        let mut input = vec![b'X'; 2049];
        input.extend_from_slice(b"\nDX de W1AMXY: 7024 K1ABC 1234Z\n");
        read_spots(input.as_slice(), |_| {
            panic!("continued after oversized line")
        })
        .unwrap();
    }

    #[test]
    fn opt_in_read_explicit_post_and_disconnect() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let bus = Arc::new(Mutex::new(Bus::new(false)));
        let cluster = Cluster::default();
        let (tx, rx) = mpsc::channel();
        assert!(cluster.post(1, "K1ABC", 7_024_000, "").is_err());
        cluster
            .connect(
                &listener.local_addr().unwrap().to_string(),
                "N0CALL",
                Kind::Cluster,
                bus.clone(),
                move |b| {
                    tx.send(b.view().clone()).unwrap();
                },
            )
            .unwrap();
        let (socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut reader = BufReader::new(socket);
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert_eq!(line, "N0CALL\r\n");
        let next = || rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(next().cluster.is_some());
        let minute = desk::now_ms().rem_euclid(86_400_000) / 60_000;
        write!(
            reader.get_mut(),
            "DX de W1AMXY: 7024 K1ABC CW CQ {:02}{:02}Z\r\n",
            minute / 60,
            minute % 60
        )
        .unwrap();
        let view = next();
        assert_eq!(view.spots[0].mode, "CW");
        assert!(!view.spots_on);
        assert!(cluster.post(0, "K1ABC", 7_024_000, "stale").is_err());
        cluster
            .post(view.cluster_session, "K1ABC", 7_024_000, "CW CQ")
            .unwrap();
        line.clear();
        reader.read_line(&mut line).unwrap();
        assert_eq!(line, "DX 7024.000 K1ABC CW CQ\r\n");
        drop(reader);
        assert!(next().cluster.is_none());
        assert!(cluster.post(1, "K1ABC", 7_024_000, "").is_err());
    }
    /// Something that answers as a cluster, and what it was sent.
    struct Far(BufReader<TcpStream>);

    impl Far {
        fn new(listener: &TcpListener) -> Self {
            let (socket, _) = listener.accept().unwrap();
            let time = Some(Duration::from_secs(3));
            socket.set_read_timeout(time).unwrap();
            let mut far = Self(BufReader::new(socket));
            assert_eq!(far.line(), "N0CALL\r\n");
            far
        }

        fn line(&mut self) -> String {
            let mut line = String::new();
            self.0.read_line(&mut line).unwrap();
            line
        }

        fn say(&mut self, reporter: &str, call: &str) {
            let minute = desk::now_ms().rem_euclid(86_400_000) / 60_000;
            let (h, m) = (minute / 60, minute % 60);
            let line = format!("DX de {reporter}: 7024 {call} CW 20 dB {h:02}{m:02}Z\r\n");
            self.0.get_mut().write_all(line.as_bytes()).unwrap();
        }
    }

    #[test]
    fn several_clusters_and_a_skimmer_feed_share_one_list() {
        let bus = Arc::new(Mutex::new(Bus::new(false)));
        let cluster = Cluster::default();
        let listeners: Vec<_> = (0..3)
            .map(|_| TcpListener::bind("127.0.0.1:0").unwrap())
            .collect();
        let at = |n: usize| listeners[n].local_addr().unwrap().to_string();
        let join = |n: usize, kind| cluster.connect(&at(n), "N0CALL", kind, bus.clone(), |_| {});
        let view = || bus.lock().unwrap().view().clone();
        let wait = |what: &str, done: &dyn Fn() -> bool| {
            let end = Instant::now() + Duration::from_secs(5);
            while !done() {
                assert!(Instant::now() < end, "{what}");
                std::thread::sleep(Duration::from_millis(10));
            }
        };

        // Nothing can be sent while only skimmers are connected.
        join(0, Kind::Rbn).unwrap();
        let mut rbn = Far::new(&listeners[0]);
        assert_eq!((view().cluster, view().clusters.len()), (None, 1));
        assert!(cluster.post(1, "K1ABC", 7_024_000, "").is_err());
        assert!(cluster.post_to(1, &bus, |_| {}).is_err());
        join(1, Kind::Cluster).unwrap();
        join(2, Kind::Cluster).unwrap();
        assert!(join(2, Kind::Cluster).unwrap_err().contains("already"));
        let (mut first, mut second) = (Far::new(&listeners[1]), Far::new(&listeners[2]));

        rbn.say("W1AMXY-#", "K1ABC");
        first.say("K1ABD", "K1ABC");
        second.say("K1AMXT", "K1AMXR");
        let sources = |call: &str| {
            let rows = view().spots;
            let row = rows.into_iter().find(|row| row.call == call);
            row.map(|row| row.sources).unwrap_or_default()
        };
        wait("both sources", &|| sources("K1ABC") == ["cluster", "rbn"]);
        wait("the other cluster", &|| sources("K1AMXR") == ["cluster"]);

        // Spots go to one of them, and the operator chooses which.
        let session = view().cluster_session;
        cluster.post(session, "K1ABC", 7_024_000, "").unwrap();
        assert_eq!(first.line(), "DX 7024.000 K1ABC\r\n");
        cluster.post_to(session + 1, &bus, |_| {}).unwrap();
        assert!(cluster.post(session, "K1ABC", 7_024_000, "").is_err());
        cluster.post(session + 1, "K1ABC", 7_024_000, "").unwrap();
        assert_eq!(second.line(), "DX 7024.000 K1ABC\r\n");

        // Another takes over when it ends. The skimmer's spots stay.
        drop(second);
        wait("the other one", &|| view().cluster_session == session);
        cluster.disconnect(Some(session), &bus, |_| {});
        assert_eq!((view().cluster, view().clusters.len()), (None, 1));
        assert!(!sources("K1ABC").contains(&"cluster".to_string()));
        rbn.say("W1AMXY-#", "K1ABD");
        wait("the skimmer goes on", &|| sources("K1ABD") == ["rbn"]);
        cluster.disconnect(None, &bus, |_| {});
        assert!(view().clusters.is_empty() && view().spots.is_empty());
    }
}
