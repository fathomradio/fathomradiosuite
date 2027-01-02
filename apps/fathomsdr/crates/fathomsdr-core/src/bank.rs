//! Memory banks: named receiver settings in a plain CSV file.
//!
//! The first row names the columns, in any order:
//!
//! | Column | Value |
//! | --- | --- |
//! | `label` | Your name for the memory. |
//! | `frequency_hz` | Dial frequency in Hz. |
//! | `width_hz` | Passband width in Hz. |
//! | `mode` | `am`, `fm`, `usb`, `lsb` or `cw`. |
//! | `deviation_hz` | FM only. Empty means a fifth of the width. |
//! | `pitch_hz` | CW only. Empty means 600. |
//! | `grid` | Known Maidenhead locator of the transmitter. |
//! | `group` | Group within the file. |
//! | `lockout` | `yes` to skip the memory in a scan. |
//!
//! The first four are required. A file loads completely or not at all, and
//! every error names its line.
//!
//! [`Bank::from_chirp`] and [`Bank::to_chirp`] exchange lists with CHIRP's
//! generic CSV, following its published column descriptions.

use std::fmt::{self, Write as _};

use crate::{Demod, Memory, ReceiverConfig};

const COLUMNS: [&str; 9] = [
    "label",
    "frequency_hz",
    "width_hz",
    "mode",
    "deviation_hz",
    "pitch_hz",
    "grid",
    "group",
    "lockout",
];

/// Audio rate given to memories from a bank, Hz.
const AUDIO_RATE_HZ: f64 = 8000.0;
const DEFAULT_PITCH_HZ: f64 = 600.0;

/// A memory with what the scanner itself does not need.
#[derive(Debug, Clone, PartialEq)]
pub struct BankMemory {
    pub memory: Memory,
    /// Known locator of the transmitter, normalized.
    pub grid: Option<String>,
    /// Empty for none.
    pub group: String,
}

/// Why a list was refused. Nothing was loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BankError {
    /// Line in the file, from 1.
    pub line: usize,
    pub reason: String,
}

impl fmt::Display for BankError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.reason)
    }
}

impl std::error::Error for BankError {}

fn bad(line: usize, reason: impl Into<String>) -> BankError {
    BankError {
        line,
        reason: reason.into(),
    }
}

/// An ordered list of memories.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Bank {
    memories: Vec<BankMemory>,
}

impl Bank {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn memories(&self) -> &[BankMemory] {
        &self.memories
    }

    /// Add a memory. The label must be new within its group.
    pub fn add(&mut self, memory: BankMemory) -> Result<(), String> {
        check(&memory)?;
        let label = &memory.memory.label;
        if self
            .memories
            .iter()
            .any(|m| m.group == memory.group && m.memory.label == *label)
        {
            return Err(if memory.group.is_empty() {
                format!("{label} is already in the bank")
            } else {
                format!("{label} is already in group {}", memory.group)
            });
        }
        self.memories.push(memory);
        Ok(())
    }

    /// Memories whose label or group contains `text`, ignoring case, or
    /// whose passband holds it when it is a frequency in Hz.
    pub fn find<'a>(&'a self, text: &str) -> impl Iterator<Item = &'a BankMemory> {
        let wanted = text.to_lowercase();
        let hz: Option<f64> = text.parse().ok();
        self.memories.iter().filter(move |m| {
            m.memory.label.to_lowercase().contains(&wanted)
                || m.group.to_lowercase().contains(&wanted)
                || hz.is_some_and(|hz| {
                    let (low, high) = passband(&m.memory.config);
                    (low..=high).contains(&hz)
                })
        })
    }

    pub fn parse(text: &str) -> Result<Self, BankError> {
        let mut rows = rows(text)?.into_iter();
        let (line, header) = rows.next().ok_or_else(|| bad(1, "the file is empty"))?;
        let mut at = [None; COLUMNS.len()];
        for (i, name) in header.iter().enumerate() {
            let column = COLUMNS
                .iter()
                .position(|c| c.eq_ignore_ascii_case(name.trim()))
                .ok_or_else(|| bad(line, format!("unknown column {name}")))?;
            if at[column].replace(i).is_some() {
                return Err(bad(line, format!("column {name} appears twice")));
            }
        }
        if let Some(i) = (0..4).find(|&i| at[i].is_none()) {
            return Err(bad(line, format!("missing column {}", COLUMNS[i])));
        }
        let mut bank = Self::new();
        for (line, row) in rows {
            if row.len() != header.len() {
                return Err(bad(
                    line,
                    format!("expected {} fields, found {}", header.len(), row.len()),
                ));
            }
            let field = |c: usize| at[c].map_or("", |i| row[i].trim());
            let number = |c: usize| -> Result<Option<f64>, BankError> {
                match field(c) {
                    "" => Ok(None),
                    text => match text.parse::<f64>() {
                        Ok(v) if v.is_finite() => Ok(Some(v)),
                        _ => Err(bad(line, format!("invalid {} {text}", COLUMNS[c]))),
                    },
                }
            };
            let need =
                |c: usize| number(c)?.ok_or_else(|| bad(line, format!("missing {}", COLUMNS[c])));
            let (dial_hz, bandwidth_hz) = (need(1)?, need(2)?);
            let (deviation, pitch) = (number(4)?, number(5)?);
            let demod = match field(3).to_ascii_lowercase().as_str() {
                "am" => Demod::Am,
                "fm" => Demod::Fm {
                    deviation_hz: deviation.unwrap_or(bandwidth_hz / 5.0),
                },
                "usb" => Demod::Usb,
                "lsb" => Demod::Lsb,
                "cw" => Demod::Cw {
                    pitch_hz: pitch.unwrap_or(DEFAULT_PITCH_HZ),
                },
                other => return Err(bad(line, format!("invalid mode {other}"))),
            };
            if deviation.is_some() && !matches!(demod, Demod::Fm { .. }) {
                return Err(bad(line, "deviation_hz is for fm only"));
            }
            if pitch.is_some() && !matches!(demod, Demod::Cw { .. }) {
                return Err(bad(line, "pitch_hz is for cw only"));
            }
            let grid = match field(6) {
                "" => None,
                text => {
                    Some(locator(text).ok_or_else(|| bad(line, format!("{text} is not a grid")))?)
                }
            };
            let lockout = match field(8).to_ascii_lowercase().as_str() {
                "" | "no" => false,
                "yes" => true,
                other => return Err(bad(line, format!("lockout is yes or no, not {other}"))),
            };
            bank.add(BankMemory {
                memory: Memory {
                    label: field(0).to_owned(),
                    config: ReceiverConfig {
                        dial_hz,
                        bandwidth_hz,
                        demod,
                        audio_rate_hz: AUDIO_RATE_HZ,
                    },
                    lockout,
                },
                grid,
                group: field(7).to_owned(),
            })
            .map_err(|reason| bad(line, reason))?;
        }
        Ok(bank)
    }

    /// The bank as CSV. [`parse`](Self::parse) gives the same bank back.
    pub fn to_csv(&self) -> String {
        let mut out = COLUMNS.join(",");
        out.push('\n');
        for m in &self.memories {
            let c = &m.memory.config;
            let (mode, deviation, pitch) = match c.demod {
                Demod::Am => ("am", String::new(), String::new()),
                Demod::Fm { deviation_hz } => ("fm", deviation_hz.to_string(), String::new()),
                Demod::Usb => ("usb", String::new(), String::new()),
                Demod::Lsb => ("lsb", String::new(), String::new()),
                Demod::Cw { pitch_hz } => ("cw", String::new(), pitch_hz.to_string()),
            };
            let _ = writeln!(
                out,
                "{},{},{},{mode},{deviation},{pitch},{},{},{}",
                quoted(&m.memory.label),
                c.dial_hz,
                c.bandwidth_hz,
                m.grid.as_deref().unwrap_or(""),
                quoted(&m.group),
                if m.memory.lockout { "yes" } else { "" }
            );
        }
        out
    }

    /// Read a CHIRP generic CSV. CHIRP gives a mode and no width, so the
    /// width is the usual one for that mode. The second value explains each
    /// row left out because FathomSDR cannot listen in its mode.
    pub fn from_chirp(text: &str) -> Result<(Self, Vec<String>), BankError> {
        let mut rows = rows(text)?.into_iter();
        let (line, header) = rows.next().ok_or_else(|| bad(1, "the file is empty"))?;
        let column = |name: &str| header.iter().position(|h| h.trim() == name);
        let need = |name: &str| {
            column(name).ok_or_else(|| bad(line, format!("missing CHIRP column {name}")))
        };
        let (location, name, frequency, mode) = (
            need("Location")?,
            need("Name")?,
            need("Frequency")?,
            need("Mode")?,
        );
        let skip = column("Skip");
        let mut bank = Self::new();
        let mut left_out = Vec::new();
        for (line, row) in rows {
            if row.len() != header.len() {
                return Err(bad(
                    line,
                    format!("expected {} fields, found {}", header.len(), row.len()),
                ));
            }
            let mhz: f64 = row[frequency]
                .trim()
                .parse()
                .map_err(|_| bad(line, format!("invalid Frequency {}", row[frequency])))?;
            let channel = row[location].trim();
            let (bandwidth_hz, demod) = match row[mode].trim() {
                "FM" => (
                    16_000.0,
                    Demod::Fm {
                        deviation_hz: 5_000.0,
                    },
                ),
                "NFM" => (
                    11_000.0,
                    Demod::Fm {
                        deviation_hz: 2_500.0,
                    },
                ),
                "WFM" => (
                    200_000.0,
                    Demod::Fm {
                        deviation_hz: 75_000.0,
                    },
                ),
                "AM" => (8_000.0, Demod::Am),
                "USB" => (2_700.0, Demod::Usb),
                "LSB" => (2_700.0, Demod::Lsb),
                "CW" => (
                    500.0,
                    Demod::Cw {
                        pitch_hz: DEFAULT_PITCH_HZ,
                    },
                ),
                other => {
                    left_out.push(format!("channel {channel}: mode {other}"));
                    continue;
                }
            };
            let label = match row[name].trim() {
                "" => format!("Channel {channel}"),
                name => name.to_owned(),
            };
            let mut entry = BankMemory {
                memory: Memory {
                    label: label.clone(),
                    config: ReceiverConfig {
                        // Whole Hz, so 145.55 MHz does not pick up a fraction.
                        dial_hz: (mhz * 1e6).round(),
                        bandwidth_hz,
                        demod,
                        audio_rate_hz: AUDIO_RATE_HZ,
                    },
                    lockout: skip.is_some_and(|i| row[i].trim() == "S"),
                },
                grid: None,
                group: String::new(),
            };
            // CHIRP allows a name on several channels.
            if bank.memories.iter().any(|m| m.memory.label == label) {
                entry.memory.label = format!("{label} ({channel})");
            }
            bank.add(entry).map_err(|reason| bad(line, reason))?;
        }
        Ok((bank, left_out))
    }

    /// The bank as a CHIRP generic CSV. Every row has transmit off. CHIRP
    /// has no width, grid or group, so those are not carried, and FM becomes
    /// the nearest of its three deviations.
    pub fn to_chirp(&self) -> String {
        let mut out = String::from("Location,Name,Frequency,Duplex,Offset,Mode,Skip\n");
        for (i, m) in self.memories.iter().enumerate() {
            let mode = match m.memory.config.demod {
                Demod::Am => "AM",
                Demod::Fm { deviation_hz } if deviation_hz <= 3_750.0 => "NFM",
                Demod::Fm { deviation_hz } if deviation_hz <= 40_000.0 => "FM",
                Demod::Fm { .. } => "WFM",
                Demod::Usb => "USB",
                Demod::Lsb => "LSB",
                Demod::Cw { .. } => "CW",
            };
            let _ = writeln!(
                out,
                "{i},{},{:.6},off,0.000000,{mode},{}",
                quoted(&m.memory.label),
                m.memory.config.dial_hz / 1e6,
                if m.memory.lockout { "S" } else { "" }
            );
        }
        out
    }
}

fn check(m: &BankMemory) -> Result<(), String> {
    let c = &m.memory.config;
    let positive = |v: f64| v.is_finite() && v > 0.0;
    if m.memory.label.is_empty() {
        return Err("a memory needs a label".into());
    }
    if [&m.memory.label, &m.group]
        .iter()
        .any(|t| t.trim() != t.as_str() || t.chars().any(char::is_control))
    {
        return Err("labels and groups cannot hold line breaks or outer spaces".into());
    }
    if !positive(c.dial_hz) || !positive(c.bandwidth_hz) {
        return Err("frequency and width must be above 0".into());
    }
    match c.demod {
        Demod::Fm { deviation_hz } if !positive(deviation_hz) => {
            Err("deviation must be above 0".into())
        }
        Demod::Cw { pitch_hz } if !positive(pitch_hz) || pitch_hz > 5_000.0 => {
            Err("pitch must be above 0 and at most 5000 Hz".into())
        }
        _ => Ok(()),
    }
}

fn passband(c: &ReceiverConfig) -> (f64, f64) {
    match c.demod {
        Demod::Usb => (c.dial_hz, c.dial_hz + c.bandwidth_hz),
        Demod::Lsb => (c.dial_hz - c.bandwidth_hz, c.dial_hz),
        _ => (
            c.dial_hz - c.bandwidth_hz / 2.0,
            c.dial_hz + c.bandwidth_hz / 2.0,
        ),
    }
}

/// A 4, 6 or 8 character Maidenhead locator, normalized, or `None`.
pub fn locator(text: &str) -> Option<String> {
    let b = text.as_bytes();
    if !matches!(b.len(), 4 | 6 | 8) {
        return None;
    }
    let ok = b.iter().enumerate().all(|(i, &c)| match i {
        0 | 1 => (b'A'..=b'R').contains(&c.to_ascii_uppercase()),
        2 | 3 | 6 | 7 => c.is_ascii_digit(),
        _ => (b'A'..=b'X').contains(&c.to_ascii_uppercase()),
    });
    ok.then(|| {
        text.char_indices()
            .map(|(i, c)| {
                if (4..6).contains(&i) {
                    c.to_ascii_lowercase()
                } else {
                    c.to_ascii_uppercase()
                }
            })
            .collect()
    })
}

fn quoted(text: &str) -> String {
    if text.contains([',', '"']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_owned()
    }
}

/// CSV rows with their line numbers. Blank lines are skipped.
fn rows(text: &str) -> Result<Vec<(usize, Vec<String>)>, BankError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let mut fields = vec![String::new()];
        let mut chars = line.chars().peekable();
        while let Some(c) = chars.next() {
            let field = fields.last_mut().expect("never empty");
            match c {
                ',' => fields.push(String::new()),
                '"' if field.is_empty() => loop {
                    match chars.next() {
                        Some('"') if chars.peek() == Some(&'"') => {
                            chars.next();
                            field.push('"');
                        }
                        Some('"') if matches!(chars.peek(), None | Some(',')) => break,
                        Some('"') => return Err(bad(i + 1, "text after a closing quote")),
                        Some(c) => field.push(c),
                        None => return Err(bad(i + 1, "a quote is not closed")),
                    }
                },
                '"' => return Err(bad(i + 1, "a quote inside an unquoted field")),
                c => field.push(c),
            }
        }
        out.push((i + 1, fields));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BANK: &str =
        "\u{feff}label,mode,frequency_hz,width_hz,group,lockout,grid,pitch_hz,deviation_hz\r
\"Net, \"\"evening\"\"\",am,7106000,3000,Nets,,fn31PR,,\r
Beacon,CW,14100000,500,Beacons,yes,,700,\r

Repeater,fm,146940000,16000,,no,,,5000\r
Wide,fm,146940000,20000,Nets,,,,\r
Sideband,usb,14250000.5,2700,,,,,\r
";

    #[test]
    fn banks_load_and_round_trip() {
        let bank = Bank::parse(BANK).unwrap();
        let [net, beacon, repeater, wide, side] = bank.memories() else {
            panic!("{bank:?}")
        };
        assert_eq!(net.memory.label, "Net, \"evening\"");
        assert_eq!(net.grid.as_deref(), Some("FN31pr"));
        assert_eq!(net.group, "Nets");
        assert!(beacon.memory.lockout && !repeater.memory.lockout);
        assert_eq!(beacon.memory.config.demod, Demod::Cw { pitch_hz: 700.0 });
        assert_eq!(
            repeater.memory.config.demod,
            Demod::Fm {
                deviation_hz: 5000.0
            }
        );
        assert_eq!(
            wide.memory.config.demod,
            Demod::Fm {
                deviation_hz: 4000.0
            }
        );
        assert_eq!(side.memory.config.dial_hz, 14_250_000.5);
        let text = bank.to_csv();
        assert_eq!(Bank::parse(&text).unwrap(), bank);
        assert_eq!(Bank::parse(&text).unwrap().to_csv(), text);
    }

    #[test]
    fn bad_files_are_refused_with_the_line() {
        let head = "label,frequency_hz,width_hz,mode,deviation_hz,pitch_hz,grid,group,lockout\n";
        let good = "A,7100000,3000,am,,,,,\n";
        for (row, line, reason) in [
            ("B,x,3000,am,,,,,", 3, "invalid frequency_hz x"),
            ("B,,3000,am,,,,,", 3, "missing frequency_hz"),
            ("B,NaN,3000,am,,,,,", 3, "invalid frequency_hz NaN"),
            (
                "B,-1,3000,am,,,,,",
                3,
                "frequency and width must be above 0",
            ),
            ("B,7100000,3000,dv,,,,,", 3, "invalid mode dv"),
            (
                "B,7100000,3000,am,5000,,,,",
                3,
                "deviation_hz is for fm only",
            ),
            ("B,7100000,3000,usb,,600,,,", 3, "pitch_hz is for cw only"),
            (
                "B,7100000,3000,cw,,9000,,,",
                3,
                "pitch must be above 0 and at most 5000 Hz",
            ),
            ("B,7100000,3000,am,,,ZZ99,,", 3, "ZZ99 is not a grid"),
            (
                "B,7100000,3000,am,,,,,maybe",
                3,
                "lockout is yes or no, not maybe",
            ),
            ("B,7100000,3000,am", 3, "expected 9 fields, found 4"),
            (",7100000,3000,am,,,,,", 3, "a memory needs a label"),
            ("A,7100000,3000,am,,,,,", 3, "A is already in the bank"),
            ("\"B,7100000,3000,am,,,,,", 3, "a quote is not closed"),
            (
                "\"B\"x,7100000,3000,am,,,,,",
                3,
                "text after a closing quote",
            ),
            (
                "B\"x,7100000,3000,am,,,,,",
                3,
                "a quote inside an unquoted field",
            ),
        ] {
            let err = Bank::parse(&format!("{head}{good}{row}\n")).unwrap_err();
            assert_eq!((err.line, err.reason.as_str()), (line, reason), "{row}");
        }
        for (text, reason) in [
            ("", "the file is empty"),
            ("label,frequency_hz,mode\n", "missing column width_hz"),
            (
                "label,label,frequency_hz,width_hz,mode\n",
                "column label appears twice",
            ),
            (
                "label,frequency_hz,width_hz,mode,colour\n",
                "unknown column colour",
            ),
        ] {
            assert_eq!(Bank::parse(text).unwrap_err(), bad(1, reason));
        }
        // The same label in another group is another memory.
        let both = format!("{head}{good}A,7200000,3000,am,,,,Other,\n");
        assert_eq!(Bank::parse(&both).unwrap().memories().len(), 2);
    }

    #[test]
    fn find_matches_labels_groups_and_passbands() {
        let bank = Bank::parse(BANK).unwrap();
        let labels = |text: &str| -> Vec<String> {
            bank.find(text).map(|m| m.memory.label.clone()).collect()
        };
        assert_eq!(labels("BEAC"), ["Beacon"]);
        assert_eq!(labels("nets"), ["Net, \"evening\"", "Wide"]);
        assert_eq!(labels("146945000"), ["Repeater", "Wide"]);
        // USB covers only the side above its dial.
        assert_eq!(labels("14252000"), ["Sideband"]);
        assert!(labels("14249000").is_empty());
    }

    #[test]
    fn chirp_lists_import_and_export_with_transmit_off() {
        let chirp = "Location,Name,Frequency,Duplex,Offset,Tone,rToneFreq,cToneFreq,DtcsCode,DtcsPolarity,RxDtcsCode,CrossMode,Mode,TStep,Skip,Power,Comment,URCALL,RPT1CALL,RPT2CALL,DVCODE
1,HILL,146.940000,-,0.600000,Tone,100.0,88.5,023,NN,023,Tone->Tone,FM,5.00,,5.0W,\"Hill, north\",,,,
2,HILL,145.550000,,0.600000,,88.5,88.5,023,NN,023,Tone->Tone,NFM,5.00,S,5.0W,,,,,
3,,14.250000,,0.000000,,88.5,88.5,023,NN,023,Tone->Tone,USB,5.00,P,5.0W,,,,,
4,DIGI,145.670000,,0.000000,,88.5,88.5,023,NN,023,Tone->Tone,DV,5.00,,5.0W,,,,,
";
        let (bank, left_out) = Bank::from_chirp(chirp).unwrap();
        assert_eq!(left_out, ["channel 4: mode DV"]);
        let [a, b, c] = bank.memories() else {
            panic!("{bank:?}")
        };
        assert_eq!(a.memory.config.dial_hz, 146_940_000.0);
        assert_eq!(
            (b.memory.label.as_str(), b.memory.lockout),
            ("HILL (2)", true)
        );
        assert_eq!(b.memory.config.dial_hz, 145_550_000.0);
        assert_eq!(
            (c.memory.label.as_str(), c.memory.lockout),
            ("Channel 3", false)
        );
        let out = bank.to_chirp();
        assert!(
            out.lines().skip(1).all(|l| l.contains(",off,0.000000,")),
            "{out}"
        );
        assert!(
            out.contains("0,HILL,146.940000,off,0.000000,FM,\n"),
            "{out}"
        );
        assert_eq!(Bank::from_chirp(&out).unwrap(), (bank, vec![]));
        let err = Bank::from_chirp("Location,Name,Frequency,Mode\n1,A,here,FM\n").unwrap_err();
        assert_eq!(err, bad(2, "invalid Frequency here"));
        assert!(Bank::from_chirp("Loc,Name,Frequency,Mode\n").is_err());
    }
}
