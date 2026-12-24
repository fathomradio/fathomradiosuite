//! One operator-opened, callsign-only DX cluster session. No reconnect or post queue.
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use fathomlogger_core::{Activation, Band, Callsign, Mode, UtcTime};
use fathomlogger_spots::{Spot, SpotSource};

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

#[derive(Default)]
pub struct Cluster {
    session: AtomicU32,
    socket: Arc<Mutex<Option<Arc<TcpStream>>>>,
}

impl Cluster {
    pub fn connect(
        &self,
        endpoint: &str,
        login: &str,
        bus: Arc<Mutex<Bus>>,
        show: impl Fn(&mut Bus) + Send + 'static,
    ) -> Result<(), String> {
        crate::net::allowed()?;
        let login = Callsign::parse(login).map_err(|e| e.to_string())?;
        let address = endpoint
            .trim()
            .to_socket_addrs()
            .map_err(|e| e.to_string())?
            .next()
            .ok_or("Enter a cluster host and port")?;
        let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(5))
            .map_err(|e| e.to_string())?;
        stream
            .set_write_timeout(Some(Duration::from_secs(2)))
            .map_err(|e| e.to_string())?;
        let mut current = self.socket.lock().unwrap();
        if current.is_some() {
            return Err("Disconnect the current cluster first".into());
        }
        // It may have been switched while the connection was made.
        crate::net::allowed()?;
        write!(stream, "{login}\r\n").map_err(|e| e.to_string())?;
        let socket = Arc::new(stream);
        *current = Some(socket.clone());
        let label = format!("{login} @ {}", endpoint.trim());
        {
            let mut b = bus.lock().unwrap();
            b.cluster_status(
                Some(label),
                self.session.fetch_add(1, Ordering::Relaxed) + 1,
            );
            show(&mut b);
        }
        // The reader belongs to this connection only. A late EOF must not
        // clear a replacement session.
        let active = self.socket.clone();
        std::thread::spawn(move || {
            let _ = read_spots(&*socket, |spot| {
                let current = active.lock().unwrap();
                if !current.as_ref().is_some_and(|s| Arc::ptr_eq(s, &socket)) {
                    return;
                }
                let mut b = bus.lock().unwrap();
                if b.cluster_spot(spot, desk::now_ms()) {
                    show(&mut b);
                }
            });
            let mut current = active.lock().unwrap();
            if current.as_ref().is_some_and(|s| Arc::ptr_eq(s, &socket)) {
                *current = None;
                let mut b = bus.lock().unwrap();
                b.cluster_status(None, 0);
                show(&mut b);
            }
        });
        Ok(())
    }

    pub fn disconnect(&self, bus: &Mutex<Bus>, show: impl Fn(&Bus)) {
        let mut current = self.socket.lock().unwrap();
        if let Some(socket) = current.take() {
            let mut b = bus.lock().unwrap();
            b.cluster_status(None, 0);
            show(&b);
            let _ = socket.shutdown(Shutdown::Both);
        }
    }

    pub fn post(&self, session: u32, call: &str, hz: u64, note: &str) -> Result<(), String> {
        let line = command(call, hz, note)?;
        let current = self.socket.lock().unwrap();
        if session != self.session.load(Ordering::Relaxed) {
            return Err("The cluster session changed. Review the spot again.".into());
        }
        let mut socket = current.as_deref().ok_or("Cluster disconnected")?;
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
    use std::sync::mpsc;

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
}
