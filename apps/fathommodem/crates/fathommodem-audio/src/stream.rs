// SPDX-License-Identifier: GPL-2.0-or-later

//! Receive audio that another Fathom program on this computer offers, in
//! place of a sound card input.
//!
//! A stream is opened by its name. When it ends it is looked for again, so a
//! receiver can be closed and opened. It can only be heard: nothing is ever
//! played to one.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::thread;
use std::time::Duration;

use fathom_stream::{find_stream, named_streams, Event, Payload, StreamClient, StreamRequest};

use crate::{Capture, DeviceInfo};

/// What stands before the name of a stream.
pub(crate) const PREFIX: &str = "stream:";

const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
/// How often a stream that ended is looked for.
const AGAIN: Duration = Duration::from_secs(1);
/// Longest wait in one read, so that a stop is noticed.
const LONGEST_READ: Duration = Duration::from_millis(100);
/// Blocks between the reader and the modem. The source counts what does not
/// fit its own queue behind this one.
const HELD: usize = 64;

enum Heard {
    Samples(Vec<f32>),
    Lost(String),
    /// The stream cannot be used any more.
    Over(String),
}

/// A receive stream as an input.
pub(crate) struct StreamCapture {
    rate: u32,
    news: Receiver<Heard>,
    held: Vec<f32>,
    at: usize,
}

fn other(text: impl Into<String>) -> io::Error {
    io::Error::other(text.into())
}

fn folder() -> io::Result<PathBuf> {
    fathom_stream::streams_dir().ok_or_else(|| other("this user has no data folder"))
}

fn connect(dir: &Path, name: &str) -> io::Result<StreamClient> {
    let named = find_stream(dir, name)?;
    let mut request = StreamRequest::new("FathomModem", Payload::Audio);
    request.queue_blocks = fathom_stream::MAX_QUEUE_BLOCKS;
    StreamClient::connect(named.addr, &request, CONNECT_TIMEOUT)
        .map_err(|e| other(format!("receive stream {name}: {e}")))
}

/// The streams with audio that run now.
pub(crate) fn devices() -> Vec<DeviceInfo> {
    folder()
        .and_then(|dir| named_streams(&dir))
        .unwrap_or_default()
        .into_iter()
        .filter_map(|one| {
            let rate = one.rate(Payload::Audio)?;
            Some(DeviceInfo {
                name: format!("{PREFIX}{}", one.name),
                description: format!("{}, {rate} Hz", one.from),
                input: true,
                output: false,
            })
        })
        .collect()
}

impl StreamCapture {
    pub(crate) fn open(name: &str) -> io::Result<Self> {
        Self::open_in(folder()?, name)
    }

    fn open_in(dir: PathBuf, name: &str) -> io::Result<Self> {
        let client = connect(&dir, name)?;
        let rate = client.agreement().sample_rate;
        let (tell, news) = mpsc::sync_channel(HELD);
        let name = name.to_string();
        // It ends with the process, or when it next hears something after
        // this input is dropped.
        thread::Builder::new()
            .name("audio-stream".into())
            .spawn(move || {
                follow(client, &dir, &name, &tell);
            })?;
        Ok(Self {
            rate,
            news,
            held: Vec::new(),
            at: 0,
        })
    }
}

/// Read the stream, and look for it again whenever it ends. `None` once
/// nobody listens.
fn follow(
    mut client: StreamClient,
    dir: &Path,
    name: &str,
    tell: &SyncSender<Heard>,
) -> Option<()> {
    let rate = client.agreement().sample_rate;
    loop {
        let why = listen(&mut client, tell)?;
        let text = format!("{why}; waiting for the receive stream {name}");
        tell.send(Heard::Lost(text)).ok()?;
        client = loop {
            thread::sleep(AGAIN);
            // Also finds out whether anybody still listens.
            tell.send(Heard::Samples(Vec::new())).ok()?;
            if let Ok(client) = connect(dir, name) {
                break client;
            }
        };
        let new = client.agreement().sample_rate;
        if new != rate {
            let text = format!("the receive stream {name} now runs at {new} Hz and not at {rate}");
            let _ = tell.send(Heard::Over(text));
            return None;
        }
        let text = format!("the receive stream {name} is back");
        tell.send(Heard::Lost(text)).ok()?;
    }
}

/// Pass on what is heard until the stream ends, and say why it did.
fn listen(client: &mut StreamClient, tell: &SyncSender<Heard>) -> Option<String> {
    let mut epoch = None;
    loop {
        match client.next_event() {
            Ok(Some(Event::Block(block))) => {
                let moved = epoch.is_some_and(|epoch| epoch != block.epoch);
                if epoch.is_some() && (moved || block.discontinuity) {
                    let what = if moved {
                        "the receiver was tuned"
                    } else {
                        "the receiver left audio out"
                    };
                    tell.send(Heard::Lost(what.into())).ok()?;
                }
                epoch = Some(block.epoch);
                tell.send(Heard::Samples(block.values)).ok()?;
            }
            Ok(Some(Event::Gap { samples, .. })) => {
                let text = format!("{samples} samples came too fast and were lost");
                tell.send(Heard::Lost(text)).ok()?;
            }
            Ok(Some(Event::Ended(why))) => return Some(format!("the stream ended: {why}")),
            Ok(None) => return Some("the stream was closed".into()),
            Err(e) => return Some(e.to_string()),
        }
    }
}

impl Capture for StreamCapture {
    fn rate(&self) -> u32 {
        self.rate
    }

    fn read(&mut self, out: &mut [f32]) -> io::Result<usize> {
        if self.at == self.held.len() {
            match self.news.recv_timeout(LONGEST_READ) {
                Ok(Heard::Samples(samples)) => (self.held, self.at) = (samples, 0),
                Ok(Heard::Lost(why)) => {
                    return Err(io::Error::new(io::ErrorKind::Interrupted, why))
                }
                Ok(Heard::Over(why)) => return Err(other(why)),
                Err(RecvTimeoutError::Timeout) => return Ok(0),
                Err(RecvTimeoutError::Disconnected) => return Err(other("the stream is over")),
            }
        }
        let n = out.len().min(self.held.len() - self.at);
        out[..n].copy_from_slice(&self.held[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use fathom_stream::{name_stream, Block, StreamOffer, StreamServer};

    use super::*;

    fn block(epoch: u64, start: u64, value: f32) -> Block {
        Block {
            epoch,
            start_sample: start,
            center_hz: None,
            utc_ns: None,
            gain_db: None,
            clipped: 0,
            discontinuity: false,
            payload: Payload::Audio,
            values: vec![value; 100],
        }
    }

    /// The next samples, or what went wrong.
    fn next(input: &mut StreamCapture) -> io::Result<Vec<f32>> {
        let end = Instant::now() + Duration::from_secs(10);
        let mut out = [0.0; 1000];
        while Instant::now() < end {
            match input.read(&mut out)? {
                0 => {}
                n => return Ok(out[..n].to_vec()),
            }
        }
        panic!("nothing was heard");
    }

    #[test]
    fn a_stream_is_heard_by_its_name_and_again_after_it_was_away() {
        let dir = std::env::temp_dir().join(format!("fathommodem-stream-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let source = |rate| {
            let offers = vec![StreamOffer::new(Payload::Audio, rate)];
            let server = StreamServer::bind("127.0.0.1:0".parse().unwrap(), offers).unwrap();
            let listing = name_stream(&dir, "Receiver one", "a test", &server).unwrap();
            (server, listing)
        };
        assert!(StreamCapture::open_in(dir.clone(), "Receiver one").is_err());
        let (server, listing) = source(12_000);
        let mut input = StreamCapture::open_in(dir.clone(), "receiver ONE").unwrap();
        assert_eq!(input.rate(), 12_000);
        assert!(server.wait_for_clients(1, Duration::from_secs(5)));
        // Quiet is no fault, and a read comes back so that a stop is seen.
        assert_eq!(input.read(&mut [0.0; 10]).unwrap(), 0);
        server.publish(block(1, 0, 0.25)).unwrap();
        assert_eq!(next(&mut input).unwrap(), vec![0.25; 100]);
        server.publish(block(2, 100, 0.5)).unwrap();
        let tuned = next(&mut input).unwrap_err();
        assert_eq!(tuned.kind(), io::ErrorKind::Interrupted);
        assert_eq!(next(&mut input).unwrap(), vec![0.5; 100]);
        drop((listing, server));
        let gone = next(&mut input).unwrap_err();
        assert_eq!(gone.kind(), io::ErrorKind::Interrupted);
        let (server, listing) = source(12_000);
        let back = next(&mut input).unwrap_err().to_string();
        assert!(back.contains("is back"), "{back}");
        assert!(server.wait_for_clients(1, Duration::from_secs(5)));
        server.publish(block(1, 0, 0.75)).unwrap();
        assert_eq!(next(&mut input).unwrap(), vec![0.75; 100]);
        // At another rate everything would be at the wrong pitch.
        drop((listing, server));
        assert_eq!(
            next(&mut input).unwrap_err().kind(),
            io::ErrorKind::Interrupted
        );
        let _source = source(48_000);
        let over = next(&mut input).unwrap_err();
        assert_ne!(over.kind(), io::ErrorKind::Interrupted);
        assert!(over.to_string().contains("48000"), "{over}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
