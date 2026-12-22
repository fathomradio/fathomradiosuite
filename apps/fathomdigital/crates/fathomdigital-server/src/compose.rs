//! Messages the operator sends from a window.
//!
//! One [`Order`] is one press of Send. It becomes audio before the station is
//! asked for the transmitter, and it keys once. Nothing here repeats, queues
//! or schedules.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use fathomdigital_core::{ModeEncoder, SampleRate};
use fathomdigital_modes::psk::PskEncoder;
use fathomdigital_modes::rtty::RttyEncoder;
/// Where the station of this computer listens.
pub use fathomdigital_rig::default_addr as station_addr;
use fathomdigital_rig::{install_tx_release, transmit_switch, Link, RigLink};
use serde::{Deserialize, Serialize};

use crate::receive::Keyboard;
use crate::transmit::{transmit, Card, Outcome, Playback, Silent, Timing};

/// Longest transmission that can be asked for.
pub const MAX_TX_S: u64 = 600;
/// How far the watchdog is set past the planned end.
const MARGIN: Duration = Duration::from_secs(2);

/// Where the audio goes.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Output {
    Default,
    Device {
        name: String,
    },
    /// Nowhere. For checking a station without a sound device.
    None,
}

/// One message to send, once.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Order {
    pub text: String,
    pub mode: String,
    pub center_hz: Option<f64>,
    #[serde(default)]
    pub reverse: bool,
    pub output: Output,
    /// Keyed only when no station runs.
    pub rigctld: Option<SocketAddr>,
    /// A longer message is refused, not cut.
    pub max_tx_s: u64,
}

/// How a transmission is going.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Sending {
    /// The transmitter was granted and is about to be keyed.
    Started {
        text: String,
        seconds: f64,
        /// What keys the radio.
        through: String,
    },
    /// Over, and the radio is unkeyed. `keyed` says whether it ever was.
    Ended {
        outcome: Ending,
        why: Option<String>,
        keyed: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Ending {
    Sent,
    Stopped,
    Watchdog,
    Station,
    Failed,
}

/// The audio of a message.
///
/// # Errors
///
/// The mode cannot send, or cannot carry this text.
fn encode(order: &Order, rate: SampleRate) -> Result<Vec<f32>, String> {
    if order.text.trim().is_empty() {
        return Err("there is nothing to send".into());
    }
    let signal = Keyboard::new(&order.mode, order.center_hz, None, order.reverse)?;
    let mut encoder: Box<dyn ModeEncoder> = match signal {
        Keyboard::Rtty(config) => Box::new(RttyEncoder::new(config)),
        Keyboard::Psk(config) => Box::new(PskEncoder::new(config)),
    };
    let mut pcm = Vec::new();
    encoder
        .encode(&order.text, rate, &mut pcm)
        .map_err(|e| e.to_string())?;
    Ok(pcm)
}

fn run(
    order: &Order,
    station: SocketAddr,
    stop: &AtomicBool,
    started: &mut dyn FnMut(Sending),
) -> Result<Outcome, String> {
    // Everything that can fail without the radio comes first.
    let mut playback: Box<dyn Playback> = match &order.output {
        Output::None => Box::new(Silent::default()),
        Output::Default => Box::new(Card::open(None)?),
        Output::Device { name } => Box::new(Card::open(Some(name))?),
    };
    let samples = encode(order, playback.rate())?;
    let timing = Timing::default();
    let keyed = timing.keyed(samples.len(), playback.rate());
    let limit = order.max_tx_s.clamp(1, MAX_TX_S);
    if keyed > Duration::from_secs(limit) {
        return Err(format!(
            "this takes {:.0} s to send, and the limit is {limit} s",
            keyed.as_secs_f64().ceil()
        ));
    }
    if stop.load(Ordering::SeqCst) {
        return Ok(Outcome::Stopped);
    }
    let switch =
        transmit_switch(station, order.rigctld, keyed + MARGIN).map_err(|e| e.to_string())?;
    started(Sending::Started {
        text: order.text.clone(),
        seconds: keyed.as_secs_f64(),
        through: switch.describe(),
    });
    let mut rig = RigLink::new(Link::Standalone {
        reason: "only the transmitter is used".into(),
    });
    rig.arm(switch);
    // From here a kill or a crash unkeys.
    install_tx_release();
    transmit(&mut rig, playback.as_mut(), &samples, timing, stop)
}

/// One transmission on its own thread. Dropping it stops it and waits until
/// the radio is unkeyed.
pub struct Sender {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Sender {
    /// Send `order` through the station at `station`. `sink` hears how it goes.
    #[must_use]
    pub fn start(
        order: Order,
        station: SocketAddr,
        mut sink: impl FnMut(Sending) + Send + 'static,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let thread = thread::spawn(move || {
            let mut keyed = false;
            let result = run(&order, station, &stopped, &mut |news| {
                keyed = true;
                sink(news);
            });
            let (outcome, why) = match result {
                Ok(Outcome::Sent) => (Ending::Sent, None),
                Ok(Outcome::Stopped) => (Ending::Stopped, None),
                Ok(Outcome::Watchdog) => (Ending::Watchdog, None),
                Ok(Outcome::Station) => (Ending::Station, None),
                Err(why) => (Ending::Failed, Some(why)),
            };
            sink(Sending::Ended {
                outcome,
                why,
                keyed,
            });
        });
        Self {
            stop,
            thread: Some(thread),
        }
    }

    /// End the transmission now.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    #[must_use]
    pub fn is_over(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }
}

impl Drop for Sender {
    fn drop(&mut self) {
        self.stop();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{channel, Receiver};

    use fathom_rig::ptt::FakePtt;
    use fathom_stationd::{Config, Running};

    use super::*;

    fn station(passive_rx: bool) -> (Running, FakePtt) {
        let fake = FakePtt::new();
        let config = Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            passive_rx,
            ..Config::default()
        };
        let ptt = (!passive_rx).then(|| Box::new(fake.clone()) as Box<dyn fathom_rig::Ptt>);
        (fathom_stationd::start_with(config, ptt).unwrap(), fake)
    }

    fn order(text: &str) -> Order {
        serde_json::from_value(serde_json::json!({
            "text": text, "mode": "rtty-75", "center_hz": 2210, "output": {"kind": "none"},
            "rigctld": null, "max_tx_s": 30,
        }))
        .unwrap()
    }

    fn send(order: Order, station: &Running) -> (Sender, Receiver<Sending>) {
        let (tell, news) = channel();
        let sender = Sender::start(order, station.addr(), move |n| {
            let _ = tell.send(n);
        });
        (sender, news)
    }

    fn next(news: &Receiver<Sending>) -> Sending {
        news.recv_timeout(Duration::from_secs(10)).unwrap()
    }

    fn keys(fake: &FakePtt) -> usize {
        fake.log().iter().filter(|(on, _)| *on).count()
    }

    #[test]
    fn a_message_keys_once_and_reports_its_end() {
        let (station, fake) = station(false);
        let (_sender, news) = send(order("DE N0CALL"), &station);
        let Sending::Started { text, seconds, .. } = next(&news) else {
            panic!("not started");
        };
        assert_eq!(text, "DE N0CALL");
        assert!((1.0..3.0).contains(&seconds), "{seconds}");
        let end = Sending::Ended {
            outcome: Ending::Sent,
            why: None,
            keyed: true,
        };
        assert_eq!(next(&news), end);
        assert!(!fake.is_keyed());
        assert_eq!(keys(&fake), 1);
    }

    #[test]
    fn a_stop_and_a_closed_window_unkey_at_once() {
        for close in [false, true] {
            let (station, fake) = station(false);
            let (sender, news) = send(order(&"N0CALL ".repeat(15)), &station);
            next(&news);
            while !fake.is_keyed() {
                thread::sleep(Duration::from_millis(5));
            }
            let begun = std::time::Instant::now();
            if close {
                drop(sender);
            } else {
                sender.stop();
            }
            let Sending::Ended { outcome, .. } = next(&news) else {
                panic!("not ended");
            };
            assert_eq!(outcome, Ending::Stopped);
            assert!(begun.elapsed() < Duration::from_secs(1));
            assert!(!fake.is_keyed());
        }
    }

    #[test]
    fn what_cannot_be_sent_never_keys() {
        let (open, fake) = station(false);
        let long = order(&"N0CALL ".repeat(60));
        let mut unknown = order("K");
        unknown.mode = "packet-1200".into();
        for (order, expected) in [
            (long, "the limit is 30 s"),
            (order(" \n"), "nothing to send"),
            (unknown, "not one of the keyboard modes"),
        ] {
            let (_sender, news) = send(order, &open);
            let Sending::Ended {
                outcome: Ending::Failed,
                why: Some(why),
                keyed: false,
            } = next(&news)
            else {
                panic!("{expected}");
            };
            assert!(why.contains(expected), "{why}");
        }
        assert_eq!(keys(&fake), 0);

        // A station that only receives says no, and nothing else is tried.
        let (passive, _) = station(true);
        let (_sender, news) = send(order("K"), &passive);
        let Sending::Ended { outcome, keyed, .. } = next(&news) else {
            panic!("not ended");
        };
        assert_eq!((outcome, keyed), (Ending::Failed, false));
    }
}
