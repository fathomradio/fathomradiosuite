// SPDX-License-Identifier: GPL-2.0-or-later

//! The radio's meters, clarifier (RIT), antenna switch and transmit power,
//! through `rigctld`.
//!
//! They are read only while somebody looks or a rule watches them, so a slow serial line has its
//! time for the dial. What the radio does not have is soon not asked for any more.
//! Passive receive reads and sets them, too: none of them transmits, and
//! nothing here asks whether the radio does unless the station may transmit.
//!
//! The commands and their answers are those of the `rigctl(1)` manual page,
//! tried with the dummy radio of Hamlib 4.5.

use std::io;
use std::time::Instant;

use fathom_ipc::{RadioAbilities, RadioExtras, RadioMeters};
use fathom_rig::rigctld::Client;

use crate::rules::Meter;

/// The widest clarifier that is set, in hertz.
const RIT_MOST: i32 = 9_999;

/// An antenna socket that the operator gave a name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Socket {
    /// 1 is the first.
    pub number: u8,
    pub name: String,
}

/// `1=Vertical,2=Beam`.
///
/// # Errors
///
/// It is written another way.
pub fn sockets(text: &str) -> Result<Vec<Socket>, String> {
    let bad = || "--antennas looks like 1=Vertical,2=Beam".to_string();
    let mut found: Vec<Socket> = Vec::new();
    for one in text.split(',') {
        let (number, name) = one.split_once('=').ok_or_else(bad)?;
        let number: u8 = number.trim().parse().map_err(|_| bad())?;
        let name = name.trim();
        let fits = (1..=8).contains(&number)
            && (1..=24).contains(&name.chars().count())
            && !name.chars().any(char::is_control)
            && !found.iter().any(|s| s.number == number || s.name == name);
        if !fits {
            return Err(bad());
        }
        found.push(Socket {
            number,
            name: name.into(),
        });
    }
    Ok(found)
}

/// Whether the radio has one of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Has {
    /// It refused this many times in a row. One time may be a busy radio.
    Maybe(u8),
    No,
}

const REFUSALS: u8 = 3;

impl Default for Has {
    fn default() -> Self {
        Self::Maybe(0)
    }
}

#[derive(Debug, Default)]
pub(crate) struct Extras {
    sockets: Vec<Socket>,
    now: RadioExtras,
    signal: Has,
    rit: Has,
    antenna: Has,
    tuner: Has,
    meters: [Has; Meter::ALL.len()],
    read: Option<Instant>,
}

impl Extras {
    pub(crate) fn new(sockets: Vec<Socket>) -> Self {
        Self {
            sockets,
            ..Self::default()
        }
    }

    pub(crate) fn now(&self) -> RadioExtras {
        self.now.clone()
    }

    /// Read them when the last time is `every_ms` ago. Whether it was.
    pub(crate) fn look(&mut self, client: &mut Client, every_ms: u64) -> bool {
        let early = |at: Instant| at.elapsed().as_millis() < u128::from(every_ms);
        if every_ms == 0 || self.read.is_some_and(early) {
            return false;
        }
        self.read = Some(Instant::now());
        self.abilities(client);
        self.now.signal_db = ask(&mut self.signal, || {
            let line = one(client, "l STRENGTH")?;
            line.parse().map_err(io::Error::other)
        });
        self.now.rit_hz = ask(&mut self.rit, || {
            one(client, "j")?.parse().map_err(io::Error::other)
        });
        if self.has_tuner() {
            self.now.tuner = ask(&mut self.tuner, || tuner(client));
        }
        if !self.sockets.is_empty() {
            let number = ask(&mut self.antenna, || antenna(client));
            self.name_antenna(number);
        }
        true
    }

    /// Ask the radio once what it can do. What it cannot is then never asked
    /// for. A list that it refuses says nothing, and each thing is tried.
    fn abilities(&mut self, client: &mut Client) {
        if self.now.can.is_some() {
            return;
        }
        let mut list = |command: &str, lines: usize| match client.command(command, lines) {
            Ok(got) => Some(words(&got[0])),
            // `Other` is an answer that says no. The rest are breaks of the line.
            Err(e) if e.kind() == io::ErrorKind::Other => Some(Vec::new()),
            Err(_) => None,
        };
        // A list for setting ends with a line that says how it went.
        let (Some(tells), Some(sets), Some(switches), Some(modes)) = (
            list("l ?", 1),
            list("L ?", 2),
            list("U ?", 2),
            list("M ?", 2),
        ) else {
            return;
        };
        if !tells.is_empty() {
            let lacks = |name: &str| !tells.iter().any(|t| t == name);
            if lacks("STRENGTH") {
                self.signal = Has::No;
            }
            for (meter, has) in Meter::ALL.into_iter().zip(&mut self.meters) {
                if lacks(level(meter)) {
                    *has = Has::No;
                }
            }
        }
        self.now.can = Some(RadioAbilities {
            tells,
            sets,
            switches,
            modes,
        });
    }

    /// Read these meters. A radio that answers with a value that makes no
    /// sense, such as an SWR of zero, did not measure.
    pub(crate) fn meters(&mut self, client: &mut Client, asked: &[Meter]) -> RadioMeters {
        let mut read = RadioMeters::default();
        self.abilities(client);
        for (meter, has) in Meter::ALL.into_iter().zip(&mut self.meters) {
            if !asked.contains(&meter) {
                continue;
            }
            let level = level(meter);
            let (lowest, most, times) = match meter {
                Meter::Swr => (1.0, 999.0, 100.0),
                Meter::Power => (0.0, 100_000.0, 1.0),
                Meter::Volts => (1.0, 1000.0, 1000.0),
                Meter::Temperature => (-100.0, 500.0, 1.0),
            };
            let value: Option<f64> = ask(has, || {
                let line = one(client, &format!("l {level}"))?;
                line.parse().map_err(io::Error::other)
            });
            let value = value.filter(|v| (lowest..=most).contains(v));
            let value = value.map(|v| (v * times).round() as i32);
            let positive = value.and_then(|v| u32::try_from(v).ok());
            match meter {
                Meter::Swr => read.swr_hundredths = positive,
                Meter::Power => read.power_w = positive,
                Meter::Volts => read.supply_mv = positive,
                Meter::Temperature => read.temperature_c = value,
            }
        }
        read
    }

    /// Whether the radio may have this meter.
    pub(crate) fn has_meter(&self, meter: Meter) -> bool {
        let at = Meter::ALL.iter().position(|m| *m == meter);
        at.is_some_and(|at| self.meters[at] != Has::No)
    }

    fn name_antenna(&mut self, number: Option<u8>) {
        let known = self.sockets.iter().find(|s| Some(s.number) == number);
        self.now.antenna = known.map(|s| s.name.clone());
        self.now.antennas = match self.antenna {
            Has::No => Vec::new(),
            Has::Maybe(_) => self.sockets.iter().map(|s| s.name.clone()).collect(),
        };
    }

    /// Set the clarifier. Zero switches its effect off.
    pub(crate) fn set_rit(&mut self, client: &mut Client, hz: i32) -> Result<(), String> {
        if hz.abs() > RIT_MOST {
            return Err(format!("the clarifier goes to {RIT_MOST} Hz"));
        }
        let text = |e: io::Error| e.to_string();
        client.command(&format!("J {hz}"), 1).map_err(text)?;
        let got = one(client, "j").map_err(text)?;
        self.now.rit_hz = got.parse().ok();
        // Some radios move in steps of 10 Hz.
        match self.now.rit_hz {
            Some(now) if (now - hz).abs() <= 10 => Ok(()),
            _ => Err("the radio did not take the clarifier".into()),
        }
    }

    /// Only a radio that lists the switch is asked for it.
    fn has_tuner(&self) -> bool {
        let can = self.now.can.as_ref();
        can.is_some_and(|c| c.switches.iter().any(|s| s == "TUNER"))
    }

    /// Switch the tuner in or out. This is not the command to tune.
    pub(crate) fn set_tuner(&mut self, client: &mut Client, on: bool) -> Result<(), String> {
        self.abilities(client);
        if !self.has_tuner() {
            return Err("the radio has no switch for a tuner".into());
        }
        let text = |e: io::Error| e.to_string();
        let order = format!("U TUNER {}", u8::from(on));
        client.command(&order, 1).map_err(text)?;
        self.now.tuner = Some(tuner(client).map_err(text)?);
        if self.now.tuner == Some(on) {
            Ok(())
        } else {
            Err("the radio did not switch the tuner".into())
        }
    }

    /// The power, in percent of the most that the radio gives.
    pub(crate) fn power(client: &mut Client) -> Result<u8, String> {
        let text = one(client, "l RFPOWER").map_err(|e| match e.kind() {
            io::ErrorKind::Other => "this radio does not tell its power".into(),
            _ => e.to_string(),
        })?;
        let part: f64 = text.parse().unwrap_or(f64::NAN);
        if (0.0..=1.0).contains(&part) {
            Ok((part * 100.0).round() as u8)
        } else {
            Err("the radio told a power that makes no sense".into())
        }
    }

    /// Set the power, and read what the radio made of it.
    pub(crate) fn set_power(client: &mut Client, percent: u8) -> Result<u8, String> {
        // Without an answer to compare with, nobody would know what was set.
        Self::power(client)?;
        let order = format!("L RFPOWER {:.2}", f64::from(percent) / 100.0);
        client.command(&order, 1).map_err(|e| e.to_string())?;
        Self::power(client)
    }

    /// Choose an antenna by the name the operator gave it.
    pub(crate) fn set_antenna(&mut self, client: &mut Client, name: &str) -> Result<(), String> {
        let socket = self.sockets.iter().find(|s| s.name == name);
        let number = socket.ok_or("there is no antenna of that name")?.number;
        let text = |e: io::Error| e.to_string();
        client.command(&format!("Y {number} 0"), 1).map_err(text)?;
        let got = antenna(client).map_err(text)?;
        self.name_antenna(Some(got));
        if got == number || got == 0 {
            Ok(())
        } else {
            Err("the radio did not switch the antenna".into())
        }
    }

    /// The radio went away. Another one may come back.
    pub(crate) fn forget(&mut self) {
        *self = Self::new(std::mem::take(&mut self.sockets));
    }
}

/// What Hamlib calls a meter.
fn level(meter: Meter) -> &'static str {
    match meter {
        Meter::Swr => "SWR",
        Meter::Power => "RFPOWER_METER_WATTS",
        Meter::Volts => "VD_METER",
        Meter::Temperature => "TEMP_METER",
    }
}

/// The words of a list, when it looks like one. It is shown and sent on.
fn words(line: &str) -> Vec<String> {
    let fits = |w: &&str| {
        let plain = |c: char| c.is_ascii_alphanumeric() || "_-".contains(c);
        w.len() <= 32 && w.starts_with(|c: char| c.is_ascii_alphabetic()) && w.chars().all(plain)
    };
    let all = line.split_whitespace().filter(fits);
    all.take(80).map(String::from).collect()
}

/// `read`, unless the radio said before that it has no such thing.
fn ask<T>(has: &mut Has, read: impl FnOnce() -> io::Result<T>) -> Option<T> {
    let Has::Maybe(refused) = *has else {
        return None;
    };
    match read() {
        Ok(value) => {
            *has = Has::default();
            Some(value)
        }
        // `Other` is an answer that says no. The rest are breaks of the line.
        Err(e) if e.kind() == io::ErrorKind::Other => {
            *has = if refused + 1 < REFUSALS {
                Has::Maybe(refused + 1)
            } else {
                Has::No
            };
            None
        }
        Err(_) => None,
    }
}

fn one(client: &mut Client, command: &str) -> io::Result<String> {
    Ok(client.command(command, 1)?.swap_remove(0))
}

fn tuner(client: &mut Client) -> io::Result<bool> {
    match one(client, "u TUNER")?.as_str() {
        "0" => Ok(false),
        // Some radios add whether it is tuning now.
        n if n.parse::<u8>().is_ok() => Ok(true),
        _ => Err(io::Error::other("the radio does not say")),
    }
}

/// The answer has four lines: the antenna, its option, and those for
/// transmitting and receiving. Zero is a radio that can switch and does not
/// say where it is.
fn antenna(client: &mut Client) -> io::Result<u8> {
    let lines = client.command("y 0", 4)?;
    let number = lines[0].strip_prefix("ANT");
    let number = number.map(|n| n.parse().unwrap_or(0));
    number.ok_or_else(|| io::Error::other("the radio does not say which antenna it uses"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sockets_have_a_number_and_a_name() {
        let two = sockets("1=Vertical, 2 = Beam 20").unwrap();
        assert_eq!((two[1].number, two[1].name.as_str()), (2, "Beam 20"));
        for bad in [
            "", "1", "0=a", "9=a", "x=a", "1=", "1=a,1=b", "1=a,2=a", "1=a,",
        ] {
            assert!(sockets(bad).is_err(), "{bad}");
        }
    }
}
