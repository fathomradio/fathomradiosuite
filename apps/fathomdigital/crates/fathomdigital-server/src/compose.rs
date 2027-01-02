//! Messages the operator sends from a window.
//!
//! One [`Order`] is one press of Send. It becomes audio before the station is
//! asked for the transmitter, and it keys once. Nothing here repeats or
//! answers. A message of FT8, FT4, JS8, WSPR, JT65, JT9 or JT4 waits for its period, and
//! each period needs another order. `web/sequence.ts` writes the next one for
//! a contact that the operator began.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use fathom_client::StationAt;
use fathomdigital_core::{ModeEncoder, SampleRate};
use fathomdigital_modes::ft::FtEncoder;
use fathomdigital_modes::hell::HellEncoder;
use fathomdigital_modes::jt::JtEncoder;
use fathomdigital_modes::psk::PskEncoder;
use fathomdigital_modes::rsid;
use fathomdigital_modes::rtty::RttyEncoder;
use fathomdigital_modes::sstv::SstvMode;
use fathomdigital_modes::tones::TonesEncoder;
use fathomdigital_modes::wspr::{self, WsprEncoder};
use fathomdigital_modes::{ft_mode, jt_mode};
use fathomdigital_rig::{install_tx_release, transmit_switch, Link, PttSwitch, RigLink};
use serde::{Deserialize, Serialize};

use crate::hamdrm::Parcel;
use crate::microphone::Microphone;
use crate::pictures;
use crate::receive::{now_ms, Keyboard, MAX_CLOCK_MS};
use crate::transmit::{transmit, transmit_from, Card, Outcome, Playback, Silent, Timing};
use crate::turn::{self, Slot, Turn};

/// The mode of an [`Order`] that is only a tone, to set the level or the tuner by.
pub const TUNE: &str = "tune";
const TUNE_HZ: f64 = 1_900.0;
/// With the time to key and unkey it stays below 30 seconds.
const TUNE_S: f64 = 29.0;

/// The mode of an [`Order`] that sends what the operator says.
const VOICE: &str = "freedv";

/// Longest transmission that can be asked for.
pub const MAX_TX_S: u64 = 600;
/// How far the watchdog is set past the planned end.
const MARGIN: Duration = Duration::from_secs(2);
/// What is still sent after the last word: the end of the over, what waits for
/// the sound device, and the time to unkey.
const AFTER_SPEECH: Duration = Duration::from_millis(1_000);
/// How long before a period the transmitter is asked for.
const ASK_AHEAD: Duration = Duration::from_secs(1);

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
    /// The period of an FT8, FT4, JS8, WSPR, JT65, JT9 or JT4 message.
    #[serde(default)]
    pub turn: Turn,
    /// What to add to this computer's clock to get UTC, for those periods.
    #[serde(default)]
    pub clock_ms: i64,
    #[serde(default)]
    pub reverse: bool,
    pub output: Output,
    /// Keyed only when no station runs.
    pub rigctld: Option<SocketAddr>,
    /// For a picture mode: red, green and blue of every pixel in base64, in
    /// the size of the mode. `text` then only says what is on it.
    #[serde(default)]
    pub picture: Option<String>,
    /// For a digital picture, how it is sent. `picture` is then its file.
    #[serde(default)]
    pub parcel: Option<Parcel>,
    /// Name the mode with its RSID first. A mode without a number has none.
    #[serde(default)]
    pub announce: bool,
    /// Begin a line of its own and end with a space, so that it stands apart
    /// from noise on the other station's screen. For RTTY and PSK.
    #[serde(default)]
    pub own_line: bool,
    /// For digital voice, where the speech comes from. It is sent until the
    /// operator is done or the limit is reached. `text` is not used.
    #[serde(default)]
    pub microphone: Option<Output>,
    /// A longer message is refused, not cut.
    pub max_tx_s: u64,
}

/// How a transmission is going.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Sending {
    /// The message is ready and waits for its period. Nothing is keyed.
    /// `starts_ms` is by this computer's clock.
    Waiting { text: String, starts_ms: i64 },
    /// The transmitter was granted and is about to be keyed.
    Started {
        text: String,
        /// For speech, the longest that it can take.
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
    if order.mode == TUNE {
        return Ok(tone(rate));
    }
    if order.mode == "hamdrm" {
        let file = order.picture.as_deref().ok_or("there is no picture")?;
        let parcel = order.parcel.as_ref().ok_or("there is no picture")?;
        return parcel.audio(file, rate);
    }
    if let Some(mode) = SstvMode::named(&order.mode) {
        let rgb = order.picture.as_deref().ok_or("there is no picture")?;
        return pictures::audio(mode, rgb, rate);
    }
    if let Some(mode) = ft_mode(&order.mode) {
        let center = order.center_hz.unwrap_or(1_500.0);
        if !(100.0..=3_900.0).contains(&center) {
            return Err("choose a place between 100 and 3900 Hz".into());
        }
        return FtEncoder::new(mode, center - mode.width_hz() / 2.0)
            .signal(&order.text, rate)
            .map_err(|e| e.to_string());
    }
    if let Some(mode) = jt_mode(&order.mode) {
        let half = mode.width_hz() / 2.0;
        let center = order.center_hz.unwrap_or(mode.usual_hz() + half);
        let (low, high) = ((100.0 + half).ceil(), (3_900.0 - half).floor());
        if !(low..=high).contains(&center) {
            return Err(format!("choose a place between {low} and {high} Hz"));
        }
        return JtEncoder::new(mode, center - half)
            .signal(&order.text, rate)
            .map_err(|e| e.to_string());
    }
    if order.mode == "wspr" {
        let center = order.center_hz.unwrap_or(wspr::USUAL_HZ);
        if !(1_400.0..=1_600.0).contains(&center) {
            return Err("WSPR is sent between 1400 and 1600 Hz".into());
        }
        return WsprEncoder::new(center)
            .signal(&order.text, rate)
            .map_err(|e| e.to_string());
    }
    let signal = Keyboard::new(&order.mode, order.center_hz, None, order.reverse)?;
    let center = signal.center_hz();
    let mut encoder: Box<dyn ModeEncoder> = match signal {
        Keyboard::Rtty(config) => Box::new(RttyEncoder::new(config)),
        Keyboard::Psk(config) => Box::new(PskEncoder::new(config)),
        Keyboard::Tones(config) => Box::new(TonesEncoder::new(config)),
        Keyboard::Hell(config) => Box::new(HellEncoder::new(config)),
    };
    let mut pcm = if order.announce {
        rsid::before(&order.mode, center, order.reverse, rate).unwrap_or_default()
    } else {
        Vec::new()
    };
    let apart = order.own_line && (order.mode.starts_with("rtty") || order.mode.contains("psk"));
    let text = if apart {
        format!("\n{} ", order.text.trim())
    } else {
        order.text.clone()
    };
    encoder
        .encode(&text, rate, &mut pcm)
        .map_err(|e| e.to_string())?;
    Ok(pcm)
}

fn tone(rate: SampleRate) -> Vec<f32> {
    let hz = f64::from(rate.hz());
    let count = (TUNE_S * hz) as usize;
    // Without a click at either end.
    let edge = hz / 100.0;
    (0..count)
        .map(|n| {
            let soft = (n.min(count - n) as f64 / edge).min(1.0);
            (0.8 * soft * (std::f64::consts::TAU * TUNE_HZ * n as f64 / hz).sin()) as f32
        })
        .collect()
}

fn playback(output: &Output) -> Result<Box<dyn Playback>, String> {
    Ok(match output {
        Output::None => Box::new(Silent::default()),
        Output::Default => Box::new(Card::open(None)?),
        Output::Device { name } => Box::new(Card::open(Some(name))?),
    })
}

fn armed(switch: PttSwitch) -> RigLink {
    let mut rig = RigLink::new(Link::Standalone {
        reason: "only the transmitter is used".into(),
    });
    rig.arm(switch);
    // From here a kill or a crash unkeys.
    install_tx_release();
    rig
}

/// Send what the operator says until `done` or the limit, and then the end of
/// the over. `stop` ends it at once.
fn speak(
    order: &Order,
    station: impl Into<StationAt>,
    timing: Timing,
    stop: &AtomicBool,
    done: &Arc<AtomicBool>,
    news: &mut dyn FnMut(Sending),
) -> Result<Outcome, String> {
    let from = order.microphone.as_ref().ok_or("choose a microphone")?;
    let mut playback = playback(&order.output)?;
    let limit = Duration::from_secs(order.max_tx_s.clamp(1, MAX_TX_S));
    let most = limit.saturating_sub(AFTER_SPEECH);
    let mut speech = Microphone::open(from, playback.rate(), most, Arc::clone(done))?;
    if stop.load(Ordering::SeqCst) || !speech.wake(stop)? {
        return Ok(Outcome::Stopped);
    }
    let switch =
        transmit_switch(station, order.rigctld, limit + MARGIN).map_err(|e| e.to_string())?;
    news(Sending::Started {
        text: String::new(),
        seconds: limit.as_secs_f64(),
        through: switch.describe(),
    });
    let mut rig = armed(switch);
    transmit_from(
        &mut rig,
        playback.as_mut(),
        &mut || speech.next(),
        timing,
        stop,
    )
}

/// Send `order` and wait for its end. `news` hears how it goes until then.
///
/// # Errors
///
/// Why it was not sent, or not to its end. The radio is unkeyed.
pub fn send(
    order: &Order,
    station: impl Into<StationAt>,
    timing: Timing,
    stop: &AtomicBool,
    news: &mut dyn FnMut(Sending),
) -> Result<Outcome, String> {
    if order.mode == VOICE {
        return speak(order, station, timing, stop, &Arc::default(), news);
    }
    // Everything that can fail without the radio comes first.
    let mut playback = playback(&order.output)?;
    let mut samples = encode(order, playback.rate())?;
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
    if order.clock_ms.abs() > MAX_CLOCK_MS {
        return Err("the clock is too far off. Set it in the system".into());
    }
    let utc_ms = || now_ms() + order.clock_ms;
    let lead_ms = timing.lead.as_millis() as i64;
    let slot = Slot::named(&order.mode);
    let period = slot.map(|slot| (slot, turn::next(slot, order.turn, utc_ms() + lead_ms)));
    if let Some((_, start)) = period {
        news(Sending::Waiting {
            text: order.text.clone(),
            starts_ms: start - order.clock_ms,
        });
        let ask = start - lead_ms - ASK_AHEAD.as_millis() as i64;
        if !turn::wait(ask, &utc_ms, stop) {
            return Ok(Outcome::Stopped);
        }
    }
    let switch = transmit_switch(station, order.rigctld, keyed + ASK_AHEAD + MARGIN)
        .map_err(|e| e.to_string())?;
    if let Some((slot, start)) = period {
        if !turn::wait(start - lead_ms, &utc_ms, stop) {
            return Ok(Outcome::Stopped);
        }
        let first = utc_ms() + lead_ms;
        samples = turn::from_now(&samples, playback.rate(), slot, start, first)?;
    }
    news(Sending::Started {
        text: order.text.clone(),
        seconds: timing.keyed(samples.len(), playback.rate()).as_secs_f64(),
        through: switch.describe(),
    });
    let mut rig = armed(switch);
    transmit(&mut rig, playback.as_mut(), &samples, timing, stop)
}

/// One transmission on its own thread. Dropping it stops it and waits until
/// the radio is unkeyed.
pub struct Sender {
    stop: Arc<AtomicBool>,
    done: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Sender {
    /// Send `order` through the station at `station`. `sink` hears how it goes.
    #[must_use]
    pub fn start(
        order: Order,
        station: impl Into<StationAt>,
        mut sink: impl FnMut(Sending) + Send + 'static,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let done = Arc::new(AtomicBool::new(false));
        let over = Arc::clone(&done);
        let station = station.into();
        let thread = thread::spawn(move || {
            let mut keyed = false;
            let timing = Timing::default();
            let mut tell = |news| {
                keyed = matches!(news, Sending::Started { .. });
                sink(news);
            };
            let result = if order.mode == VOICE {
                speak(&order, station, timing, &stopped, &over, &mut tell)
            } else {
                send(&order, station, timing, &stopped, &mut tell)
            };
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
            done,
            thread: Some(thread),
        }
    }

    /// The operator said everything. Digital voice goes on for the moment that
    /// it takes to say so to the other station.
    pub fn done(&self) {
        self.done.store(true, Ordering::SeqCst);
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

    use fathomdigital_modes::ft::FtMode;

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

    fn ask(order: Order, station: &Running) -> (Sender, Receiver<Sending>) {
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
        let (_sender, news) = ask(order("DE N0CALL"), &station);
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
    fn speech_ends_with_the_end_of_an_over_or_at_once_or_at_the_limit() {
        let (station, fake) = station(false);
        let voice = |max_tx_s: u64| Order {
            mode: VOICE.into(),
            microphone: Some(Output::None),
            max_tx_s,
            ..order("")
        };
        let ended = |outcome| Sending::Ended {
            outcome,
            why: None,
            keyed: true,
        };
        let (sender, news) = ask(voice(30), &station);
        assert!(matches!(next(&news), Sending::Started { seconds, .. } if seconds == 30.0));
        thread::sleep(Duration::from_millis(300));
        assert!(fake.is_keyed());
        sender.done();
        assert_eq!(next(&news), ended(Ending::Sent));
        assert!(!fake.is_keyed());

        let (sender, news) = ask(voice(30), &station);
        next(&news);
        thread::sleep(Duration::from_millis(300));
        sender.stop();
        assert_eq!(next(&news), ended(Ending::Stopped));
        assert!(!fake.is_keyed());

        // The limit ends it in good order, before the watchdog.
        let (_sender, news) = ask(voice(2), &station);
        next(&news);
        assert_eq!(next(&news), ended(Ending::Sent));
        assert!(!fake.is_keyed());
        assert_eq!(keys(&fake), 3);

        let mut order = voice(30);
        order.microphone = None;
        let (_sender, news) = ask(order, &station);
        assert!(matches!(
            next(&news),
            Sending::Ended {
                outcome: Ending::Failed,
                keyed: false,
                ..
            }
        ));
        assert_eq!(keys(&fake), 3);
    }

    #[test]
    fn a_picture_keys_once_and_a_stop_unkeys() {
        let (station, fake) = station(false);
        let (w, h) = SstvMode::Robot36.size();
        let mut order = Order {
            mode: "robot-36".into(),
            picture: Some(crate::base64::encode(&vec![90; w * h * 3])),
            max_tx_s: 60,
            ..order("Robot 36: CQ N0CALL")
        };
        let (sender, news) = ask(order.clone(), &station);
        let Sending::Started { seconds, .. } = next(&news) else {
            panic!("not started");
        };
        assert!((36.0..39.0).contains(&seconds), "{seconds}");
        // `Started` comes just before the key.
        while !fake.is_keyed() {
            thread::sleep(Duration::from_millis(5));
        }
        sender.stop();
        assert!(matches!(
            next(&news),
            Sending::Ended {
                outcome: Ending::Stopped,
                keyed: true,
                ..
            }
        ));
        assert!(!fake.is_keyed());
        assert_eq!(keys(&fake), 1);
        // Too long, of another size, or none at all: nothing is keyed.
        for (limit, picture, words) in [
            (30, order.picture.clone(), "the limit is 30 s"),
            (60, Some("AAAA".into()), "320 by 240"),
            (60, Some("?".into()), "not whole"),
            (60, None, "no picture"),
        ] {
            order.max_tx_s = limit;
            order.picture = picture;
            let (_sender, news) = ask(order.clone(), &station);
            let Sending::Ended {
                outcome: Ending::Failed,
                why: Some(why),
                keyed: false,
            } = next(&news)
            else {
                panic!("sent");
            };
            assert!(why.contains(words), "{why}");
        }
        assert_eq!(keys(&fake), 1);
    }

    #[test]
    fn a_digital_picture_goes_out_as_a_file() {
        let mut order = Order {
            mode: "hamdrm".into(),
            picture: Some(crate::base64::encode(&[7; 900])),
            ..order("HamDRM: CQ N0CALL")
        };
        assert!(encode(&order, SampleRate::HZ_48K).is_err());
        order.parcel = Some(Parcel {
            robustness: 'b',
            points: 16,
            spare: 1,
            call: "N0CALL".into(),
            name: "cq.jpg".into(),
        });
        let pcm = encode(&order, SampleRate::HZ_48K).unwrap();
        let told = order.parcel.as_ref().unwrap().seconds(900).unwrap();
        assert!((pcm.len() as f64 / 48_000.0 - told).abs() < 0.01);
    }

    #[test]
    fn a_message_names_its_mode_first_when_asked() {
        let rate = SampleRate::HZ_12K;
        let mut order = order("DE N0CALL");
        let plain = encode(&order, rate).unwrap();
        order.announce = true;
        let pcm = encode(&order, rate).unwrap();
        assert!(pcm.ends_with(&plain) && pcm.len() > plain.len() + 16_000);
        let mut heard = Vec::new();
        (rsid::Receiver::new().push(&pcm, rate, &mut heard)).unwrap();
        assert_eq!(heard.len(), 1);
        assert_eq!(heard[0].named.mode, Some("rtty-75"));
        assert!((heard[0].centre_hz - 2_210.0).abs() < 2.0, "{heard:?}");
        // The list has no number for this one.
        order.mode = "hell-smt".into();
        let announced = encode(&order, rate).unwrap();
        order.announce = false;
        assert_eq!(announced, encode(&order, rate).unwrap());
    }

    #[test]
    fn the_tune_tone_is_1900_hz_and_below_30_seconds() {
        let mut order = order("Tune tone");
        order.mode = TUNE.into();
        let rate = SampleRate::HZ_12K;
        let pcm = encode(&order, rate).unwrap();
        assert!(Timing::default().keyed(pcm.len(), rate) <= Duration::from_secs(30));
        let ups = pcm.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        assert!((ups as f64 / TUNE_S - TUNE_HZ).abs() < 0.2, "{ups}");
    }

    #[test]
    fn a_stop_and_a_closed_window_unkey_at_once() {
        for close in [false, true] {
            let (station, fake) = station(false);
            let (sender, news) = ask(order(&"N0CALL ".repeat(15)), &station);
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
        let mut off = ft4("CQ K1ABC FN31");
        off.clock_ms = 60_000;
        let mut unknown = order("K");
        unknown.mode = "packet-1200".into();
        let slow = |text: &str, mode: &str, hz: f64| Order {
            mode: mode.into(),
            center_hz: Some(hz),
            max_tx_s: 60,
            ..order(text)
        };
        for (order, expected) in [
            (slow("CQ K1ABC FN31", "wspr", 1_500.0), "does not fit"),
            (slow("K1ABC FN31 37", "wspr", 1_000.0), "1400 and 1600"),
            (slow("K1ABC FN31 37", "wspr", 1_500.0), "the limit is 60 s"),
            (slow("K1ABC K1ABD +05", "jt65-a", 1_500.0), "13 characters"),
            (slow("CQ K1ABC FN31", "jt9-h", 900.0), "between 990 and"),
            (long, "the limit is 30 s"),
            (order(" \n"), "nothing to send"),
            (off, "clock is too far off"),
            (unknown, "not one of the keyboard modes"),
        ] {
            let (_sender, news) = ask(order, &open);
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
        let (_sender, news) = ask(order("K"), &passive);
        let Sending::Ended { outcome, keyed, .. } = next(&news) else {
            panic!("not ended");
        };
        assert_eq!((outcome, keyed), (Ending::Failed, false));
    }

    fn ft4(text: &str) -> Order {
        let mut order = order(text);
        order.mode = "ft4".into();
        order
    }

    #[test]
    fn a_message_waits_for_its_period_and_keys_once() {
        for clock_ms in [0, -1_300] {
            keys_once(clock_ms);
        }
    }

    /// `clock_ms` is what this computer's clock lacks.
    fn keys_once(clock_ms: i64) {
        let (station, fake) = station(false);
        let mut order = ft4("K1ABC K1ABD RR73");
        order.clock_ms = clock_ms;
        let (_sender, news) = ask(order, &station);
        let Sending::Waiting { starts_ms, .. } = next(&news) else {
            panic!("not waiting");
        };
        assert_eq!((starts_ms + clock_ms) % 7_500, 500);
        let Sending::Started { seconds, .. } = next(&news) else {
            panic!("not started");
        };
        // Keyed 100 ms before the signal, or at once when it is joined.
        let early = starts_ms - now_ms();
        assert!((-1_700..=120).contains(&early), "{early}");
        assert!((4.2..5.4).contains(&seconds), "{seconds}");
        let ended = next(&news);
        let Sending::Ended { outcome, .. } = &ended else {
            panic!("not ended");
        };
        assert_eq!(*outcome, Ending::Sent, "{ended:?}");
        assert!(!fake.is_keyed());
        assert_eq!(keys(&fake), 1);
        // The next period is not used without another order.
        thread::sleep(Duration::from_millis(100));
        assert!(news.try_recv().is_err());
    }

    #[test]
    #[ignore = "takes up to two minutes"]
    fn a_minute_is_sent_once_from_its_start() {
        sent_once("K1ABD K1ABC -12", "jt65-a", 61_000, 41.0..47.5);
    }

    #[test]
    #[ignore = "takes up to four minutes"]
    fn wspr_is_sent_once_from_the_start_of_two_minutes() {
        sent_once("K1ABC FN31 37", "wspr", 122_000, 105.0..111.5);
    }

    /// Waits for the period and sends in real time.
    fn sent_once(text: &str, mode: &str, after_ms: i64, length_s: std::ops::Range<f64>) {
        let (station, fake) = station(false);
        let mut order = order(text);
        order.mode = mode.into();
        order.center_hz = Some(1_500.0);
        order.max_tx_s = 120;
        let period = Slot::named(mode).map(|slot| turn::next(slot, Turn::Next, 0));
        let period = after_ms - period.unwrap();
        let (tell, news) = channel();
        let sender = Sender::start(order, station.addr(), move |n| drop(tell.send(n)));
        let wait = Duration::from_secs(130);
        let Ok(Sending::Waiting { starts_ms, .. }) = news.recv_timeout(wait) else {
            panic!("not waiting");
        };
        assert_eq!(starts_ms % period, after_ms - period);
        let started = news.recv_timeout(wait);
        let Ok(Sending::Started { seconds, .. }) = started else {
            panic!("not started: {started:?}");
        };
        assert!(length_s.contains(&seconds), "{seconds}");
        let Ok(Sending::Ended { outcome, .. }) = news.recv_timeout(wait) else {
            panic!("not ended");
        };
        assert_eq!(outcome, Ending::Sent);
        assert!(sender.is_over() || !fake.is_keyed());
        assert_eq!(keys(&fake), 1);
        // Nothing goes on to the next period.
        thread::sleep(Duration::from_millis(100));
        assert!(news.try_recv().is_err());
    }

    #[test]
    fn a_stop_while_waiting_never_keys() {
        let (station, fake) = station(false);
        let mut later = ft4("CQ K1ABC FN31");
        // The period that is not the next one, so that there is time to stop.
        let soon = turn::next(FtMode::Ft4.into(), Turn::Next, now_ms());
        later.turn = if soon / 7_500 % 2 == 0 {
            Turn::Odd
        } else {
            Turn::Even
        };
        let (sender, news) = ask(later, &station);
        assert!(matches!(next(&news), Sending::Waiting { .. }));
        sender.stop();
        let Sending::Ended { outcome, keyed, .. } = next(&news) else {
            panic!("not ended");
        };
        assert_eq!((outcome, keyed), (Ending::Stopped, false));
        let (_sender, news) = ask(ft4("THIS IS TOO LONG TO SEND"), &station);
        assert!(matches!(next(&news), Sending::Ended { keyed: false, .. }));
        assert_eq!(keys(&fake), 0);
    }
}
