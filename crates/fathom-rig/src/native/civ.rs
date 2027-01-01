// SPDX-License-Identifier: GPL-2.0-or-later

use super::{bad, Session};
use crate::IO_TIMEOUT;
use std::{io, time::Instant};

/// Ten digits, lowest first.
pub(super) fn to_bcd(mut hz: u64) -> [u8; 5] {
    let mut data = [0; 5];
    for byte in &mut data {
        *byte = (((hz / 10 % 10) << 4) | (hz % 10)) as u8;
        hz /= 100;
    }
    data
}

impl Session {
    // CI-V commands 03/04 read frequency and mode. 05/06 expect FB or FA.
    pub(super) fn civ(&mut self, cmd: u8, sub: Option<u8>, data: &[u8]) -> io::Result<Vec<u8>> {
        let mut request = vec![0xfe, 0xfe, self.address, 0xe0, cmd];
        request.extend(sub);
        request.extend_from_slice(data);
        request.push(0xfd);
        self.send(&request)?;
        let deadline = Instant::now() + IO_TIMEOUT;
        let mut others = 0;
        while others < 8 {
            let reply = self.frame(0xfd, deadline)?;
            // Ignore echoed requests, broadcasts and other stations on the bus.
            let Some(body) = self.to_us(&reply) else {
                others += 1;
                continue;
            };
            // The deadline bounds how many of these there can be.
            if self.scope_frame(body) {
                continue;
            }
            others += 1;
            match body {
                [0xfa] => return Err(bad("CI-V command refused")),
                [0xfb] if !data.is_empty() => return Ok(Vec::new()),
                [id, value @ ..] if data.is_empty() && *id == cmd => match sub {
                    None => return Ok(value.to_vec()),
                    Some(s) if value.first() == Some(&s) => return Ok(value[1..].to_vec()),
                    _ => continue,
                },
                _ => continue,
            }
        }
        Err(bad("no matching CI-V response"))
    }
    /// What a frame from the radio to this computer carries.
    pub(super) fn to_us<'a>(&self, frame: &'a [u8]) -> Option<&'a [u8]> {
        frame.strip_prefix(&[0xfe, 0xfe, 0xe0, self.address])
    }
    pub(super) fn civ_frequency(&mut self) -> io::Result<u64> {
        let bytes = self.civ(3, None, &[])?;
        if bytes.len() != 5 {
            return Err(bad("CI-V frequency must contain five bytes"));
        }
        bytes.iter().rev().try_fold(0, |hz, byte| {
            let (hi, lo) = (byte >> 4, byte & 15);
            if hi > 9 || lo > 9 {
                return Err(bad("invalid BCD frequency"));
            }
            Ok(hz * 100 + u64::from(hi * 10 + lo))
        })
    }
    pub(super) fn civ_mode(&mut self) -> io::Result<u8> {
        match self.civ(4, None, &[])?.as_slice() {
            [mode] | [mode, 1..=3] => Ok(*mode),
            _ => Err(bad("invalid CI-V mode or filter")),
        }
    }
    pub(super) fn civ_set(&mut self, hz: u64, mode: Option<u8>) -> io::Result<()> {
        self.civ(5, None, &to_bcd(hz))?;
        if let Some(code) = mode {
            self.civ(6, None, &[code])?;
        }
        Ok(())
    }
}

/// IC-7300 receiver levels on the radio's 0..=255 scale.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Level {
    Audio = 0x01,
    RfGain = 0x02,
    Squelch = 0x03,
    NoiseReduction = 0x06,
    InnerPbt = 0x07,
    OuterPbt = 0x08,
    CwPitch = 0x09,
    NoiseBlanker = 0x12,
}

/// Binary receiver functions in the IC-7300 CI-V 16 command group.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum ReceiverSwitch {
    NoiseBlanker = 0x22,
    NoiseReduction = 0x40,
    AutoNotch = 0x41,
    ManualNotch = 0x48,
}

fn decode_level(bytes: &[u8]) -> io::Result<u8> {
    if let [hundreds, rest] = bytes {
        if *hundreds <= 2 && rest >> 4 <= 9 && rest & 15 <= 9 {
            let value = u16::from(*hundreds) * 100 + u16::from((rest >> 4) * 10 + (rest & 15));
            if let Ok(level) = u8::try_from(value) {
                return Ok(level);
            }
        }
    }
    Err(bad("invalid CI-V level"))
}

impl Session {
    fn require_ic7300(&self) -> io::Result<()> {
        if self.profile.model != super::Model::Ic7300 {
            return Err(io::ErrorKind::Unsupported.into());
        }
        Ok(())
    }

    /// Read the uncalibrated S-meter. No transmit-state query.
    pub fn signal_strength(&mut self) -> io::Result<u8> {
        self.require_ic7300()?;
        decode_level(&self.civ(0x15, Some(0x02), &[])?)
    }

    /// Read or set a receiver level. Return the actual (possibly quantized) value.
    pub fn level(&mut self, control: Level, set: Option<u8>) -> io::Result<u8> {
        self.require_ic7300()?;
        let sub = Some(control as u8);
        if let Some(n) = set {
            self.civ(0x14, sub, &[n / 100, ((n / 10 % 10) << 4) | (n % 10)])?;
        }
        decode_level(&self.civ(0x14, sub, &[])?)
    }

    /// Read or set a receiver function. The radio may reject it in some modes.
    pub fn receiver_switch(
        &mut self,
        control: ReceiverSwitch,
        set: Option<bool>,
    ) -> io::Result<bool> {
        self.require_ic7300()?;
        let sub = Some(control as u8);
        if let Some(on) = set {
            self.civ(0x16, sub, &[u8::from(on)])?;
        }
        match self.civ(0x16, sub, &[])?.as_slice() {
            [0] => Ok(false),
            [1] => Ok(true),
            _ => Err(bad("invalid CI-V receiver switch")),
        }
    }
}
