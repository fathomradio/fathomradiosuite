//! What follows an APRS position: motion, altitude, radio range, weather and
//! telemetry. From the "APRS Protocol Reference", version 1.2 draft c
//! (November 2024), chapters 5 to 7, 9, 12 and 13.
//!
//! Values are converted to metric units, and a missing one stays missing.
//! The text that remains is the operator's comment.

use super::aprs::Position;

const KNOTS_TO_MS: f64 = 1852.0 / 3600.0;
const MPH_TO_MS: f64 = 0.447_04;
const FEET_TO_M: f64 = 0.3048;
const MILES_TO_KM: f64 = 1.609_344;
const INCH_TO_MM: f64 = 25.4;

/// What a position said besides where it is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Extra {
    /// Degrees clockwise from true north, 1 to 360.
    pub course_deg: Option<u16>,
    pub speed_knots: Option<f64>,
    pub altitude_m: Option<f64>,
    /// The radio range the station gives, or the one its power, antenna
    /// height and gain come to by the formula of chapter 7.
    pub range_km: Option<f64>,
    pub weather: Option<Weather>,
    pub telemetry: Option<Telemetry>,
}

/// A weather report. `None` is what the station did not measure or say.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Weather {
    /// Where the wind comes from, 1 to 360 degrees.
    pub wind_from_deg: Option<u16>,
    /// Sustained over a minute, metres a second.
    pub wind_ms: Option<f64>,
    /// The strongest in the last five minutes, metres a second.
    pub gust_ms: Option<f64>,
    pub temperature_c: Option<f64>,
    pub rain_hour_mm: Option<f64>,
    pub rain_day_mm: Option<f64>,
    pub rain_since_midnight_mm: Option<f64>,
    pub snow_day_mm: Option<f64>,
    pub humidity_percent: Option<u8>,
    pub pressure_hpa: Option<f64>,
    /// Watts a square metre.
    pub sunlight_wm2: Option<u16>,
    /// The codes of the program and the instrument, as sent.
    pub equipment: String,
}

impl Weather {
    /// Whether anything was measured.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        Self {
            equipment: String::new(),
            ..self.clone()
        } == Self::default()
    }
}

/// Up to five analog values and eight switches.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Telemetry {
    /// The count in the report, as sent.
    pub sequence: String,
    /// The values as sent, before the station's own scale is applied.
    pub analog: Vec<f64>,
    /// B1 to B8, when the report has them.
    pub digital: Option<[bool; 8]>,
    pub comment: String,
}

/// Read what follows `position` out of its comment. `cst` is the course,
/// speed and type of a compressed position.
pub(super) fn read(position: &mut Position, cst: Option<[u8; 3]>) {
    let mut extra = Extra::default();
    let mut text = std::mem::take(&mut position.comment);
    let mut motion = Motion::default();
    match cst {
        Some(cst) => compressed(cst, &mut extra, &mut motion),
        // The same seven bytes describe the shape of an area (`\l`).
        None if position.symbol == ('\\', 'l') => {}
        None => extension(&mut text, &mut extra, &mut motion),
    }
    if position.symbol.1 == '_' {
        // At a weather station the same field is the wind.
        let mut weather = Weather {
            wind_from_deg: motion.deg,
            wind_ms: motion.knots.map(|kn| kn * KNOTS_TO_MS),
            ..Weather::default()
        };
        let rest = elements(&text, &mut weather, false).to_string();
        if !weather.is_empty() {
            text = split_equipment(&rest, &mut weather);
            extra.weather = Some(weather);
        }
    } else {
        extra.course_deg = motion.deg;
        // 000/000 says that neither is known.
        extra.speed_knots = motion.knots.filter(|kn| *kn > 0.0 || motion.deg.is_some());
    }
    comment(&mut text, position, &mut extra);
    position.comment = text;
    position.extra = extra;
}

/// Altitude, telemetry and added precision, which may stand in any comment.
pub(super) fn comment(text: &mut String, position: &mut Position, extra: &mut Extra) {
    if let Some((at, len, metres)) = altitude(text) {
        text.replace_range(at..at + len, "");
        extra.altitude_m = Some(metres);
    }
    if let Some((at, len, telemetry)) = packed_telemetry(text) {
        text.replace_range(at..at + len, "");
        extra.telemetry = Some(telemetry);
    }
    precision(text, position);
    *text = text.trim().to_string();
}

/// A direction and a speed: the course, or the wind.
#[derive(Default)]
struct Motion {
    deg: Option<u16>,
    knots: Option<f64>,
}

/// The seven-byte extension of an uncompressed position (chapter 7).
fn extension(text: &mut String, extra: &mut Extra, motion: &mut Motion) {
    let Some(field) = text.get(..7) else { return };
    let b = field.as_bytes();
    let blank = |s: &str| s == "..." || s == "   ";
    if b[3] == b'/' {
        let (deg, knots) = (&field[..3], &field[4..]);
        if blank(deg) && blank(knots) {
        } else if let (Some(deg), Some(knots)) = (number(deg), number(knots)) {
            if deg > 360 {
                return;
            }
            motion.deg = (deg > 0).then_some(deg as u16);
            motion.knots = Some(f64::from(knots));
        } else {
            return;
        }
        text.drain(..7);
    } else if let Some(phg) = field.strip_prefix("PHG") {
        let Some(range) = antenna_range(phg.as_bytes()) else {
            return;
        };
        extra.range_km = Some(range);
        text.drain(..7);
        // Version 1.2 adds how often it is sent: one character and a slash.
        let rest = text.as_bytes();
        if rest.first().is_some_and(u8::is_ascii_alphanumeric) && rest.get(1) == Some(&b'/') {
            text.drain(..2);
        }
    } else if let Some(miles) = field.strip_prefix("RNG").and_then(number) {
        extra.range_km = Some(f64::from(miles) * MILES_TO_KM);
        text.drain(..7);
    }
}

/// The range that power, height and gain come to, in kilometres.
fn antenna_range(phgd: &[u8]) -> Option<f64> {
    let digit = |c: u8| c.is_ascii_digit().then(|| f64::from(c - b'0'));
    let (p, g) = (digit(phgd[0])?, digit(phgd[2])?);
    digit(phgd[3])?;
    // The height code goes on past 9, for balloons.
    let h = phgd[1]
        .checked_sub(b'0')
        .filter(|h| *h <= 20)
        .map(f64::from)?;
    let (power, haat, gain) = (p * p, 10.0 * h.exp2(), 10f64.powf(g / 10.0));
    let miles = (2.0 * haat * ((power / 10.0) * (gain / 2.0)).sqrt()).sqrt();
    Some(miles * MILES_TO_KM)
}

/// Course and speed, range or altitude of a compressed position (chapter 9).
fn compressed([c, s, t]: [u8; 3], extra: &mut Extra, motion: &mut Motion) {
    let digit = |b: u8| (33..=123).contains(&b).then(|| f64::from(b - 33));
    if c == b' ' {
        return;
    }
    let (Some(cv), Some(sv)) = (digit(c), digit(s)) else {
        return;
    };
    let from_gga = t.checked_sub(33).is_some_and(|t| t & 0b1_1000 == 0b1_0000);
    if from_gga {
        extra.altitude_m = Some(1.002f64.powf(cv * 91.0 + sv) * FEET_TO_M);
    } else if c == b'{' {
        extra.range_km = Some(2.0 * 1.08f64.powf(sv) * MILES_TO_KM);
    } else {
        // Zero is north here, which is written 360 elsewhere.
        let deg = cv as u16 * 4;
        motion.deg = Some(if deg == 0 { 360 } else { deg });
        motion.knots = Some(1.08f64.powf(sv) - 1.0);
    }
}

/// Read weather elements from the start of `text` and return what is left.
/// In a report without a position the first `s` is the wind; elsewhere every
/// `s` is snow.
fn elements<'a>(text: &'a str, weather: &mut Weather, with_wind: bool) -> &'a str {
    let mut rest = text;
    let mut wind_due = with_wind;
    loop {
        let Some(letter) = rest.bytes().next() else {
            return rest;
        };
        let width = match letter {
            b'c' | b's' | b'g' | b't' | b'r' | b'p' | b'P' | b'L' | b'l' => 3,
            b'h' => 2,
            b'b' => 5,
            // A raw count of the rain gauge has no fixed length and no unit.
            b'#' => {
                let digits = rest[1..].bytes().take_while(u8::is_ascii_digit).count();
                if digits == 0 {
                    return rest;
                }
                rest = &rest[1 + digits..];
                continue;
            }
            _ => return rest,
        };
        let Some(field) = rest.get(1..=width) else {
            return rest;
        };
        let unknown = field.bytes().all(|b| b == b'.' || b == b' ');
        let value = if unknown { None } else { decimal(field) };
        if !unknown && value.is_none() {
            return rest;
        }
        rest = &rest[1 + width..];
        let hundredths = value.map(|v| v / 100.0 * INCH_TO_MM);
        match letter {
            b'c' => {
                weather.wind_from_deg = value.map(|v| v as u16).filter(|v| (1..=360).contains(v))
            }
            b's' if wind_due => {
                weather.wind_ms = value.map(|v| v * MPH_TO_MS);
                wind_due = false;
            }
            b's' => weather.snow_day_mm = value.map(|v| v * INCH_TO_MM),
            b'g' => weather.gust_ms = value.map(|v| v * MPH_TO_MS),
            b't' => weather.temperature_c = value.map(|v| (v - 32.0) / 1.8),
            b'r' => weather.rain_hour_mm = hundredths,
            b'p' => weather.rain_day_mm = hundredths,
            b'P' => weather.rain_since_midnight_mm = hundredths,
            b'h' => {
                weather.humidity_percent = value.map(|v| if v == 0.0 { 100 } else { v as u8 });
            }
            b'b' => weather.pressure_hpa = value.map(|v| v / 10.0),
            b'L' => weather.sunlight_wm2 = value.map(|v| v as u16),
            _ => weather.sunlight_wm2 = value.map(|v| v as u16 + 1000),
        }
    }
}

/// Take the program and instrument codes, two to five characters without a
/// space, and return any other text.
fn split_equipment(rest: &str, weather: &mut Weather) -> String {
    let rest = rest.trim();
    if (1..=5).contains(&rest.len()) && !rest.contains(' ') {
        weather.equipment = rest.into();
        return String::new();
    }
    rest.into()
}

/// A weather report without a position (`_`): the time, then the elements.
pub(super) fn positionless(text: &str) -> Option<(String, Weather)> {
    let (time, rest) = text.split_at_checked(8)?;
    if !time.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut weather = Weather::default();
    let rest = elements(rest, &mut weather, true).to_string();
    split_equipment(&rest, &mut weather);
    (!weather.is_empty()).then(|| (time.into(), weather))
}

/// A telemetry report (`T`), chapter 13: `#005,199,000,255,073,123,01101001`.
pub(super) fn telemetry(text: &str) -> Option<Telemetry> {
    let text = text.strip_prefix('#')?;
    let (sequence, rest) = match text.strip_prefix("MIC") {
        // The comma after MIC may be missing.
        Some(rest) => ("MIC", rest.strip_prefix(',').unwrap_or(rest)),
        None => text.split_once(',')?,
    };
    if sequence.is_empty() || sequence.len() > 5 {
        return None;
    }
    let mut out = Telemetry {
        sequence: sequence.into(),
        ..Telemetry::default()
    };
    let mut fields = rest.splitn(6, ',');
    for field in fields.by_ref().take(5) {
        out.analog.push(decimal(field.trim())?);
    }
    if let Some(last) = fields.next() {
        let bits = last
            .get(..8)
            .filter(|b| b.bytes().all(|b| matches!(b, b'0' | b'1')));
        if let Some(bits) = bits {
            let mut digital = [false; 8];
            for (on, bit) in digital.iter_mut().zip(bits.bytes()) {
                *on = bit == b'1';
            }
            out.digital = Some(digital);
            out.comment = last[8..].trim().into();
        }
    }
    Some(out)
}

/// Telemetry in base 91 between two bars: where it is and what it says.
fn packed_telemetry(text: &str) -> Option<(usize, usize, Telemetry)> {
    let at = text.find('|')?;
    let len = text[at + 1..].find('|')?;
    let inside = &text.as_bytes()[at + 1..at + 1 + len];
    if !(4..=14).contains(&len) || len % 2 != 0 {
        return None;
    }
    let mut values = inside
        .chunks(2)
        .map(|pair| {
            let digit = |b: u8| (33..=123).contains(&b).then(|| u16::from(b - 33));
            Some(digit(pair[0])? * 91 + digit(pair[1])?)
        })
        .collect::<Option<Vec<u16>>>()?;
    let sequence = values.remove(0).to_string();
    // The switches come last, only after all five values. B1 is the lowest bit.
    let digital = (values.len() == 6).then(|| {
        let bits = values.pop().unwrap_or_default();
        std::array::from_fn(|i| bits >> i & 1 == 1)
    });
    let telemetry = Telemetry {
        sequence,
        analog: values.into_iter().map(f64::from).collect(),
        digital,
        comment: String::new(),
    };
    Some((at, len + 2, telemetry))
}

/// `/A=001234` or `/A=-00012` in feet: where it is, its length and metres.
fn altitude(text: &str) -> Option<(usize, usize, f64)> {
    let at = text.find("/A=")?;
    let field = text.get(at + 3..at + 9)?;
    let digits = field.strip_prefix('-').unwrap_or(field);
    let feet: f64 = digits
        .bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| field.parse().ok())??;
    Some((at, 9, feet * FEET_TO_M))
}

/// The altitude of a Mic-E report: three characters of base 91 and a brace,
/// first or right after the type byte, in metres from 10 km below the sea.
pub(super) fn mic_e_altitude(text: &mut String) -> Option<f64> {
    let b = text.as_bytes();
    let at = [0, 1].into_iter().find(|at| b.get(at + 3) == Some(&b'}'))?;
    let value = b[at..at + 3].iter().try_fold(0u32, |sum, &b| {
        (33..=123)
            .contains(&b)
            .then(|| sum * 91 + u32::from(b - 33))
    })?;
    text.replace_range(at..at + 4, "");
    Some(f64::from(value) - 10_000.0)
}

/// `!DAO!`: digits that make the position more precise. Only WGS 84 is
/// added; another datum would shift the position by an unknown amount.
fn precision(text: &mut String, position: &mut Position) {
    let b = text.as_bytes();
    let Some(at) = b
        .windows(5)
        .position(|w| w[0] == b'!' && w[4] == b'!' && w[1].is_ascii_alphanumeric())
    else {
        return;
    };
    let (datum, lat, lon) = (b[at + 1], b[at + 2], b[at + 3]);
    // Thousandths of a minute as a digit, or a base-91 part of a hundredth.
    let digit = |b: u8| b.is_ascii_digit().then(|| f64::from(b - b'0') / 1000.0);
    let fine = |b: u8| {
        (33..=123)
            .contains(&b)
            .then(|| f64::from(b - 33) * 1.1 / 10_000.0)
    };
    let (added, precision_m) = match datum {
        b'W' => (digit(lat).zip(digit(lon)), 0.926),
        b'w' => (fine(lat).zip(fine(lon)), 0.1),
        _ => (None, 0.0),
    };
    let blank = lat == b' ' && lon == b' ';
    if added.is_none() && !blank {
        return;
    }
    text.replace_range(at..at + 5, "");
    if let Some((lat, lon)) = added.filter(|_| position.ambiguity == 0 && !position.compressed) {
        position.lat += (lat / 60.0).copysign(position.lat);
        position.lon += (lon / 60.0).copysign(position.lon);
        position.precision_m = precision_m;
    }
}

/// All digits.
fn number(text: &str) -> Option<u32> {
    text.bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| text.parse().ok())?
}

/// Digits with an optional minus and point. Nothing else `f64` would take.
fn decimal(text: &str) -> Option<f64> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    (digits.bytes().any(|b| b.is_ascii_digit())
        && digits.bytes().all(|b| b.is_ascii_digit() || b == b'.'))
    .then(|| text.parse().ok())?
}

/// What a station's telemetry values are called and how they are scaled,
/// learned from the messages it sends to its own call (chapter 13).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TelemetryNames {
    names: Vec<String>,
    units: Vec<String>,
    /// `a`, `b` and `c` of `a v² + b v + c` for each value.
    scale: Vec<[f64; 3]>,
    /// The state of each switch that its label stands for.
    sense: Option<[bool; 8]>,
    pub project: String,
}

/// One value with its name.
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    pub name: String,
    pub value: f64,
    pub unit: String,
}

/// One switch with its name, and whether it is in the state its label says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Switch {
    pub name: String,
    pub label: String,
    pub on: bool,
}

impl TelemetryNames {
    /// Take in the text of a message. `false` when it defines nothing.
    pub fn learn(&mut self, text: &str) -> bool {
        let list = |s: &str| s.split(',').take(13).map(|f| f.trim().into()).collect();
        if let Some(rest) = text.strip_prefix("PARM.") {
            self.names = list(rest);
        } else if let Some(rest) = text.strip_prefix("UNIT.") {
            self.units = list(rest);
        } else if let Some(rest) = text.strip_prefix("EQNS.") {
            let Some(values) = rest
                .split(',')
                .take(15)
                .map(|f| decimal_or_sign(f.trim()))
                .collect::<Option<Vec<f64>>>()
            else {
                return false;
            };
            self.scale = values.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect();
        } else if let Some(rest) = text.strip_prefix("BITS.") {
            let Some(bits) = rest
                .get(..8)
                .filter(|b| b.bytes().all(|b| matches!(b, b'0' | b'1')))
            else {
                return false;
            };
            let bits = bits.as_bytes();
            self.sense = Some(std::array::from_fn(|i| bits[i] == b'1'));
            self.project = rest[8..].trim_start_matches(',').trim().into();
        } else {
            return false;
        }
        true
    }

    /// The values with their names and scale. A value nobody named is `A1`.
    #[must_use]
    pub fn readings(&self, telemetry: &Telemetry) -> Vec<Reading> {
        telemetry
            .analog
            .iter()
            .enumerate()
            .map(|(i, &v)| {
                let [a, b, c] = self.scale.get(i).copied().unwrap_or([0.0, 1.0, 0.0]);
                Reading {
                    name: named(&self.names, i, 'A', i),
                    value: a * v * v + b * v + c,
                    unit: self.units.get(i).cloned().unwrap_or_default(),
                }
            })
            .collect()
    }

    /// The switches that have a name, or all eight when none has.
    #[must_use]
    pub fn switches(&self, telemetry: &Telemetry) -> Vec<Switch> {
        let Some(bits) = telemetry.digital else {
            return Vec::new();
        };
        let sense = self.sense.unwrap_or([true; 8]);
        (0..8)
            .filter(|i| {
                self.names.len() <= 5 || self.names.get(5 + i).is_some_and(|n| !n.is_empty())
            })
            .map(|i| Switch {
                name: named(&self.names, 5 + i, 'B', i),
                label: self.units.get(5 + i).cloned().unwrap_or_default(),
                on: bits[i] == sense[i],
            })
            .collect()
    }
}

fn named(names: &[String], at: usize, kind: char, i: usize) -> String {
    names
        .get(at)
        .filter(|n| !n.is_empty())
        .cloned()
        .unwrap_or_else(|| format!("{kind}{}", i + 1))
}

/// Coefficients may be left empty, which is zero.
fn decimal_or_sign(text: &str) -> Option<f64> {
    if text.is_empty() {
        return Some(0.0);
    }
    decimal(text.strip_prefix('+').unwrap_or(text))
}
