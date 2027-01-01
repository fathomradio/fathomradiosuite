// SPDX-License-Identifier: GPL-2.0-or-later AND LGPL-2.1-or-later
//
// How a line of the band scope is put together from its frames, and how many
// points each radio sends, are taken from Hamlib 5.0.0~git (2d459f237fd7),
// https://github.com/Hamlib/Hamlib, rigs/icom/icom.c, icom_defs.h and ic*.c,
// and written in Rust here. The IC-7300 agrees with Icom's CI-V reference.
//
// The notice of those Hamlib files:
//
//   Adapted in part by J. Watson
//   Copyright (c) 2016 by Michael Black
//   Copyright (c) 2000-2016 by Stephane Fillod
//   Copyright (c) 2009-2010 by Stephane Fillod
//   Copyright (c) 2010 by Stephane Fillod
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

//! The band scope of an Icom radio, over CI-V.

use super::{bad, Model, Protocol, Session};
use crate::IO_TIMEOUT;
use std::io;
use std::time::Instant;

/// The slowest serial port on which these radios send their scope.
pub const SCOPE_BAUD: u32 = 115_200;

/// The widths that these radios can show around the dial, in hertz.
pub const SCOPE_WIDTHS: [u32; 8] = [
    5_000, 10_000, 20_000, 50_000, 100_000, 200_000, 500_000, 1_000_000,
];

/// One line of the band scope.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Sweep {
    /// Lower edge in hertz. Below zero when the scope reaches past it.
    pub low_hz: i64,
    /// Upper edge in hertz.
    pub high_hz: i64,
    /// Height of each point, from the lower edge up. Not calibrated. Empty
    /// where the radio has no scope, such as past its tuning range.
    pub levels: Vec<u8>,
    /// The most that a level can be.
    pub top: u8,
}

/// What a radio's scope sends.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Form {
    points: usize,
    top: u8,
}

/// Points in a frame when a line is sent in parts.
const PART: usize = 50;
/// Longest frame: a whole line at once.
pub(super) const LONGEST: usize = 760;

impl Model {
    fn scope(self) -> Option<Form> {
        let (points, top) = match self {
            Model::Ic705 | Model::Ic7300 | Model::Ic7300Mk2 | Model::Ic9700 => (475, 160),
            Model::Ic7610 | Model::Ic7760 | Model::Ic7850 => (689, 200),
            _ => return None,
        };
        Some(Form { points, top })
    }

    /// Whether the band scope of this radio can be read.
    #[must_use]
    pub fn has_scope(self) -> bool {
        self.scope().is_some()
    }
}

/// The scope while it is read.
pub(super) struct Scope {
    form: Form,
    /// The scope was off on the radio, and is switched off again.
    was_off: bool,
    line: Option<Line>,
    done: Option<Sweep>,
}

/// A line of which parts are still to come.
struct Line {
    sweep: Sweep,
    part: u8,
    parts: u8,
}

fn bcd(byte: u8) -> Option<u8> {
    let (hi, lo) = (byte >> 4, byte & 15);
    (hi <= 9 && lo <= 9).then_some(hi * 10 + lo)
}

/// Hertz, lowest digits first. An edge below zero has an F as its top digit.
fn hertz(bytes: &[u8]) -> Option<i64> {
    let (last, rest) = bytes.split_last()?;
    let below = last >> 4 == 15;
    let last = if below { last & 15 } else { *last };
    let mut hz = i64::from(bcd(last)?);
    for byte in rest.iter().rev() {
        hz = hz * 100 + i64::from(bcd(*byte)?);
    }
    Some(if below { -hz } else { hz })
}

impl Scope {
    /// Take what follows `27 00` in a frame. A line with a part missing or
    /// damaged is dropped, and the next one starts afresh.
    pub(super) fn take(&mut self, data: &[u8]) {
        let line = self.line.take();
        // The second receiver of a radio has a scope of its own.
        let [0, part, parts, rest @ ..] = data else {
            self.line = line;
            return;
        };
        self.line = (|| {
            let (part, parts) = (bcd(*part)?, bcd(*parts)?);
            let mut line = if part == 1 {
                self.head(rest, parts)?
            } else {
                let mut line = line.filter(|l| l.part + 1 == part && l.parts == parts)?;
                let left = self.form.points.checked_sub(line.sweep.levels.len())?;
                if rest.is_empty() || rest.len() != left.min(PART) {
                    return None;
                }
                line.sweep.levels.extend_from_slice(rest);
                line
            };
            line.part = part;
            if line.sweep.levels.iter().any(|l| *l > self.form.top) {
                return None;
            }
            if part < parts {
                return Some(line);
            }
            if [0, self.form.points].contains(&line.sweep.levels.len()) {
                self.done = Some(line.sweep);
            }
            None
        })();
    }

    /// The first part: the kind of scope, two frequencies, whether it is out
    /// of range, and the whole line when there are no other parts.
    fn head(&self, rest: &[u8], parts: u8) -> Option<Line> {
        let (head, levels) = if parts == 1 && rest.len() > self.form.points {
            rest.split_at(rest.len() - self.form.points)
        } else {
            (rest, &[][..])
        };
        let (kind, head) = head.split_first()?;
        // Above 10 GHz a frequency has six bytes, and a span still five.
        let size = match (kind, head.len()) {
            (0..=3, 11) => 5,
            (0, 12) | (1..=3, 13) => 6,
            _ => return None,
        };
        let (first, second) = (hertz(&head[..size])?, hertz(&head[size..head.len() - 1])?);
        let (low_hz, high_hz) = match kind {
            // The center, and how far the scope goes to each side.
            0 => (first - second, first + second),
            _ => (first, second),
        };
        (low_hz < high_hz).then(|| Line {
            sweep: Sweep {
                low_hz,
                high_hz,
                levels: levels.to_vec(),
                top: self.form.top,
            },
            part: 1,
            parts,
        })
    }
}

impl Session {
    /// Ask the radio to send its band scope. It is switched on when it is off.
    ///
    /// # Errors
    ///
    /// The radio has no scope that can be read, the serial port is too slow
    /// for it, or the radio refused.
    pub fn start_scope(&mut self) -> io::Result<()> {
        if self.scope.is_some() {
            return Ok(());
        }
        self.options.check_scope()?;
        let form = self
            .options
            .model
            .scope()
            .ok_or(io::ErrorKind::Unsupported)?;
        let was_off = match self.civ(0x27, Some(0x10), &[])?.as_slice() {
            [0] => true,
            [1] => false,
            _ => return Err(bad("invalid scope switch")),
        };
        if was_off {
            self.civ(0x27, Some(0x10), &[1])?;
        }
        self.scope = Some(Scope {
            form,
            was_off,
            line: None,
            done: None,
        });
        if let Err(err) = self.civ(0x27, Some(0x11), &[1]) {
            let _ = self.stop_scope();
            return Err(err);
        }
        Ok(())
    }

    /// Read scope frames until `until`, and return the newest whole line.
    ///
    /// # Errors
    ///
    /// The scope was not started, or the port is gone.
    pub fn read_scope(&mut self, until: Instant) -> io::Result<Option<Sweep>> {
        if self.scope.is_none() {
            return Err(io::ErrorKind::NotConnected.into());
        }
        while Instant::now() < until {
            // A frame that has begun is read to its end.
            let first = match self.byte(until) {
                Ok(first) => first,
                Err(err) if crate::port::lost(&err) => return Err(err),
                Err(_) => break,
            };
            let mut frame = vec![first];
            if first != 0xfd {
                match self.rest_of_frame(&mut frame, 0xfd, Instant::now() + IO_TIMEOUT) {
                    Err(err) if crate::port::lost(&err) => return Err(err),
                    Err(_) => continue,
                    Ok(()) => {}
                }
            }
            if let Some(body) = self.to_us(&frame) {
                self.scope_frame(body);
            }
        }
        Ok(self.scope.as_mut().and_then(|s| s.done.take()))
    }

    /// Show this many hertz with the dial in the middle. It stays so on the
    /// radio, also after the scope is stopped.
    ///
    /// # Errors
    ///
    /// The scope was not started, the radio has no such width, or it refused.
    pub fn set_scope_width(&mut self, width_hz: u32) -> io::Result<()> {
        if self.scope.is_none() {
            return Err(io::ErrorKind::NotConnected.into());
        }
        if !SCOPE_WIDTHS.contains(&width_hz) {
            return Err(super::invalid("the scope does not have this width"));
        }
        // The main scope, with the dial in the middle.
        self.civ(0x27, Some(0x14), &[0, 0])?;
        // The radio counts to each side.
        let [a, b, c, d, e] = super::civ::to_bcd(u64::from(width_hz / 2));
        self.civ(0x27, Some(0x15), &[0, a, b, c, d, e]).map(drop)
    }

    /// Stop the scope data and leave the scope switched as it was.
    ///
    /// # Errors
    ///
    /// The radio did not confirm.
    pub fn stop_scope(&mut self) -> io::Result<()> {
        let Some(was_off) = self.scope.as_ref().map(|s| s.was_off) else {
            return Ok(());
        };
        let quiet = self.civ(0x27, Some(0x11), &[0]).map(drop);
        let off = if was_off {
            self.civ(0x27, Some(0x10), &[0]).map(drop)
        } else {
            Ok(())
        };
        self.scope = None;
        quiet.and(off)
    }

    /// Take a frame when it is one of the scope. A radio can still send it
    /// when a program before this one asked.
    pub(super) fn scope_frame(&mut self, body: &[u8]) -> bool {
        let [0x27, 0x00, data @ ..] = body else {
            return false;
        };
        if let Some(scope) = &mut self.scope {
            scope.take(data);
        }
        true
    }
}

impl super::Options {
    /// Whether the band scope can come over this port.
    ///
    /// # Errors
    ///
    /// The radio has none that can be read, or the port is too slow.
    pub fn check_scope(&self) -> io::Result<()> {
        let civ = matches!(self.model.profile().protocol, Protocol::Civ { .. });
        if !civ || !self.model.has_scope() {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "the band scope of this radio cannot be read",
            ));
        }
        match self.port {
            super::Port::Serial { baud, .. } if baud < SCOPE_BAUD => Err(super::invalid(
                "the band scope needs a serial port at 115200 baud",
            )),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scope() -> Scope {
        Scope {
            form: Model::Ic7300.scope().unwrap(),
            was_off: false,
            line: None,
            done: None,
        }
    }

    /// 14.000 to 14.350 MHz, fixed.
    const HEAD: [u8; 12] = [
        1, 0x00, 0x00, 0x00, 0x14, 0x00, 0x00, 0x00, 0x35, 0x14, 0x00, 0,
    ];

    fn part(n: u8, of: u8, rest: &[u8]) -> Vec<u8> {
        [&[0, n, of][..], rest].concat()
    }

    fn parts(fill: u8) -> Vec<Vec<u8>> {
        let mut all = vec![part(1, 0x11, &HEAD)];
        for n in 2..=9 {
            all.push(part(n, 0x11, &[fill; 50]));
        }
        all.push(part(0x10, 0x11, &[fill; 50]));
        all.push(part(0x11, 0x11, &[fill; 25]));
        all
    }

    #[test]
    fn a_line_in_eleven_parts_is_put_together() {
        let mut s = scope();
        for p in parts(80) {
            assert!(s.done.is_none());
            s.take(&p);
        }
        let got = s.done.unwrap();
        assert_eq!((got.low_hz, got.high_hz), (14_000_000, 14_350_000));
        assert_eq!((got.levels.len(), got.top), (475, 160));
    }

    #[test]
    fn a_line_with_a_part_missing_or_damaged_is_dropped() {
        for change in [
            (|p| drop(p.remove(4))) as fn(&mut Vec<Vec<u8>>),
            |p| p[3].truncate(20),
            |p| p[5][9] = 161,
            |p| p[0][5] = 0xaa,
            |p| p.swap(2, 3),
            |p| p[10].push(1),
        ] {
            let mut all = parts(80);
            change(&mut all);
            let mut s = scope();
            all.iter().for_each(|p| s.take(p));
            assert_eq!(s.done, None);
            // The next one is whole again.
            parts(7).iter().for_each(|p| s.take(p));
            assert_eq!(s.done.unwrap().levels, [7; 475]);
        }
    }

    #[test]
    fn center_and_span_a_whole_line_and_the_end_of_the_range() {
        let mut s = scope();
        // 7.1 MHz, 50 kHz to each side, all in one frame.
        let head = [0, 0x00, 0x00, 0x10, 0x07, 0x00, 0x00, 0x00, 0x05, 0, 0, 0];
        s.take(&part(1, 1, &[&head[..], &[9; 475]].concat()));
        let got = s.done.take().unwrap();
        assert_eq!((got.low_hz, got.high_hz), (7_050_000, 7_150_000));
        assert_eq!(got.levels, [9; 475]);
        // Out of range has no points.
        s.take(&part(1, 1, &head));
        assert!(s.done.take().unwrap().levels.is_empty());
        // The other receiver is not mixed in.
        s.take(&part(1, 0x11, &HEAD));
        s.take(&[1, 1, 1, 0]);
        assert_eq!(s.line.as_ref().unwrap().part, 1);
        assert_eq!(hertz(&[0x00, 0x50, 0x00, 0x00, 0xf0]), Some(-5_000));
    }
}
