// SPDX-License-Identifier: GPL-2.0-or-later AND LGPL-2.1-or-later
//
// The commands and replies, and what real controllers do besides them, are
// taken from Hamlib 5.0.0~git (2d459f237fd7), https://github.com/Hamlib/Hamlib:
// rotators/gs232a/gs232a.c and gs232b.c, rotators/easycomm/easycomm.c with
// easycomm.txt, and rotators/spid/spid.c with spid.txt. They are written anew
// in Rust here.
//
// The notice of those Hamlib files:
//
//   Copyright (C) 2001-2012 Stephane Fillod
//   Copyright (C) 2009-2011 Norvald H. Ryeng
//   Copyright (C) 2010 Kobus Botha
//   Copyright (C) 2014 Alexander Schultze
//
//   This library is free software; you can redistribute it and/or
//   modify it under the terms of the GNU Lesser General Public
//   License as published by the Free Software Foundation; either
//   version 2.1 of the License, or (at your option) any later version.
//
//   This library is distributed in the hope that it will be useful,
//   but WITHOUT ANY WARRANTY; without even the implied warranty of
//   MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
//   Lesser General Public License for more details.
//
//   You should have received a copy of the GNU Lesser General Public
//   License along with this library; if not, write to the Free Software
//   Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301  USA

//! A rotator controller on a serial port, or on a local bridge to one.
//!
//! [`Client`] does what [`crate::rotctld::Client`] does: read the position,
//! turn, and stop. Nothing is sent until one of them is asked for.

use std::io;
use std::net::SocketAddr;
use std::str::FromStr;
use std::time::{Duration, Instant};

pub use crate::port::Port;
use crate::port::{lost, Wire, REOPEN_EVERY};

/// Time for one answer. At 600 baud a question and its answer take half a
/// second.
const ANSWER: Duration = Duration::from_secs(2);

/// What the controller speaks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Protocol {
    /// Yaesu GS-232A, and the many controllers that speak it. Whole degrees.
    Gs232a,
    /// Yaesu GS-232B. Whole degrees.
    Gs232b,
    /// Easycomm II. Tenths of a degree.
    Easycomm2,
    /// SPID Rot1Prog, azimuth only. Whole degrees.
    Rot1Prog,
    /// SPID Rot2Prog, in the steps that the controller names.
    Rot2Prog,
    /// SPID MD-01 and MD-02 set to Rot2Prog. They also answer a turn.
    Md01,
}

const NAMES: [(&str, Protocol); 6] = [
    ("gs232a", Protocol::Gs232a),
    ("gs232b", Protocol::Gs232b),
    ("easycomm2", Protocol::Easycomm2),
    ("rot1prog", Protocol::Rot1Prog),
    ("rot2prog", Protocol::Rot2Prog),
    ("md01", Protocol::Md01),
];

/// Which controller, and where.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Options {
    pub protocol: Protocol,
    pub port: Port,
}

/// `gs232b:/dev/ttyUSB1,9600` or `gs232b:127.0.0.1:4000`.
impl FromStr for Options {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let known = || NAMES.map(|(name, _)| name).join(", ");
        let (name, place) = text
            .split_once(':')
            .ok_or("a rotator is PROTOCOL:PORT,BAUD, such as gs232b:/dev/ttyUSB1,9600")?;
        let protocol = NAMES
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, protocol)| *protocol)
            .ok_or_else(|| format!("unknown rotator protocol {name}, use {}", known()))?;
        let port = match place.parse::<SocketAddr>() {
            Ok(addr) => Port::Bridge(addr),
            Err(_) => {
                let (path, baud) = place
                    .rsplit_once(',')
                    .ok_or("the serial port of a rotator needs its speed, such as ,9600")?;
                Port::Serial {
                    path: path.into(),
                    baud: baud
                        .parse()
                        .map_err(|_| "the speed of a rotator is not a number")?,
                }
            }
        };
        port.validate().map_err(|err| err.to_string())?;
        Ok(Self { protocol, port })
    }
}

/// A connection to the controller. A lost port is opened again by a later
/// command, at most every two seconds. Nothing is sent twice.
pub struct Client {
    options: Options,
    wire: Option<Wire>,
    reopen_at: Instant,
}

fn bad(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

/// Thirteen bytes without a position: 0F stops and 1F asks.
fn spid(command: u8) -> [u8; 13] {
    let mut frame = [0; 13];
    (frame[0], frame[11], frame[12]) = (b'W', command, b' ');
    frame
}

const SPID_STOP: u8 = 0x0f;
const SPID_STATUS: u8 = 0x1f;
const SPID_SET: u8 = 0x2f;

impl Client {
    /// A client for the controller. The port is opened by the first command.
    ///
    /// # Errors
    ///
    /// The bridge is not loopback, or the port has no path or speed.
    pub fn new(options: Options) -> io::Result<Self> {
        options.port.validate()?;
        Ok(Self {
            options,
            wire: None,
            reopen_at: Instant::now(),
        })
    }

    /// Azimuth and elevation in degrees. The elevation is 0 for a controller
    /// that has none.
    ///
    /// # Errors
    ///
    /// Nothing answered, or not with a position.
    pub fn position(&mut self) -> io::Result<(f64, f64)> {
        self.exchange(|protocol, wire| match protocol {
            Protocol::Gs232a | Protocol::Gs232b => {
                wire.send(b"C2\r")?;
                gs232_position(&line(wire)?)
            }
            Protocol::Easycomm2 => {
                wire.send(b"AZ\n")?;
                let azimuth = easycomm_value(&line(wire)?, "AZ")?;
                wire.send(b"EL\n")?;
                Ok((azimuth, easycomm_value(&line(wire)?, "EL")?))
            }
            Protocol::Rot1Prog | Protocol::Rot2Prog | Protocol::Md01 => {
                wire.send(&spid(SPID_STATUS))?;
                Ok(spid_reply(protocol, wire)?.at)
            }
        })
    }

    /// Turn to a position. This returns before the antenna gets there.
    ///
    /// # Errors
    ///
    /// The port is gone, the controller has no such position, or it did not
    /// name its steps.
    pub fn point(&mut self, azimuth_deg: f64, elevation_deg: f64) -> io::Result<()> {
        // What every one of these protocols can write.
        if !(-180.0..=540.0).contains(&azimuth_deg) || !(-90.0..=180.0).contains(&elevation_deg) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the controller has no such position",
            ));
        }
        self.exchange(|protocol, wire| match protocol {
            Protocol::Gs232a | Protocol::Gs232b => {
                // It counts from 0 to 450 and knows nothing below the horizon.
                let turn = if azimuth_deg < 0.0 { 360.0 } else { 0.0 };
                let (azimuth, elevation) = (azimuth_deg + turn, elevation_deg.max(0.0));
                wire.send(format!("W{azimuth:03.0} {elevation:03.0}\r").as_bytes())
            }
            Protocol::Easycomm2 => {
                wire.send(format!("AZ{azimuth_deg:.1} EL{elevation_deg:.1}\n").as_bytes())
            }
            Protocol::Rot1Prog => {
                let mut frame = spid(SPID_SET);
                frame[1..4].copy_from_slice(&digits::<3>(azimuth_deg + 360.0));
                frame[4] = b'0';
                wire.send(&frame)
            }
            Protocol::Rot2Prog | Protocol::Md01 => {
                // The controller names its steps in every answer.
                wire.send(&spid(SPID_STATUS))?;
                let (h, v) = spid_reply(protocol, wire)?.steps;
                let mut frame = spid(SPID_SET);
                frame[1..5].copy_from_slice(&digits::<4>((azimuth_deg + 360.0) * f64::from(h)));
                frame[5] = h;
                frame[6..10].copy_from_slice(&digits::<4>((elevation_deg + 360.0) * f64::from(v)));
                frame[10] = v;
                wire.send(&frame)?;
                if protocol == Protocol::Md01 {
                    // The turn has begun, whatever the answer looks like.
                    if let Err(err) = spid_reply(protocol, wire) {
                        if lost(&err) {
                            return Err(err);
                        }
                    }
                }
                Ok(())
            }
        })
    }

    /// Stop turning. A SPID controller confirms it. The others do not answer.
    ///
    /// # Errors
    ///
    /// The port is gone, or a SPID controller did not answer.
    pub fn stop(&mut self) -> io::Result<()> {
        self.exchange(|protocol, wire| match protocol {
            Protocol::Gs232a | Protocol::Gs232b => wire.send(b"S\r"),
            Protocol::Easycomm2 => wire.send(b"SA SE \n"),
            Protocol::Rot1Prog | Protocol::Rot2Prog | Protocol::Md01 => {
                wire.send(&spid(SPID_STOP))?;
                spid_reply(protocol, wire).map(drop)
            }
        })
    }

    /// One command on an open port, without what an earlier one left behind.
    fn exchange<T>(
        &mut self,
        command: impl FnOnce(Protocol, &mut Wire) -> io::Result<T>,
    ) -> io::Result<T> {
        if self.wire.is_none() {
            if Instant::now() < self.reopen_at {
                return Err(io::ErrorKind::NotConnected.into());
            }
            let opened = self.options.port.open();
            self.reopen_at = Instant::now() + REOPEN_EVERY;
            self.wire = Some(opened?);
        }
        let Some(wire) = &mut self.wire else {
            return Err(io::ErrorKind::NotConnected.into());
        };
        let result = wire
            .drain()
            .and_then(|()| command(self.options.protocol, wire));
        if result.as_ref().is_err_and(lost) {
            self.wire = None;
            self.reopen_at = Instant::now() + REOPEN_EVERY;
        }
        result
    }
}

/// A number as ASCII digits, rounded and with zeros in front.
fn digits<const N: usize>(value: f64) -> [u8; N] {
    let mut left = value.round() as u32;
    let mut out = [b'0'; N];
    for digit in out.iter_mut().rev() {
        *digit = b'0' + (left % 10) as u8;
        left /= 10;
    }
    out
}

/// The next line that says something. Some controllers send an empty line or a
/// prompt after each command.
fn line(wire: &mut Wire) -> io::Result<String> {
    let deadline = Instant::now() + ANSWER;
    let mut out = String::new();
    loop {
        match wire.byte(deadline)? {
            b'\r' | b'\n' => {
                let text = out.trim_matches(['>', ' ']);
                if text.starts_with('?') {
                    return Err(bad("the rotator refused the command"));
                }
                if !text.is_empty() {
                    return Ok(text.into());
                }
                out.clear();
            }
            byte => out.push(char::from(byte)),
        }
        if out.len() > 80 {
            return Err(bad("the rotator's answer is too long"));
        }
    }
}

/// `+0123+0045`, or `AZ=123  EL=045`. A controller without elevation leaves
/// it out.
fn gs232_position(text: &str) -> io::Result<(f64, f64)> {
    let wrong = || bad("the rotator did not answer with a position");
    let number = |digits: &str| {
        let digits = digits.trim();
        let plain = (1..=4).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit());
        digits.parse::<f64>().ok().filter(|_| plain)
    };
    let (azimuth, elevation) = if let Some(rest) = text.strip_prefix("AZ=") {
        rest.split_once("EL=")
            .map_or((rest, None), |(a, e)| (a, Some(e)))
    } else {
        let rest = text.strip_prefix('+').ok_or_else(wrong)?;
        rest.split_once('+')
            .map_or((rest, None), |(a, e)| (a, Some(e)))
    };
    let azimuth = number(azimuth).filter(|a| *a <= 450.0);
    let elevation = elevation.map_or(Some(0.0), number).filter(|e| *e <= 180.0);
    azimuth.zip(elevation).ok_or_else(wrong)
}

fn easycomm_value(text: &str, name: &str) -> io::Result<f64> {
    text.strip_prefix(name)
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|value| value.parse::<f64>().ok())
        .filter(|value| value.is_finite() && value.abs() <= 720.0)
        .ok_or_else(|| bad("the rotator did not answer with a position"))
}

struct Spid {
    at: (f64, f64),
    /// Steps per degree in azimuth and elevation.
    steps: (u8, u8),
}

/// Five bytes from a Rot1Prog and twelve from the others, `W` to a space.
fn spid_reply(protocol: Protocol, wire: &mut Wire) -> io::Result<Spid> {
    let deadline = Instant::now() + ANSWER;
    // Some MD-01 firmware writes log lines on the same port. They start with a
    // digit and end with a line end, and never cut an answer in two.
    while wire.byte(deadline)? != b'W' {
        while wire.byte(deadline)? != b'\n' {}
    }
    let short = protocol == Protocol::Rot1Prog;
    let mut frame = [0; 11];
    let frame = &mut frame[..if short { 4 } else { 11 }];
    for byte in frame.iter_mut() {
        *byte = wire.byte(deadline)?;
    }
    let degrees = |digits: &[u8]| {
        let sum = digits
            .iter()
            .zip([100.0, 10.0, 1.0, 0.1])
            .map(|(digit, worth)| f64::from(*digit) * worth)
            .sum::<f64>();
        // To the tenth it was sent with.
        ((sum - 360.0) * 10.0).round() / 10.0
    };
    let whole = |digits: &[u8]| digits.iter().all(|d| *d <= 9);
    let spid = match *frame {
        [ref h @ .., b' '] if short && whole(h) => Spid {
            at: (degrees(h), 0.0),
            steps: (1, 0),
        },
        [ref h @ .., ph, v1, v2, v3, v4, pv, b' '] if whole(h) && whole(&[v1, v2, v3, v4]) => {
            // More than ten steps for a degree does not fit in four digits.
            if !(1..=10).contains(&ph) || !(1..=10).contains(&pv) {
                return Err(bad("the rotator did not name its steps"));
            }
            Spid {
                at: (degrees(h), degrees(&[v1, v2, v3, v4])),
                steps: (ph, pv),
            }
        }
        _ => return Err(bad("the rotator did not answer with a position")),
    };
    Ok(spid)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    type Exchange = (&'static [u8], &'static [u8]);

    /// Plays one side of a controller, then checks that nothing else came.
    fn run(name: &str, script: &'static [Exchange], check: impl FnOnce(&mut Client)) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let options = format!("{name}:{}", listener.local_addr().unwrap());
        let device = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(ANSWER * 2)).unwrap();
            for (expected, reply) in script {
                let mut got = vec![0; expected.len()];
                stream.read_exact(&mut got).unwrap();
                assert_eq!(
                    String::from_utf8_lossy(&got),
                    String::from_utf8_lossy(expected)
                );
                stream.write_all(reply).unwrap();
            }
            let mut extra = Vec::new();
            // An answer that was not read to its end closes with a reset.
            let _ = stream.read_to_end(&mut extra);
            assert!(extra.is_empty(), "unexpected command {extra:?}");
        });
        let mut client = Client::new(options.parse().unwrap()).unwrap();
        check(&mut client);
        drop(client);
        device.join().unwrap();
    }

    #[test]
    fn a_rotator_is_named_with_its_protocol_port_and_speed() {
        let serial = |path: &str, baud| Port::Serial {
            path: path.into(),
            baud,
        };
        for (text, protocol, port) in [
            (
                "gs232b:/dev/ttyUSB1,9600",
                Protocol::Gs232b,
                serial("/dev/ttyUSB1", 9600),
            ),
            ("MD01:COM3,460800", Protocol::Md01, serial("COM3", 460_800)),
            (
                "easycomm2:127.0.0.1:4000",
                Protocol::Easycomm2,
                Port::Bridge("127.0.0.1:4000".parse().unwrap()),
            ),
        ] {
            assert_eq!(text.parse(), Ok(Options { protocol, port }));
        }
        for wrong in [
            "gs232b",
            "gs232b:/dev/ttyUSB1",
            "gs232b:/dev/ttyUSB1,fast",
            "gs232b:/dev/ttyUSB1,0",
            "gs232b:,9600",
            "gs232b:192.0.2.1:4000",
            "gs232c:/dev/ttyUSB1,9600",
        ] {
            assert!(wrong.parse::<Options>().is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_gs232_is_read_turned_and_stopped() {
        run(
            "gs232a",
            &[
                (b"C2\r", b"+0123+0045\r\n"),
                (b"W350 010\r", b""),
                (b"S\r", b""),
                (b"C2\r", b"?>\r\n"),
            ],
            |r| {
                assert_eq!(r.position().unwrap(), (123.0, 45.0));
                r.point(-10.2, 9.6).unwrap();
                r.stop().unwrap();
                assert!(r.position().unwrap_err().to_string().contains("refused"));
            },
        );
        run(
            "gs232b",
            &[
                (b"C2\r", b"\r\n>AZ=359  EL=090\r\n"),
                // A controller for azimuth alone.
                (b"C2\r", b"AZ=007\r\n"),
                (b"C2\r", b"AZ=0x7 EL=000\r\n"),
                (b"W450 000\r", b""),
            ],
            |r| {
                assert_eq!(r.position().unwrap(), (359.0, 90.0));
                assert_eq!(r.position().unwrap(), (7.0, 0.0));
                assert!(r.position().is_err());
                r.point(450.0, 0.0).unwrap();
            },
        );
    }

    #[test]
    fn easycomm_carries_tenths() {
        run(
            "easycomm2",
            &[
                (b"AZ\n", b"AZ182.5\n"),
                (b"EL\n", b"EL-1.0 \n"),
                (b"AZ-12.3 EL45.7\n", b""),
                (b"SA SE \n", b""),
            ],
            |r| {
                assert_eq!(r.position().unwrap(), (182.5, -1.0));
                r.point(-12.34, 45.67).unwrap();
                r.stop().unwrap();
            },
        );
    }

    #[test]
    fn a_rot2prog_is_turned_in_its_own_steps() {
        const ASK: &[u8] = b"W\0\0\0\0\0\0\0\0\0\0\x1f ";
        run(
            "rot2prog",
            &[
                (ASK, b"W\x04\x08\x02\x05\x02\x03\x09\x00\x00\x02 "),
                (ASK, b"W\x04\x08\x02\x05\x02\x03\x09\x00\x00\x02 "),
                // 2 x (360 + 90.5) and 2 x (360 + 10).
                (b"W0901\x020740\x02\x2f ", b""),
                (
                    b"W\0\0\0\0\0\0\0\0\0\0\x0f ",
                    b"W\x04\x05\x00\x05\x02\x03\x07\x00\x00\x02 ",
                ),
                // Steps of 0 would turn it to its end.
                (ASK, b"W\x04\x08\x02\x05\x00\x03\x09\x00\x00\x02 "),
            ],
            |r| {
                assert_eq!(r.position().unwrap(), (122.5, 30.0));
                r.point(90.5, 10.0).unwrap();
                r.stop().unwrap();
                assert!(r.point(90.5, 10.0).is_err());
            },
        );
    }

    #[test]
    fn an_md01_may_write_a_log_and_answers_a_turn() {
        const ASK: &[u8] = b"W\0\0\0\0\0\0\0\0\0\0\x1f ";
        const HERE: &[u8] =
            b"1700000000: Waiting W here\r\nW\x03\x06\x00\x00\x0a\x03\x06\x00\x00\x0a ";
        run(
            "md01",
            &[
                (ASK, HERE),
                (ASK, HERE),
                (b"W3601\x0a3605\x0a\x2f ", HERE),
                (ASK, HERE),
            ],
            |r| {
                assert_eq!(r.position().unwrap(), (0.0, 0.0));
                r.point(0.1, 0.5).unwrap();
                assert_eq!(r.position().unwrap(), (0.0, 0.0));
            },
        );
    }

    #[test]
    fn a_rot1prog_has_azimuth_alone() {
        run(
            "rot1prog",
            &[
                (b"W\0\0\0\0\0\0\0\0\0\0\x1f ", b"W\x05\x03\x07 "),
                (b"W5400\0\0\0\0\0\0\x2f ", b""),
            ],
            |r| {
                assert_eq!(r.position().unwrap(), (177.0, 0.0));
                r.point(180.0, 0.0).unwrap();
            },
        );
    }

    #[test]
    fn a_position_it_cannot_write_is_not_sent() {
        run("rot2prog", &[], |r| {
            // Opens the port and nothing more.
            assert!(r.exchange(|_, _| Ok(())).is_ok());
            for (azimuth, elevation) in [(-181.0, 0.0), (541.0, 0.0), (0.0, 181.0), (f64::NAN, 0.0)]
            {
                assert!(r.point(azimuth, elevation).is_err());
            }
        });
    }

    #[test]
    fn a_lost_port_is_opened_again_and_a_late_answer_is_dropped() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let options = format!("gs232b:{}", listener.local_addr().unwrap());
        let mut client = Client::new(options.parse().unwrap()).unwrap();
        client.stop().unwrap();
        drop(listener.accept().unwrap());
        assert!(client.position().is_err());
        assert_eq!(
            client.stop().unwrap_err().kind(),
            io::ErrorKind::NotConnected
        );
        client.reopen_at = Instant::now();
        client.stop().unwrap();
        let (mut stream, _) = listener.accept().unwrap();
        stream.write_all(b"AZ=001  EL=001\r\n").unwrap();
        thread::sleep(Duration::from_millis(100));
        let device = thread::spawn(move || {
            let mut got = [0; 5];
            stream.read_exact(&mut got).unwrap();
            assert_eq!(&got, b"S\rC2\r");
            stream.write_all(b"AZ=200  EL=020\r\n").unwrap();
            stream
        });
        assert_eq!(client.position().unwrap(), (200.0, 20.0));
        drop(device.join().unwrap());
    }
}
