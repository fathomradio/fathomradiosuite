//! Waterfall lines for another program, as UDP datagrams.
//!
//! Off until an address is named. Only this computer or a private network can
//! be named, since the datagrams are neither encrypted nor asked for. Nothing
//! is read back. Lines that nobody receives are lost.
//!
//! One line is one datagram, all numbers little-endian:
//!
//! | Bytes | Type | What |
//! | --- | --- | --- |
//! | 0-3 | text | `FSPC` |
//! | 4 | u8 | Version, `1` |
//! | 5 | u8 | `1` for I/Q, where frequencies count from the center; `0` for audio |
//! | 6-7 | u16 | Bins, up to 1024 |
//! | 8-15 | u64 | When it was sent, in milliseconds of UTC |
//! | 16-23 | f64 | The radio's dial or center, in Hz |
//! | 24-27 | f32 | Lower edge of the first bin, in Hz of the audio or from the center |
//! | 28-31 | f32 | Width of a bin, in Hz |
//! | 32-35 | f32 | dBFS of a bin with the value 0 |
//! | 36-39 | f32 | dB for each step above it |
//! | 40- | u8 | One value for each bin, from the lowest frequency up |

use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::time::{SystemTime, UNIX_EPOCH};

use fathom_core::MonitorUpdate;

use crate::radio_iq::is_private;

pub const MAGIC: &[u8; 4] = b"FSPC";
pub const VERSION: u8 = 1;
/// More are joined, keeping the strongest, so that a line fits one packet of
/// an ordinary network.
pub const MAX_BINS: usize = 1_024;
const HEADER: usize = 40;

/// Where lines go.
pub struct SpectrumOut {
    socket: UdpSocket,
    to: SocketAddr,
}

/// An address such as `127.0.0.1:7340`.
///
/// # Errors
///
/// It is no address, or one that the internet can reach.
pub fn parse_target(text: &str) -> Result<SocketAddr, &'static str> {
    let addr: SocketAddr = text
        .trim()
        .parse()
        .map_err(|_| "use an address and port, such as 127.0.0.1:7340")?;
    if addr.port() == 0 {
        return Err("the port must be 1 to 65535");
    }
    if !is_private(addr.ip()) {
        return Err("spectrum is sent on this computer or a private network only");
    }
    Ok(addr)
}

impl SpectrumOut {
    /// # Errors
    ///
    /// No socket could be opened.
    pub fn open(to: SocketAddr) -> io::Result<Self> {
        let any: SocketAddr = if to.is_ipv4() {
            (Ipv4Addr::UNSPECIFIED, 0).into()
        } else {
            (Ipv6Addr::UNSPECIFIED, 0).into()
        };
        let socket = UdpSocket::bind(any)?;
        // A full buffer drops the line. The decoder never waits for it.
        socket.set_nonblocking(true)?;
        Ok(Self { socket, to })
    }

    /// Send the lines of `update`.
    pub fn send(&self, update: &MonitorUpdate) {
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        for column in &update.columns {
            // Nobody listening is no fault.
            let _ = self
                .socket
                .send_to(&datagram(update, &column.db, now_ms), self.to);
        }
    }
}

fn datagram(update: &MonitorUpdate, levels: &[u8], now_ms: u64) -> Vec<u8> {
    let group = levels.len().div_ceil(MAX_BINS).max(1);
    let bins = levels.len().div_ceil(group);
    let mut out = Vec::with_capacity(HEADER + bins);
    out.extend_from_slice(MAGIC);
    out.push(VERSION);
    out.push(u8::from(update.freq_min_hz < 0.0));
    out.extend_from_slice(&(bins as u16).to_le_bytes());
    out.extend_from_slice(&now_ms.to_le_bytes());
    out.extend_from_slice(&(update.dial_khz * 1_000.0).to_le_bytes());
    out.extend_from_slice(&update.freq_min_hz.to_le_bytes());
    out.extend_from_slice(&(update.bin_hz * group as f32).to_le_bytes());
    out.extend_from_slice(&update.db_min.to_le_bytes());
    out.extend_from_slice(&((update.db_max - update.db_min) / 255.0).to_le_bytes());
    out.extend(
        levels
            .chunks(group)
            .map(|part| part.iter().copied().max().unwrap_or(0)),
    );
    out
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn update(levels: Vec<u8>, freq_min_hz: f32) -> MonitorUpdate {
        MonitorUpdate {
            columns: vec![fathom_core::SpectrumColumn {
                t_sec: 0.0,
                db: levels,
            }],
            channels: Vec::new(),
            spots: Vec::new(),
            bins: 0,
            bin_hz: 4.0,
            freq_min_hz,
            sample_rate: 8_000,
            dial_khz: 7_030.0,
            db_min: -120.0,
            db_max: 7.5,
        }
    }

    #[test]
    fn a_line_arrives_as_the_table_says() {
        let near = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        near.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let out = SpectrumOut::open(near.local_addr().unwrap()).unwrap();
        out.send(&update(vec![1, 2, 3], 300.0));
        let mut buf = [0; 2_048];
        let (n, _) = near.recv_from(&mut buf).unwrap();
        let line = &buf[..n];
        assert_eq!((&line[..4], line[4], line[5]), (&MAGIC[..], VERSION, 0));
        assert_eq!(u16::from_le_bytes([line[6], line[7]]), 3);
        assert_eq!(
            f64::from_le_bytes(line[16..24].try_into().unwrap()),
            7_030_000.0
        );
        let float = |at: usize| f32::from_le_bytes(line[at..at + 4].try_into().unwrap());
        assert_eq!(
            (float(24), float(28), float(32), float(36)),
            (300.0, 4.0, -120.0, 0.5)
        );
        assert_eq!(&line[HEADER..], [1, 2, 3]);
    }

    #[test]
    fn a_wide_line_keeps_its_peaks_and_fits_one_packet() {
        let mut levels = vec![5; 16_384];
        levels[10_000] = 200;
        let line = datagram(&update(Vec::new(), -96_000.0), &levels, 0);
        assert_eq!(line.len(), HEADER + 1_024);
        assert_eq!(line[5], 1);
        assert_eq!(line[HEADER + 10_000 / 16], 200);
        assert_eq!(f32::from_le_bytes(line[28..32].try_into().unwrap()), 64.0);
    }

    #[test]
    fn only_near_addresses_are_taken() {
        for good in ["127.0.0.1:7340", "192.168.1.20:7340", "[::1]:7340"] {
            assert!(parse_target(good).is_ok(), "{good}");
        }
        for bad in [
            "203.0.113.5:7340",
            "127.0.0.1",
            "127.0.0.1:0",
            "255.255.255.255:7340",
            "224.0.0.1:7340",
            "0.0.0.0:7340",
            "radio:7340",
        ] {
            assert!(parse_target(bad).is_err(), "{bad}");
        }
    }
}
