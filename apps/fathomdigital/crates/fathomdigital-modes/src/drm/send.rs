//! Making the signal of a file.

use fathomdigital_core::{ModeError, SampleRate};
use fathomdigital_dsp::{Complex32, Transforms};

use super::code::{order, Code};
use super::frame::{Description, Form, Sending};
use super::grid::{Cell, Grid, Robustness, RATE};
use super::repair::protect;

/// Where the zero carrier is sent, hertz.
const ZERO_HZ: f64 = 350.0;
/// Loudest sample, of 1.
const PEAK: f32 = 0.8;
/// Peaks above this many times the average are cut off. They are rare, and
/// the whole signal would be weaker for them.
const CREST: f32 = 3.2;

/// What to send, and how.
#[derive(Clone, Debug)]
pub struct DrmSend {
    pub robustness: Robustness,
    pub form: Form,
    /// At most 9 letters are sent.
    pub call: String,
    /// 0 to 4: how many parts of the file are sent to spare. With 1 about an
    /// eighth of them can be missing, with 4 half.
    pub spare: u8,
}

impl DrmSend {
    /// The file as it is sent, with its name.
    fn ready(&self, name: &str, file: &[u8]) -> Result<(String, Vec<u8>), ModeError> {
        if name.is_empty() || file.is_empty() || file.len() > MOST {
            return Err(ModeError::Message("the file is empty or too long".into()));
        }
        if self.spare == 0 {
            return Ok((name.into(), file.into()));
        }
        protect(name, file, self.spare)
            .ok_or_else(|| ModeError::Message("the file's name needs an ending".into()))
    }

    /// Bytes of a packet in each frame.
    fn room(&self) -> usize {
        let cells = Grid::new(self.robustness, self.form.wide).data;
        Code::data(self.form.points, self.form.strong, cells).bits() / 8
    }

    /// Seconds to send a file of this many bytes.
    ///
    /// # Errors
    ///
    /// The name or the file is empty or too long.
    pub fn seconds(&self, name: &str, bytes: usize) -> Result<f64, ModeError> {
        let (name, file) = self.ready(name, &vec![0; bytes.min(MOST + 1)])?;
        let room = self.room();
        let frames = Sending::new(&name, &file, room).packets(room).len();
        let depth = if self.form.long { SPREAD } else { 1 };
        Ok((frames + depth) as f64 * super::grid::FRAME_S)
    }

    /// The audio of a file.
    ///
    /// # Errors
    ///
    /// The name or the file is empty or too long, the callsign is missing, or
    /// the rate is below 8,000 samples a second.
    pub fn audio(&self, name: &str, file: &[u8], rate: SampleRate) -> Result<Vec<f32>, ModeError> {
        let call = self.call.trim();
        if call.is_empty() || !call.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(ModeError::Message("a callsign is needed".into()));
        }
        let (name, file) = self.ready(name, file)?;
        if rate.hz() < 8_000 {
            return Err(ModeError::Message("the rate is too low".into()));
        }
        let grid = Grid::new(self.robustness, self.form.wide);
        let code = Code::data(self.form.points, self.form.strong, grid.data);
        let description = Code::description();
        let order = order(grid.data, 5);
        let depth = if self.form.long { SPREAD } else { 1 };
        let mut letters = call.bytes().take(9).collect::<Vec<u8>>();
        letters.resize(9, 0);
        let room = code.bits() / 8;
        let mut packets = Sending::new(&name, &file, room).packets(room);
        // What the last ones are spread over.
        packets.extend(packets[..depth.min(packets.len())].to_vec());
        let blank = vec![Complex32::new(0.7, 0.7); grid.data];
        let mut past = vec![blank; depth];
        let mut carriers: Vec<Vec<Complex32>> = Vec::new();
        for (n, mut bits) in packets.into_iter().enumerate() {
            bits.resize(code.bits(), false);
            past.insert(0, code.encode(&bits));
            past.truncate(depth);
            let frame = n % 3;
            let told = Description {
                frame,
                form: self.form,
                audio: false,
                letters: [0, 1, 2].map(|i| letters[3 * frame + i]),
            };
            let mut told = description.encode(&told.bits()).into_iter();
            let mut data = order
                .iter()
                .enumerate()
                .map(|(i, from)| past[i % depth][*from]);
            let cells = grid.cells.iter().map(|cell| match cell {
                Cell::Pilot(pilot) => *pilot,
                Cell::Fac => told.next().unwrap_or_default(),
                Cell::Data => data.next().unwrap_or_default(),
            });
            let cells: Vec<Complex32> = cells.collect();
            carriers.extend(cells.chunks(grid.carriers).map(<[Complex32]>::to_vec));
        }
        Ok(self.wave(&grid, &carriers, rate))
    }

    fn wave(&self, grid: &Grid, carriers: &[Vec<Complex32>], rate: SampleRate) -> Vec<f32> {
        let plan = grid.plan;
        // Made at four times the rate here, then taken to the rate asked for.
        const FINE: usize = 4;
        let len = FINE * plan.len;
        let inverse = Transforms::default().plan(len, true);
        let mut all: Vec<f32> = Vec::new();
        for symbol in carriers {
            let mut values = vec![Complex32::default(); len];
            values[plan.first as usize..][..symbol.len()].copy_from_slice(symbol);
            inverse.run(&mut values);
            let guard = values[len - FINE * plan.guard..].iter();
            for value in guard.chain(&values) {
                let turns = (ZERO_HZ * all.len() as f64 / (FINE * RATE) as f64).fract() as f32;
                all.push((value * Complex32::from_polar(1.0, turns * std::f32::consts::TAU)).re);
            }
        }
        let power = all.iter().map(|v| v * v).sum::<f32>() / all.len() as f32;
        let most = CREST * power.sqrt();
        let step = (FINE * RATE) as f64 / f64::from(rate.hz());
        let count = (all.len() as f64 / step) as usize;
        let sample = |at: usize| {
            all.get(at)
                .map_or(0.0, |v| v.clamp(-most, most) / most * PEAK)
        };
        // At 48,000 a second the signal is far below what a line between two
        // samples bends.
        (0..count)
            .map(|n| {
                let at = n as f64 * step;
                let part = at.fract() as f32;
                sample(at as usize) * (1.0 - part) + sample(at as usize + 1) * part
            })
            .collect()
    }
}

const SPREAD: usize = 5;
/// Longest file. It would take most of an hour.
const MOST: usize = 500_000;
