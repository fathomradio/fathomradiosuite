//! I/Q straight from a network radio that speaks TCI, a control protocol on
//! a WebSocket.
//!
//! Written from the published "TCI Protocol 2.1" document (MIT). Only the
//! commands in [`Command`] can be sent: which I/Q to send here and, when the
//! operator asked for it, spots for the radio's display. The protocol can also
//! tune and transmit. Nothing here can say so.

use std::collections::VecDeque;
use std::fmt;
use std::io::ErrorKind;
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use fathom_stream::{Block, Payload};
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{Message, WebSocket};

/// What a band source is written as.
pub const SCHEME: &str = "tci://";
/// The widest of the protocol's rates that one decoder takes.
const RATE: u32 = 192_000;
/// Bytes before the samples of a block.
const HEADER: usize = 64;
/// Far more than a block has, which is 16384 bytes of samples.
const MAX_MESSAGE: usize = 1 << 20;
/// How long the radio may take to describe itself, and to send anything.
const PATIENCE: Duration = Duration::from_secs(5);
/// Messages waited for before spots are looked at again.
const POLL: Duration = Duration::from_millis(200);
/// I/Q from around a retune or a transmission may belong to either side.
const UNSETTLED: Duration = Duration::from_millis(100);
/// Amber, as alpha, red, green and blue.
const COLOR: u32 = 0xFFFF_B000;

/// A radio on this computer or on the private network, and one of its
/// receivers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RadioAddr {
    pub addr: SocketAddr,
    pub receiver: u32,
}

impl RadioAddr {
    /// `ADDRESS:PORT` or `ADDRESS:PORT/RECEIVER`, without the scheme.
    pub fn parse(text: &str) -> Result<Self, &'static str> {
        let (addr, receiver) = match text.split_once('/') {
            Some((addr, receiver)) => (addr, receiver.parse().ok()),
            None => (text, Some(0)),
        };
        let addr: SocketAddr = addr
            .parse()
            .map_err(|_| "use an address such as tci://192.168.1.20:40001")?;
        let receiver = receiver
            .filter(|n| *n < 16)
            .ok_or("after / use the receiver's number, from 0")?;
        if !is_private(addr.ip()) {
            return Err("a radio is read on this computer or a private network only");
        }
        Ok(Self { addr, receiver })
    }
}

impl fmt::Display for RadioAddr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{SCHEME}{}/{}", self.addr, self.receiver)
    }
}

/// Not reachable from the internet. The protocol has no password and nothing
/// in it is secret from the network.
pub(crate) fn is_private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, ..] = ip.octets();
            // 100.64.0.0/10 is what overlay networks give their members.
            let shared = a == 100 && (64..128).contains(&b);
            ip.is_loopback() || ip.is_private() || ip.is_link_local() || shared
        }
        IpAddr::V6(ip) => ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
    }
}

/// A spot for the radio's display.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub call: String,
    pub khz: f64,
    pub wpm: f32,
}

/// Everything this program can say to a radio.
enum Command<'a> {
    Rate(u32),
    Start(u32),
    Spot(&'a Shown),
}

impl fmt::Display for Command<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rate(rate) => write!(f, "IQ_SAMPLERATE:{rate};"),
            Self::Start(receiver) => write!(f, "IQ_START:{receiver};"),
            Self::Spot(spot) => {
                let hz = (spot.khz * 1000.0).round() as i64;
                let (call, wpm) = (&spot.call, spot.wpm.round());
                write!(f, "SPOT:{call},CW,{hz},{COLOR},FathomCW {wpm} WPM;")
            }
        }
    }
}

/// A connection to one receiver.
pub struct RadioClient {
    socket: WebSocket<TcpStream>,
    receiver: u32,
    device: String,
    center_hz: Option<f64>,
    transmitting: bool,
    rate: u32,
    epoch: u64,
    sent: u64,
    /// Samples still to leave out.
    unsettled: u64,
    waiting: VecDeque<Block>,
}

impl RadioClient {
    /// Connect and ask for I/Q. Returns once the first of it is here, so the
    /// rate is known.
    pub fn connect(radio: &RadioAddr) -> Result<Self, String> {
        let stream = TcpStream::connect_timeout(&radio.addr, Duration::from_secs(2))
            .map_err(|err| err.to_string())?;
        let io = |err: std::io::Error| err.to_string();
        stream.set_nodelay(true).map_err(io)?;
        stream.set_read_timeout(Some(PATIENCE)).map_err(io)?;
        stream.set_write_timeout(Some(PATIENCE)).map_err(io)?;
        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_MESSAGE))
            .max_frame_size(Some(MAX_MESSAGE));
        let (socket, _) = tungstenite::client::client_with_config(
            format!("ws://{}/", radio.addr),
            stream,
            Some(config),
        )
        .map_err(|err| format!("this is not a TCI radio: {err}"))?;
        socket.get_ref().set_read_timeout(Some(POLL)).map_err(io)?;
        let mut client = Self {
            socket,
            receiver: radio.receiver,
            device: "radio".into(),
            center_hz: None,
            transmitting: false,
            rate: 0,
            epoch: 0,
            sent: 0,
            unsettled: 0,
            waiting: VecDeque::new(),
        };
        let asked = Instant::now();
        while !client.take_message()?.is_some_and(|text| is_ready(&text)) {
            if asked.elapsed() > PATIENCE {
                return Err("the radio does not say that it is ready".into());
            }
        }
        client.send(&Command::Rate(RATE))?;
        client.send(&Command::Start(radio.receiver))?;
        let first = client.next_block(&mut |_| None)?;
        client.waiting.push_front(first);
        Ok(client)
    }

    /// I/Q samples a second.
    #[must_use]
    pub fn sample_rate(&self) -> u32 {
        self.rate
    }

    /// What the radio calls itself.
    #[must_use]
    pub fn device(&self) -> &str {
        &self.device
    }

    /// The next I/Q. `spots` is asked for spots to show, as long as it has
    /// any.
    pub fn next_block(
        &mut self,
        spots: &mut dyn FnMut(&str) -> Option<Shown>,
    ) -> Result<Block, String> {
        let mut heard = Instant::now();
        loop {
            while let Some(spot) = spots(&self.device) {
                self.send(&Command::Spot(&spot))?;
            }
            if let Some(block) = self.waiting.pop_front() {
                return Ok(block);
            }
            let before = self.sent;
            self.take_message()?;
            if self.sent != before {
                heard = Instant::now();
            } else if heard.elapsed() > PATIENCE {
                return Err("the radio sends no I/Q. Is it switched on?".into());
            }
        }
    }

    fn send(&mut self, command: &Command) -> Result<(), String> {
        self.socket
            .send(Message::text(command.to_string()))
            .map_err(|err| format!("the radio does not take a command: {err}"))
    }

    /// Wait for a message for a moment. Gives its text, if it was one.
    fn take_message(&mut self) -> Result<Option<String>, String> {
        match self.socket.read() {
            Ok(Message::Text(text)) => {
                for command in text.split(';') {
                    self.note(command.trim());
                }
                Ok(Some(text.to_string()))
            }
            Ok(Message::Binary(bytes)) => {
                self.block(&bytes)?;
                Ok(None)
            }
            Ok(Message::Close(_)) => Err("the radio closed the connection".into()),
            Ok(_) => Ok(None),
            Err(tungstenite::Error::Io(err))
                if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
            {
                Ok(None)
            }
            Err(err) => Err(err.to_string()),
        }
    }

    /// Something the radio said about itself. Most of it does not matter here.
    fn note(&mut self, command: &str) {
        let (name, rest) = command.split_once(':').unwrap_or((command, ""));
        let args: Vec<&str> = rest.split(',').map(str::trim).collect();
        let mine = || args[0].parse() == Ok(self.receiver);
        match name.to_ascii_lowercase().as_str() {
            "device" => {
                let shown = |c: &char| !c.is_control();
                self.device = args[0].chars().filter(shown).take(40).collect();
            }
            "dds" if mine() => {
                let hz = args.get(1).and_then(|hz| hz.parse::<f64>().ok());
                let hz = hz.filter(|hz| hz.is_finite() && *hz > 0.0);
                if hz.is_some() && hz != self.center_hz {
                    self.epoch += u64::from(self.center_hz.is_some());
                    self.center_hz = hz;
                    self.settle();
                }
            }
            // Any of its transmitters is heard by all of its receivers.
            "trx" => {
                let sends = args
                    .get(1)
                    .is_some_and(|on| on.eq_ignore_ascii_case("true"));
                if self.transmitting && !sends {
                    self.settle();
                }
                self.transmitting = sends;
            }
            _ => {}
        }
    }

    fn settle(&mut self) {
        self.unsettled = u64::from(self.rate) * UNSETTLED.as_millis() as u64 / 1000;
    }

    fn block(&mut self, bytes: &[u8]) -> Result<(), String> {
        let Some((header, data)) = bytes.split_at_checked(HEADER) else {
            return Err("the radio sent a block that is cut short".into());
        };
        let word = |n: usize| u32::from_le_bytes(header[4 * n..4 * n + 4].try_into().unwrap());
        let [receiver, rate, format, _, _, length, kind, channels] = std::array::from_fn(word);
        if kind != 0 || receiver != self.receiver || length == 0 {
            return Ok(());
        }
        let values = samples(format, data, length as usize)
            .filter(|values| channels == 2 && values.len().is_multiple_of(2))
            .ok_or("the radio sent I/Q in a form that is not in the protocol")?;
        if !(8_000..=2_000_000).contains(&rate) {
            return Err(format!("the radio sends I/Q at {rate} samples a second"));
        }
        if self.rate != rate {
            if self.rate != 0 {
                return Err("the radio changed the I/Q sample rate".into());
            }
            self.rate = rate;
        }
        let start = self.sent;
        let count = values.len() as u64 / 2;
        self.sent += count;
        // What is left out is missing by its count.
        if self.transmitting {
            return Ok(());
        }
        if self.unsettled > 0 {
            self.unsettled = self.unsettled.saturating_sub(count);
            return Ok(());
        }
        self.waiting.push_back(Block {
            epoch: self.epoch,
            start_sample: start,
            center_hz: self.center_hz,
            utc_ns: None,
            gain_db: None,
            clipped: 0,
            discontinuity: false,
            payload: Payload::Iq,
            values,
        });
        Ok(())
    }
}

fn is_ready(text: &str) -> bool {
    text.split(';')
        .any(|command| command.trim().eq_ignore_ascii_case("ready"))
}

/// `count` values between -1 and 1, or None when they are not there.
fn samples(format: u32, data: &[u8], count: usize) -> Option<Vec<f32>> {
    let size = [2, 3, 4, 4].get(format as usize)?;
    let data = data.get(..count.checked_mul(*size)?)?;
    Some(match format {
        0 => data
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| f32::from(i16::from_le_bytes(*b)) / 32_768.0)
            .collect(),
        1 => data
            .as_chunks::<3>()
            .0
            .iter()
            .map(|b| i32::from_le_bytes([0, b[0], b[1], b[2]]) as f32 / 2_147_483_648.0)
            .collect(),
        2 => data
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| i32::from_le_bytes(*b) as f32 / 2_147_483_648.0)
            .collect(),
        _ => data
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .map(|v| if v.is_finite() { v } else { 0.0 })
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_radio_is_a_private_address_and_maybe_a_receiver() {
        let radio = RadioAddr::parse("192.168.1.20:40001").unwrap();
        assert_eq!(radio.receiver, 0);
        assert_eq!(radio.to_string(), "tci://192.168.1.20:40001/0");
        for good in [
            "127.0.0.1:1/1",
            "10.0.0.2:1",
            "100.64.1.2:1",
            "[::1]:1",
            "[fd00::1]:1",
        ] {
            assert!(RadioAddr::parse(good).is_ok(), "{good}");
        }
        for bad in [
            "",
            "radio:1",
            "192.0.2.1:1",
            "100.128.0.1:1",
            "0.0.0.0:1",
            "[2001:db8::1]:1",
            "10.0.0.2:1/",
            "10.0.0.2:1/99",
            "10.0.0.2:1/-1",
        ] {
            assert!(RadioAddr::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn every_sample_type_is_read() {
        let near = |got: Option<Vec<f32>>, want: &[f32]| {
            let got = got.unwrap();
            assert_eq!(got.len(), want.len());
            assert!(got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-4));
        };
        near(samples(0, &[0, 0x40, 0, 0xC0, 9], 2), &[0.5, -0.5]);
        near(samples(1, &[0, 0, 0x40, 0, 0, 0xC0], 2), &[0.5, -0.5]);
        near(samples(2, &[0, 0, 0, 0x40], 1), &[0.5]);
        near(samples(3, &0.25f32.to_le_bytes(), 1), &[0.25]);
        near(samples(3, &f32::NAN.to_le_bytes(), 1), &[0.0]);
        assert!(samples(0, &[0; 3], 2).is_none());
        assert!(samples(4, &[0; 64], 2).is_none());
        assert!(samples(3, &[0; 64], usize::MAX).is_none());
    }

    #[test]
    fn a_spot_is_one_command() {
        let spot = Shown {
            call: "K1ABC".into(),
            khz: 7_031.04,
            wpm: 27.6,
        };
        assert_eq!(
            Command::Spot(&spot).to_string(),
            "SPOT:K1ABC,CW,7031040,4294946816,FathomCW 28 WPM;"
        );
    }
}
