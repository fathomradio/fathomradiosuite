// SPDX-License-Identifier: GPL-2.0-or-later

//! Sound for a network radio that transmits: from a sound input to the radio's
//! network audio, only while the station says that its transmitter is keyed.
//!
//! The station owns push-to-talk. Nothing here asks for the lease, keys or
//! unkeys. It opens and closes a gate: without a station, before the first key
//! and as soon as the station says that the key ended, no sound leaves. What
//! comes in while the gate is closed is thrown away and never sent later.
//!
//! The sound comes from an input that the operator names, such as the monitor
//! of a virtual sound card that the sending app plays to. A receive stream is
//! never a source, so nothing that was received goes back on the air this way.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use fathom_ipc::{open, ConnectOptions, Session, StationLink, SuiteEvent, SuitePeer};
use fathom_stream::{Block, Payload, StreamOffer, StreamServer};

use crate::card::Ear;
use crate::net;
use crate::run::{tcp_send, SendTo, Sender, Tcp};
use crate::{Coding, Format};

/// How often the input is read and the station heard.
const TICK: Duration = Duration::from_millis(10);
/// Between attempts to reach a station.
const AGAIN: Duration = Duration::from_secs(2);
/// How the sound goes to the radio.
#[derive(Debug, Clone)]
pub enum Way {
    /// As RTP. The stream in it is not used.
    Rtp {
        /// Where to and how. `stream` is replaced.
        to: SendTo,
        /// The payload type that the radio expects.
        payload_type: u8,
    },
    /// As plain samples over TCP. The stream in it is not used.
    Tcp(Tcp),
}

type Teller<'a, 'b> = &'a Mutex<&'b mut (dyn FnMut(String) + Send + 'b)>;

fn tell(say: Teller<'_, '_>, text: String) {
    (say.lock().unwrap_or_else(|p| p.into_inner()))(text);
}

/// Send what `ear` hears while the station at `station` is keyed, until
/// `stop`. `started` gets the way it is sent.
///
/// # Errors
///
/// The input or the way out stopped, or cannot be used.
pub fn transmit(
    mut ear: impl Ear,
    way: Way,
    station: SocketAddr,
    stop: &AtomicBool,
    started: impl FnOnce(String),
    say: &mut (dyn FnMut(String) + Send),
) -> Result<(), String> {
    if !station.ip().is_loopback() {
        return Err(format!("the station at {station} is not on this computer"));
    }
    let rate = ear.rate();
    // Between the input and the senders, on this computer and without a name.
    let here = "127.0.0.1:0".parse().map_err(|_| "no address here")?;
    let inner = StreamServer::bind(here, vec![StreamOffer::new(Payload::Audio, rate)])
        .map_err(|e| e.to_string())?;
    let stream = inner.local_addr();
    let keyed = AtomicBool::new(false);
    let over = AtomicBool::new(false);
    let sender = match way {
        Way::Rtp { to, payload_type } => {
            net::one(to.to)?;
            let sender = Sender::open(SendTo {
                announce: false,
                stream,
                ..to
            })?
            .with_type(payload_type);
            let session = sender.session();
            started(format!(
                "{} at {} Hz, 1 channel, to {} port {} as type {}",
                session.format.coding.name(),
                rate,
                session.to,
                session.port,
                session.payload_type
            ));
            Ok(sender)
        }
        Way::Tcp(to) => {
            Format::new(Coding::L16, rate, 1)?;
            let order = if to.big { "highest" } else { "lowest" };
            started(format!(
                "signed 16-bit samples, {order} octet first, at {rate} Hz, 1 channel, {} {}",
                if to.waits { "waiting at" } else { "to" },
                to.at
            ));
            Err(Tcp { stream, ..to })
        }
    };
    let say = Mutex::new(say);
    let (say, keyed, over) = (&say, &keyed, &over);
    let ended = || stop.load(Ordering::SeqCst) || over.load(Ordering::SeqCst);
    let ended = &ended;
    thread::scope(|scope| {
        let out = scope.spawn(move || {
            let mut said = |text| tell(say, text);
            let done = match sender {
                Ok(sender) => sender.run(stop, &mut said).map(|_| ()),
                Err(tcp) => tcp_send(&tcp, stop, |_| {}, &mut said),
            };
            over.store(true, Ordering::SeqCst);
            done
        });
        scope.spawn(move || follow_key(station, keyed, ended, say));
        let heard = pump(&mut ear, keyed, &inner, ended);
        over.store(true, Ordering::SeqCst);
        inner.end("stopped");
        let sent = out
            .join()
            .unwrap_or_else(|_| Err("the sender stopped".into()));
        heard.and(sent)
    })
}

/// Pass on what comes in while the gate is open, and drop the rest.
fn pump(
    ear: &mut impl Ear,
    keyed: &AtomicBool,
    to: &StreamServer,
    ended: &impl Fn() -> bool,
) -> Result<(), String> {
    let (mut at, mut epoch, mut was) = (0, 0, false);
    let mut heard = Vec::new();
    while !ended() {
        heard.clear();
        ear.read(&mut heard)?;
        let open = keyed.load(Ordering::SeqCst);
        // What came before the key is not for the air, and neither is the
        // sound that lay in the input when it began.
        if open && was {
            for part in heard.chunks(4_800) {
                let _ = to.publish(Block {
                    epoch,
                    start_sample: at,
                    center_hz: None,
                    utc_ns: None,
                    gain_db: None,
                    clipped: part.iter().filter(|v| v.abs() >= 1.0).count() as u32,
                    discontinuity: false,
                    payload: Payload::Audio,
                    values: part.to_vec(),
                });
                at += part.len() as u64;
            }
        } else {
            at += heard.len() as u64;
            if open {
                epoch += 1;
            }
        }
        was = open;
        thread::sleep(TICK);
    }
    Ok(())
}

/// Keep `keyed` as the station says. Without a station nothing is keyed.
fn follow_key(
    station: SocketAddr,
    keyed: &AtomicBool,
    ended: &impl Fn() -> bool,
    say: Teller<'_, '_>,
) {
    let options = ConnectOptions {
        addr: station,
        // The station lets one of these listen, and never ask to transmit.
        peer: SuitePeer::Plugin,
        client: "netaudio-transmit".into(),
        ..ConnectOptions::default()
    };
    let mut told = String::new();
    while !ended() {
        let why = match open(&options) {
            Ok(StationLink::Live(mut session)) => {
                tell(say, format!("The station at {station} says when to send"));
                told.clear();
                let why = hear_key(&mut session, keyed, ended);
                keyed.store(false, Ordering::SeqCst);
                why
            }
            Ok(StationLink::Standalone { reason }) => reason,
            Err(e) => e.to_string(),
        };
        if ended() {
            return;
        }
        if why != told {
            tell(
                say,
                format!("Nothing is sent, because there is no station: {why}"),
            );
            told = why;
        }
        let until = Instant::now() + AGAIN;
        while Instant::now() < until && !ended() {
            thread::sleep(TICK);
        }
    }
}

/// Why the link ended.
fn hear_key(session: &mut Session, keyed: &AtomicBool, ended: &impl Fn() -> bool) -> String {
    while !ended() {
        match session.recv_timeout(TICK) {
            Ok(Some(SuiteEvent::PttState { keyed: now, .. })) => {
                keyed.store(now, Ordering::SeqCst);
            }
            Ok(Some(SuiteEvent::PttReleased { .. })) => keyed.store(false, Ordering::SeqCst),
            Ok(_) => {}
            Err(e) => return e.to_string(),
        }
    }
    String::new()
}
