// SPDX-License-Identifier: GPL-2.0-or-later

//! TCP client and server for [`SuiteEvent`](crate::SuiteEvent) frames.
//!
//! [`open`] connects to a station on loopback. If nothing accepts, or the peer
//! does not answer with [`SuiteEvent::Welcome`](crate::SuiteEvent::Welcome),
//! the result is [`StationLink::Standalone`] and the caller keeps running.
//! A non-loopback address is an error. [`probe`] is the same check without
//! keeping the session. [`Server::bind`] refuses a non-loopback address.

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::time::{Duration, Instant};

use crate::wsjtx::require_loopback;
use crate::{encode_frame, ApiVersion, Decoder, StationReport, SuiteEvent, SuitePeer, VERSION};

/// How to open a station.
#[derive(Clone, Debug)]
pub struct ConnectOptions {
    /// Loopback address of the station.
    pub addr: SocketAddr,
    /// Who is connecting.
    pub peer: SuitePeer,
    /// Version string sent in hello.
    pub version: String,
    /// Client id used for a later PTT lease.
    pub client: String,
    /// How long to wait for a welcome.
    pub timeout: Duration,
}

impl Default for ConnectOptions {
    fn default() -> Self {
        Self {
            addr: SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, crate::DEFAULT_PORT)),
            peer: SuitePeer::FathomLogger,
            version: VERSION.into(),
            client: "probe".into(),
            timeout: Duration::from_millis(400),
        }
    }
}

/// A live session, or a receiver that has no station to talk to.
#[derive(Debug)]
#[must_use]
pub enum StationLink {
    /// The station answered.
    Live(Session),
    /// Nothing answered. `reason` is safe to show the operator.
    Standalone {
        /// Why the station was not opened.
        reason: String,
    },
}

/// Whether a station answered a short hello.
#[derive(Clone, Debug, PartialEq, Eq)]
#[must_use]
pub enum Probe {
    /// Welcome arrived.
    Answered,
    /// The station is not there, or did not speak the protocol.
    Absent {
        /// Why.
        reason: String,
    },
}

/// Connect to the station described by `options`.
///
/// # Errors
///
/// The address is not loopback.
pub fn open(options: &ConnectOptions) -> io::Result<StationLink> {
    require_loopback(options.addr)?;
    let stream = match TcpStream::connect_timeout(&options.addr, options.timeout) {
        Ok(stream) => stream,
        Err(err) => {
            return Ok(StationLink::Standalone {
                reason: err.to_string(),
            });
        }
    };
    stream.set_nodelay(true)?;
    let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
    let mut session = Session::from_stream(stream, options.client.clone());
    let hello = SuiteEvent::Hello {
        peer: options.peer,
        version: options.version.clone(),
        client: options.client.clone(),
        api: Some(ApiVersion::CURRENT),
    };
    if let Err(err) = session.send(&hello) {
        session.silence();
        return Ok(StationLink::Standalone {
            reason: err.to_string(),
        });
    }
    let deadline = Instant::now() + options.timeout;
    let mut early = Vec::new();
    loop {
        if Instant::now() >= deadline {
            session.silence();
            return Ok(StationLink::Standalone {
                reason: "station did not answer".into(),
            });
        }
        let remain = deadline.saturating_duration_since(Instant::now());
        match session.recv_timeout(remain.min(Duration::from_millis(200))) {
            Ok(Some(SuiteEvent::Welcome { api, .. })) => {
                let api = api.unwrap_or(ApiVersion::ORIGINAL);
                if !ApiVersion::CURRENT.compatible_with(api) {
                    session.silence();
                    return Ok(StationLink::Standalone {
                        reason: format!(
                            "the station speaks API {api}; this program speaks {}",
                            ApiVersion::CURRENT
                        ),
                    });
                }
                session.peer_api = api;
                session.prepend(early);
                return Ok(StationLink::Live(session));
            }
            Ok(Some(other)) => early.push(other),
            Ok(None) => continue,
            Err(err) => {
                session.silence();
                return Ok(StationLink::Standalone {
                    reason: err.to_string(),
                });
            }
        }
    }
}

/// Hello the station and drop the session.
///
/// # Errors
///
/// The address is not loopback.
pub fn probe(options: &ConnectOptions) -> io::Result<Probe> {
    match open(options)? {
        StationLink::Live(session) => {
            drop(session);
            Ok(Probe::Answered)
        }
        StationLink::Standalone { reason } => Ok(Probe::Absent { reason }),
    }
}

/// A listening socket on loopback.
#[derive(Debug)]
pub struct Server {
    listener: TcpListener,
}

impl Server {
    /// Bind `addr`. The address must be loopback.
    ///
    /// # Errors
    ///
    /// `addr` is not loopback, or the operating system refused the bind.
    pub fn bind(addr: SocketAddr) -> io::Result<Self> {
        require_loopback(addr)?;
        let listener = TcpListener::bind(addr)?;
        Ok(Self { listener })
    }

    /// The address that was bound, including an ephemeral port.
    ///
    /// # Errors
    ///
    /// The socket has no local address.
    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    /// Accept one client.
    ///
    /// # Errors
    ///
    /// The listener failed.
    pub fn accept(&self) -> io::Result<Session> {
        let (stream, _) = self.listener.accept()?;
        stream.set_nodelay(true)?;
        let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
        Ok(Session::from_stream(stream, String::new()))
    }

    /// The listener, so a server loop can set it nonblocking.
    #[must_use]
    pub fn listener(&self) -> &TcpListener {
        &self.listener
    }
}

/// One TCP session speaking framed [`SuiteEvent`]s.
#[derive(Debug)]
pub struct Session {
    stream: TcpStream,
    decoder: Decoder,
    pending: VecDeque<SuiteEvent>,
    client: String,
    notify_close: bool,
    peer_api: ApiVersion,
}

impl Session {
    pub(crate) fn from_stream(stream: TcpStream, client: String) -> Self {
        Self {
            stream,
            decoder: Decoder::new(),
            pending: VecDeque::new(),
            client,
            notify_close: true,
            peer_api: ApiVersion::ORIGINAL,
        }
    }

    /// API the other end speaks: the station's from its welcome on a
    /// client session, the client's from its hello once the station has
    /// recorded it.
    #[must_use]
    pub fn peer_api(&self) -> ApiVersion {
        self.peer_api
    }

    /// Record the API the other end announced.
    pub fn set_peer_api(&mut self, api: ApiVersion) {
        self.peer_api = api;
    }

    /// Client id carried in [`SuiteEvent::Bye`](crate::SuiteEvent::Bye).
    #[must_use]
    pub fn client(&self) -> &str {
        &self.client
    }

    /// Replace the client id. The station does this when hello arrives.
    pub fn set_client(&mut self, client: &str) {
        self.client = client.to_string();
    }

    /// Drop the session without writing bye.
    pub fn silence(&mut self) {
        self.notify_close = false;
    }

    /// Peer address.
    ///
    /// # Errors
    ///
    /// The socket has no peer.
    pub fn peer_addr(&self) -> io::Result<SocketAddr> {
        self.stream.peer_addr()
    }

    /// Set the socket nonblocking. The station loop uses this.
    ///
    /// # Errors
    ///
    /// The operating system refused.
    pub fn set_nonblocking(&self, on: bool) -> io::Result<()> {
        self.stream.set_nonblocking(on)
    }

    /// Write one event.
    ///
    /// # Errors
    ///
    /// The frame could not be built, or the socket write failed.
    pub fn send(&mut self, event: &SuiteEvent) -> io::Result<()> {
        let bytes = encode_frame(event)?;
        write_all(&mut self.stream, &bytes)
    }

    /// Read one event, waiting up to `timeout`.
    ///
    /// `Ok(None)` means the wait ended with no finished event.
    ///
    /// # Errors
    ///
    /// The peer closed, or a frame was not valid.
    pub fn recv_timeout(&mut self, timeout: Duration) -> io::Result<Option<SuiteEvent>> {
        if let Some(event) = self.pending.pop_front() {
            return Ok(Some(event));
        }
        self.stream.set_read_timeout(Some(timeout))?;
        self.read_available()?;
        Ok(self.pending.pop_front())
    }

    /// Ask the station for its [`StationReport`], waiting up to `timeout`.
    /// Other events that arrive meanwhile stay queued for the next read.
    ///
    /// # Errors
    ///
    /// The station speaks an API without diagnostics
    /// ([`io::ErrorKind::Unsupported`]), it did not answer in time
    /// ([`io::ErrorKind::TimedOut`]), or the session failed.
    pub fn report(&mut self, timeout: Duration) -> io::Result<StationReport> {
        if !self.peer_api.supports(ApiVersion::DIAGNOSTICS) {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                format!(
                    "the station speaks API {}; diagnostics need {}",
                    self.peer_api,
                    ApiVersion::DIAGNOSTICS
                ),
            ));
        }
        self.send(&SuiteEvent::DiagnosticsRequest {
            client: self.client.clone(),
        })?;
        let deadline = Instant::now() + timeout;
        let mut other = Vec::new();
        let found = loop {
            let remain = deadline.saturating_duration_since(Instant::now());
            if remain.is_zero() {
                break None;
            }
            match self.recv_timeout(remain.min(Duration::from_millis(100))) {
                Ok(Some(SuiteEvent::Diagnostics { report })) => break Some(Ok(*report)),
                Ok(Some(event)) => other.push(event),
                Ok(None) => {}
                Err(err) => break Some(Err(err)),
            }
        };
        self.prepend(other);
        found.unwrap_or_else(|| {
            Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "the station did not answer the diagnostics request",
            ))
        })
    }

    /// Read every event already buffered, without waiting. What came before
    /// the peer closed is given first, and the error the next time.
    ///
    /// # Errors
    ///
    /// The peer closed, or a frame was not valid.
    pub fn drain(&mut self) -> io::Result<Vec<SuiteEvent>> {
        match self.read_available() {
            Err(err) if self.pending.is_empty() || !is_close(&err) => Err(err),
            _ => Ok(self.pending.drain(..).collect()),
        }
    }

    fn prepend(&mut self, events: Vec<SuiteEvent>) {
        for event in events.into_iter().rev() {
            self.pending.push_front(event);
        }
    }

    fn read_available(&mut self) -> io::Result<()> {
        let mut buf = [0u8; 8192];
        loop {
            match self.stream.read(&mut buf) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "station closed the connection",
                    ));
                }
                Ok(n) => {
                    let events = self.decoder.push(&buf[..n])?;
                    self.pending.extend(events);
                    if n < buf.len() {
                        return Ok(());
                    }
                }
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err)
                    if err.kind() == io::ErrorKind::WouldBlock
                        || err.kind() == io::ErrorKind::TimedOut =>
                {
                    return Ok(());
                }
                Err(err) => return Err(err),
            }
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if self.notify_close {
            let bye = SuiteEvent::Bye {
                client: self.client.clone(),
            };
            let _ = self.send(&bye);
        }
    }
}

fn write_all(stream: &mut TcpStream, bytes: &[u8]) -> io::Result<()> {
    let mut off = 0;
    let mut spins = 0;
    while off < bytes.len() {
        match stream.write(&bytes[off..]) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "station closed the connection",
                ));
            }
            Ok(n) => {
                off += n;
                spins = 0;
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err)
                if err.kind() == io::ErrorKind::WouldBlock
                    || err.kind() == io::ErrorKind::TimedOut =>
            {
                spins += 1;
                if spins > 50 {
                    return Err(io::Error::new(io::ErrorKind::TimedOut, "IPC send stalled"));
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

/// Whether a read failed because the peer went away.
fn is_close(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::UnexpectedEof
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::BrokenPipe
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RigHub;
    use std::thread;

    fn free_port() -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        addr
    }

    #[test]
    fn a_missing_station_is_standalone_and_the_local_hub_still_works() {
        let addr = free_port();
        let options = ConnectOptions {
            addr,
            peer: SuitePeer::FathomCw,
            client: "cw".into(),
            timeout: Duration::from_millis(200),
            ..ConnectOptions::default()
        };
        match open(&options).unwrap() {
            StationLink::Standalone { reason } => assert!(!reason.is_empty(), "{reason}"),
            StationLink::Live(_) => panic!("nothing is listening"),
        }
        assert!(matches!(probe(&options).unwrap(), Probe::Absent { .. }));
        let mut hub = RigHub::new();
        hub.claim(SuitePeer::FathomCw).unwrap();
        assert_eq!(hub.owner(), Some(SuitePeer::FathomCw));
    }

    #[test]
    fn what_came_before_a_close_is_given_before_the_error() {
        let server = Server::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let mut from = TcpStream::connect(server.local_addr().unwrap()).unwrap();
        let mut session = server.accept().unwrap();
        session.set_nonblocking(true).unwrap();
        // As long as one read, so that the next read finds the close.
        let bye = |len: usize| SuiteEvent::Bye {
            client: "x".repeat(len),
        };
        let more = encode_frame(&bye(0)).unwrap().len();
        let frame = encode_frame(&bye(8192 - more)).unwrap();
        assert_eq!(frame.len(), 8192);
        from.write_all(&frame).unwrap();
        drop(from);
        thread::sleep(Duration::from_millis(50));
        assert_eq!(session.drain().unwrap().len(), 1);
        assert!(session.drain().is_err());
    }

    #[test]
    fn a_live_station_answers_and_a_public_address_is_refused() {
        let server = Server::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let addr = server.local_addr().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        thread::spawn(move || {
            let mut session = server.accept().unwrap();
            let event = session
                .recv_timeout(Duration::from_secs(2))
                .unwrap()
                .unwrap();
            tx.send(event).unwrap();
            session
                .send(&SuiteEvent::Welcome {
                    version: VERSION.into(),
                    api: None,
                })
                .unwrap();
            let _ = session.recv_timeout(Duration::from_secs(2));
        });
        let options = ConnectOptions {
            addr,
            peer: SuitePeer::FathomModem,
            client: "modem".into(),
            timeout: Duration::from_secs(2),
            ..ConnectOptions::default()
        };
        let link = open(&options).unwrap();
        assert!(matches!(link, StationLink::Live(_)));
        assert!(matches!(
            rx.recv().unwrap(),
            SuiteEvent::Hello {
                peer: SuitePeer::FathomModem,
                ..
            }
        ));
        drop(link);

        let public = "192.0.2.1:7311".parse().unwrap();
        assert!(open(&ConnectOptions {
            addr: public,
            ..ConnectOptions::default()
        })
        .is_err());
        assert!(Server::bind("0.0.0.0:7311".parse().unwrap()).is_err());
        assert!(Server::bind(public).is_err());
    }

    #[test]
    fn probe_answers_when_a_station_is_up() {
        let server = Server::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let addr = server.local_addr().unwrap();
        thread::spawn(move || {
            let mut session = server.accept().unwrap();
            let _ = session.recv_timeout(Duration::from_secs(2));
            let _ = session.send(&SuiteEvent::Welcome {
                version: VERSION.into(),
                api: None,
            });
            let _ = session.recv_timeout(Duration::from_secs(2));
        });
        let options = ConnectOptions {
            addr,
            timeout: Duration::from_secs(2),
            ..ConnectOptions::default()
        };
        assert_eq!(probe(&options).unwrap(), Probe::Answered);
    }
}
