//! Finding the signal, following it, and reading its frames.

use std::collections::VecDeque;
use std::f32::consts::TAU;

use fathomdigital_core::{ModeError, SampleRate};
use fathomdigital_dsp::{Complex32, Transform, Transforms};

use super::code::Code;
use super::frame::{Description, File, Files, Form};
use super::grid::{Cell, Grid, Plan, Robustness, RATE};

/// Samples of a frame.
const FRAME: usize = RATE * 2 / 5;
/// What is looked at to find a signal, and how far the next look is.
const LOOK: usize = 2 * FRAME + 400;
/// How alike the guards and the symbol ends must be, and the pilots.
const ALIKE: f32 = 0.2;
const PILOTS: f32 = 0.35;
/// Where the zero carrier can be, hertz. It should be at 350.
const ZERO_HZ: std::ops::RangeInclusive<f64> = 100.0..=700.0;
/// Frames without a description until the signal counts as gone.
const PATIENCE: usize = 8;
/// Samples between the delays at which echoes are looked for.
const DELAY: usize = 2;
/// Frames over which data is spread.
const SPREAD: usize = 5;

/// What is heard.
#[derive(Clone, Debug, PartialEq)]
pub enum DrmEvent {
    /// A frame of a signal. This comes 2.5 times a second.
    Signal(Signal),
    /// A file has more parts, or is whole.
    File(File),
    /// The signal is gone.
    Lost,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Signal {
    pub robustness: Robustness,
    pub form: Form,
    /// Empty until all of it came.
    pub call: String,
    /// Where its zero carrier is, hertz.
    pub zero_hz: f64,
    /// Signal to noise in its own width.
    pub snr_db: f32,
    /// The packet in the frame was whole.
    pub good: bool,
    /// Speech or text, which is not read here.
    pub audio: bool,
}

/// Takes audio of any rate to one sided samples at [`RATE`].
struct Front {
    rate: u32,
    /// One row for each place between two samples.
    rows: Vec<Vec<Complex32>>,
    /// Input samples for each output sample.
    step: f64,
    held: VecDeque<f32>,
    /// Where the next output is, from the start of what is held.
    at: f64,
}

impl Front {
    fn new(rate: u32) -> Self {
        const ROWS: usize = 160;
        /// Half the length, seconds.
        const HALF_S: f64 = 0.009;
        let (rate_f, half) = (f64::from(rate), (HALF_S * f64::from(rate)).ceil());
        let cut = 1_650.0_f64.min(0.45 * f64::from(rate)) * 2.0 / rate_f;
        let rows = (0..ROWS).map(|row| {
            let taps = (0..2 * half as usize).map(|n| {
                let t = n as f64 - half + 1.0 - row as f64 / ROWS as f64;
                let x = std::f64::consts::PI * cut * t;
                let sinc = if x.abs() < 1e-9 { 1.0 } else { x.sin() / x };
                let window = 0.5 + 0.5 * (std::f64::consts::PI * (t / half).clamp(-1.0, 1.0)).cos();
                let turn = 2.0 * std::f64::consts::PI * 1_650.0 * t / rate_f;
                // The middle moves with the output, not with the input.
                Complex32::from_polar((cut * sinc * window * 2.0) as f32, -turn as f32)
            });
            taps.collect()
        });
        Self {
            rate,
            rows: rows.collect(),
            step: rate_f / RATE as f64,
            held: VecDeque::new(),
            at: 0.0,
        }
    }

    fn push(&mut self, samples: &[f32], out: &mut Vec<Complex32>) {
        self.held
            .extend(samples.iter().map(|v| if v.is_finite() { *v } else { 0.0 }));
        let held = self.held.make_contiguous();
        let length = self.rows[0].len();
        loop {
            let at = self.at + 1e-9;
            let (whole, part) = (at.floor() as usize, at.fract());
            if whole + length > held.len() {
                break;
            }
            let row = &self.rows[(part * self.rows.len() as f64) as usize];
            let sum: Complex32 = held[whole..whole + length]
                .iter()
                .zip(row)
                .map(|(v, tap)| tap * *v)
                .sum();
            out.push(sum);
            self.at += self.step;
        }
        let gone = (self.at as usize).min(self.held.len());
        self.held.drain(..gone);
        self.at -= gone as f64;
    }
}

/// How to get from the channel at some carriers to that at all of them.
struct Filler {
    /// The carriers with pilots, and the symbols that have one, for each.
    known: Vec<(usize, Vec<i32>)>,
    /// A row for each carrier.
    weights: Vec<Vec<f32>>,
}

impl Filler {
    fn new(grid: &Grid) -> Self {
        let plan = grid.plan;
        let symbols = plan.symbols as i32;
        let margin = plan.every;
        let mut known: Vec<(usize, Vec<i32>)> = Vec::new();
        for k in 0..grid.carriers {
            let pilot = |s: i32| {
                let at = s.rem_euclid(symbols) as usize;
                matches!(grid.symbol(at)[k], Cell::Pilot(_))
            };
            let all: Vec<i32> = (-margin..symbols + margin).filter(|s| pilot(*s)).collect();
            // One pilot a frame is too few to go by.
            if all.len() * plan.every as usize >= (symbols + 2 * margin) as usize {
                known.push((k, all));
            }
        }
        // Echoes a little longer than the guard, and noise 20 dB below.
        let alike = |a: usize, b: usize| {
            let x = std::f64::consts::PI * (a as f64 - b as f64) * 1.3 * plan.guard as f64
                / plan.len as f64;
            if x == 0.0 {
                1.0
            } else {
                x.sin() / x
            }
        };
        let n = known.len();
        let mut rows: Vec<Vec<f64>> = (0..n)
            .map(|i| {
                let left =
                    (0..n).map(|j| alike(known[i].0, known[j].0) + if i == j { 0.01 } else { 0.0 });
                let right = (0..grid.carriers).map(|k| alike(known[i].0, k));
                left.chain(right).collect()
            })
            .collect();
        for i in 0..n {
            let scale = 1.0 / rows[i][i];
            rows[i].iter_mut().for_each(|v| *v *= scale);
            let pivot = rows[i].clone();
            for (j, row) in rows.iter_mut().enumerate() {
                let factor = row[i];
                if j != i && factor != 0.0 {
                    row.iter_mut()
                        .zip(&pivot)
                        .for_each(|(v, p)| *v -= factor * p);
                }
            }
        }
        let weights = (0..grid.carriers)
            .map(|k| rows.iter().map(|row| row[n + k] as f32).collect())
            .collect();
        Self { known, weights }
    }
}

struct Layout {
    robustness: Robustness,
    wide: bool,
    grid: Grid,
    filler: Filler,
}

struct Follow {
    layout: usize,
    /// Where the next frame starts, from the start of the audio held.
    at: f64,
    zero_hz: f64,
    /// Frames since the last description.
    missed: usize,
    described: Option<Description>,
    letters: [Option<[u8; 3]>; 3],
    /// Cells of the last frames, newest at the end.
    past: VecDeque<Vec<(Complex32, f32)>>,
    code: Option<(Form, Code, Vec<usize>)>,
    snr_db: f32,
}

/// Reads signals of every kind by itself.
pub struct DrmReceiver {
    front: Option<Front>,
    audio: Vec<Complex32>,
    layouts: Vec<Layout>,
    transforms: [Transform; 3],
    description: Code,
    follow: Option<Follow>,
    files: Files,
}

impl Default for DrmReceiver {
    fn default() -> Self {
        Self::new()
    }
}

impl DrmReceiver {
    #[must_use]
    pub fn new() -> Self {
        let mut transforms = Transforms::default();
        let layouts = Robustness::ALL
            .into_iter()
            .flat_map(|robustness| [false, true].map(|wide| (robustness, wide)))
            .map(|(robustness, wide)| {
                let grid = Grid::new(robustness, wide);
                Layout {
                    robustness,
                    wide,
                    filler: Filler::new(&grid),
                    grid,
                }
            });
        Self {
            front: None,
            audio: Vec::new(),
            layouts: layouts.collect(),
            transforms: Robustness::ALL.map(|r| transforms.plan(r.plan().len, false)),
            description: Code::description(),
            follow: None,
            files: Files::default(),
        }
    }

    /// Audio was lost. Parts of files stay.
    pub fn reset(&mut self) {
        self.front = None;
        self.audio.clear();
        self.follow = None;
    }

    /// # Errors
    ///
    /// The audio is below 8,000 samples a second.
    pub fn push(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        out: &mut Vec<DrmEvent>,
    ) -> Result<(), ModeError> {
        if rate.hz() < 8_000 {
            return Err(ModeError::Message(
                "digital pictures need at least 8000 samples a second".into(),
            ));
        }
        if self.front.as_ref().is_none_or(|f| f.rate != rate.hz()) {
            self.reset();
            self.front = Some(Front::new(rate.hz()));
        }
        // In small pieces, so that much at once needs no more memory.
        for piece in samples.chunks(rate.hz() as usize) {
            if let Some(front) = &mut self.front {
                front.push(piece, &mut self.audio);
            }
            while self.step(out) {}
        }
        Ok(())
    }

    /// One look or one frame. False when there is not enough audio.
    fn step(&mut self, out: &mut Vec<DrmEvent>) -> bool {
        let Some(follow) = &self.follow else {
            if self.audio.len() < LOOK {
                return false;
            }
            match self.find() {
                Some(follow) => self.follow = Some(follow),
                None => drop(self.audio.drain(..FRAME / 2)),
            }
            return true;
        };
        let plan = self.layouts[follow.layout].grid.plan;
        let margin = (plan.every as usize + 1) * (plan.len + plan.guard);
        if self.audio.len() < follow.at as usize + FRAME + margin {
            return false;
        }
        self.frame(out);
        true
    }

    /// Look for a signal at the start of the audio.
    fn find(&self) -> Option<Follow> {
        let audio = &self.audio[..LOOK];
        let mut best = (ALIKE, Robustness::A, 0, Complex32::default());
        for robustness in Robustness::ALL {
            let plan = robustness.plan();
            let size = plan.len + plan.guard;
            let mut sums = vec![(Complex32::default(), 0.0); size];
            for (n, (a, b)) in audio.iter().zip(&audio[plan.len..]).enumerate() {
                let (sum, power) = &mut sums[n % size];
                *sum += a.conj() * b;
                *power += 0.5 * (a.norm_sqr() + b.norm_sqr());
            }
            for at in 0..size {
                let part = (0..plan.guard).map(|n| sums[(at + n) % size]);
                let (sum, power) = part.fold((Complex32::default(), 1e-12), |(s, p), (a, b)| {
                    (s + a, p + b)
                });
                let alike = sum.norm() / power;
                if alike > best.0 {
                    best = (alike, robustness, at, sum);
                }
            }
        }
        let (alike, robustness, at, sum) = best;
        if alike <= ALIKE {
            return None;
        }
        let plan = robustness.plan();
        let size = plan.len + plan.guard;
        let space = RATE as f64 / plan.len as f64;
        let part = f64::from(sum.arg() / TAU) * space;
        let which = Robustness::ALL.iter().position(|r| *r == robustness)?;
        // The narrow pilots are in both widths.
        let grid = &self.layouts[2 * which].grid;
        let count = (LOOK - at) / size;
        let symbols: Vec<Vec<Complex32>> = (0..count)
            .map(|s| self.bins(which, plan, at + s * size, part, 0.0))
            .collect();
        // Pilots next to each other in time, in frequency and in both. Echoes
        // turn the ones in frequency, and fading those in time.
        let pairs = [(0, plan.step * plan.every), (plan.every, 0), (1, plan.step)]
            .map(|(later, higher)| (later as usize, higher as usize));
        let mut found = (PILOTS, 0, 0.0);
        let lowest = ((*ZERO_HZ.start() - part) / space).ceil() as i32;
        let highest = ((*ZERO_HZ.end() - part) / space).floor() as i32;
        for shift in lowest..=highest {
            for first in 0..plan.symbols {
                let channel = |s: usize, k: usize| {
                    let cell = grid.symbol((first + s) % plan.symbols).get(k);
                    match (symbols.get(s), cell) {
                        (Some(bins), Some(Cell::Pilot(pilot))) => {
                            let at = (k as i32 + plan.first + shift) as usize;
                            Some(bins[at] * pilot.conj())
                        }
                        _ => None,
                    }
                };
                let mut alike = 0.0;
                for (later, higher) in pairs {
                    let (mut sum, mut power) = (Complex32::default(), 1e-12);
                    for (s, k) in (0..count).flat_map(|s| (0..grid.carriers).map(move |k| (s, k))) {
                        if let Some(a) = channel(s, k) {
                            if let Some(b) = channel(s + later, k + higher) {
                                sum += a.conj() * b;
                                power += 0.5 * (a.norm_sqr() + b.norm_sqr());
                            }
                        }
                    }
                    alike += sum.norm() / power / pairs.len() as f32;
                }
                if alike > found.0 {
                    found = (alike, first, part + f64::from(shift) * space);
                }
            }
        }
        let (alike, first, zero_hz) = found;
        if alike <= PILOTS {
            return None;
        }
        let skip = if first == 0 { 0 } else { plan.symbols - first };
        Some(Follow {
            layout: 2 * which,
            at: (at + skip * size) as f64,
            zero_hz,
            missed: PATIENCE - 3,
            described: None,
            letters: [None; 3],
            past: VecDeque::new(),
            code: None,
            snr_db: 0.0,
        })
    }

    /// The carriers of the symbol whose guard starts at `at`, from the zero
    /// carrier up. `turn` is the phase there, in turns.
    fn bins(
        &self,
        which: usize,
        plan: &Plan,
        at: usize,
        zero_hz: f64,
        turn: f64,
    ) -> Vec<Complex32> {
        let start = at + plan.guard / 2;
        let step = zero_hz / RATE as f64;
        let from = turn + step * (plan.guard / 2) as f64;
        let mut values: Vec<Complex32> = (0..plan.len)
            .map(|n| {
                let turns = (from + step * n as f64).fract() as f32;
                let heard = self.audio.get(start + n).copied().unwrap_or_default();
                heard * Complex32::from_polar(1.0, -TAU * turns)
            })
            .collect();
        self.transforms[which].run(&mut values);
        let late = (plan.guard - plan.guard / 2) as f32 / plan.len as f32;
        for (k, value) in values.iter_mut().enumerate() {
            *value *= Complex32::from_polar(1.0, TAU * (k as f32 * late).fract());
        }
        values
    }

    /// Cells of the frame at `start` with the channel taken out, each with its
    /// weight, and how far the frequency and the time are off, in hertz and
    /// samples.
    fn cells(
        &self,
        layout: &Layout,
        which: usize,
        start: usize,
        zero_hz: f64,
    ) -> (Vec<(Complex32, f32)>, f64, f64) {
        let grid = &layout.grid;
        let plan = grid.plan;
        let size = plan.len + plan.guard;
        let margin = plan.every;
        let symbols = plan.symbols as i32;
        let heard: Vec<Vec<Complex32>> = (-margin..symbols + margin)
            .map(|s| {
                let at = start as i64 + i64::from(s) * size as i64;
                if at < 0 {
                    return vec![Complex32::default(); plan.len];
                }
                let turn = zero_hz * f64::from(s) * size as f64 / RATE as f64;
                self.bins(which, plan, at as usize, zero_hz, turn)
            })
            .collect();
        let first = plan.first as usize;
        let value = |s: i32, k: usize| heard[(s + margin) as usize][first + k];
        let pilot = |s: i32, k: usize| match grid.symbol(s.rem_euclid(symbols) as usize)[k] {
            Cell::Pilot(pilot) => value(s, k) * pilot.conj() / pilot.norm_sqr(),
            _ => Complex32::default(),
        };
        // The pilots that are in every symbol tell the frequency.
        let mut slip = Complex32::default();
        for (k, at) in &layout.filler.known {
            if at.len() == (symbols + 2 * margin) as usize {
                for s in 0..symbols - 1 {
                    slip += pilot(s, *k).conj() * pilot(s + 1, *k);
                }
            }
        }
        let off_hz = f64::from(slip.arg() / TAU) * RATE as f64 / size as f64;
        let mut delays = vec![0.0; 2 * plan.guard / DELAY];
        let mut out = Vec::with_capacity(grid.cells.len());
        for s in 0..symbols {
            let known: Vec<Complex32> = layout
                .filler
                .known
                .iter()
                .map(|(k, all)| {
                    let next = all.partition_point(|at| *at < s);
                    let (Some(after), before) = (all.get(next), all.get(next.wrapping_sub(1)))
                    else {
                        return pilot(all[next - 1], *k);
                    };
                    match before {
                        Some(before) if *after != s => {
                            let part = (s - before) as f32 / (after - before) as f32;
                            pilot(*before, *k) * (1.0 - part) + pilot(*after, *k) * part
                        }
                        _ => pilot(*after, *k),
                    }
                })
                .collect();
            let channel: Vec<Complex32> = layout
                .filler
                .weights
                .iter()
                .map(|row| row.iter().zip(&known).map(|(w, h)| h * *w).sum())
                .collect();
            if s % 4 == 0 {
                add_delays(&channel, plan, &mut delays);
            }
            for (k, h) in channel.iter().enumerate() {
                let power = h.norm_sqr();
                let cell = value(s, k) * h.conj() / power.max(1e-20);
                out.push((cell, power));
            }
        }
        let late = middle(&delays) - plan.guard as f64;
        (out, off_hz, late)
    }

    fn frame(&mut self, out: &mut Vec<DrmEvent>) {
        let Some(mut follow) = self.follow.take() else {
            return;
        };
        let which = follow.layout / 2;
        let start = follow.at.round() as usize;
        let mut best = None;
        // The width is in the description, and changes only what the
        // strongest pilots are.
        for wide in [follow.layout % 2, 1 - follow.layout % 2] {
            let layout = &self.layouts[2 * which + wide];
            let (cells, off_hz, late) = self.cells(layout, which, start, follow.zero_hz);
            let described = cells.iter().zip(&layout.grid.cells);
            let described: Vec<(Complex32, f32)> = described
                .filter(|(_, kind)| **kind == Cell::Fac)
                .map(|(cell, _)| *cell)
                .collect();
            let bits = self.description.decode(&described);
            let read = Description::read(&bits).filter(|d| d.form.wide == layout.wide);
            if read.is_some() || best.is_none() {
                let (mut power, mut noise) = (0.0, 1e-12);
                for ((cell, weight), sent) in described.iter().zip(self.description.encode(&bits)) {
                    power += weight;
                    noise += weight * (cell - sent).norm_sqr();
                }
                let snr_db = 10.0 * (power / noise).log10();
                let found = read.is_some();
                best = Some((2 * which + wide, cells, off_hz, late, read, snr_db));
                if found {
                    break;
                }
            }
        }
        let Some((index, cells, off_hz, late, read, snr_db)) = best else {
            return;
        };
        let length = self.layouts[index].grid.plan.len as f64;
        if read.is_some() {
            follow.layout = index;
            follow.missed = 0;
            follow.snr_db = snr_db;
        } else {
            follow.missed += 1;
        }
        if follow.missed > PATIENCE {
            let known = follow.described.is_some();
            self.audio
                .drain(..(start + FRAME / 2).min(self.audio.len()));
            if known {
                out.push(DrmEvent::Lost);
            }
            return;
        }
        // The first frames may be far off, later ones only a little.
        let pace = if follow.described.is_some() { 0.3 } else { 0.7 };
        follow.zero_hz += pace * off_hz;
        if late.abs() < length / 4.0 {
            follow.at += pace * late;
        }
        if let Some(read) = read {
            if follow.described.is_some_and(|d| d.form != read.form) {
                follow.past.clear();
                follow.letters = [None; 3];
            }
            follow.letters[read.frame] = Some(read.letters);
            follow.described = Some(read);
        }
        let layout = &self.layouts[follow.layout];
        let data = cells.iter().zip(&layout.grid.cells);
        let data = data.filter(|(_, kind)| **kind == Cell::Data);
        follow.past.push_back(data.map(|(cell, _)| *cell).collect());
        if follow.past.len() > SPREAD {
            follow.past.pop_front();
        }
        if let Some(described) = follow.described {
            let bits = if described.audio {
                None
            } else {
                read_data(&mut follow, described.form, layout.grid.data)
            };
            let packet = bits.and_then(|bits| self.files.packet(&bits));
            let call = follow.letters.iter().flatten().flatten();
            let whole = follow.letters.iter().all(Option::is_some);
            let call: String = call
                .take_while(|c| **c > 0)
                .filter(|c| whole && c.is_ascii_graphic())
                .map(|c| char::from(*c))
                .collect();
            out.push(DrmEvent::Signal(Signal {
                robustness: layout.robustness,
                form: described.form,
                call,
                zero_hz: follow.zero_hz,
                snr_db: follow.snr_db,
                good: packet.is_some(),
                audio: described.audio,
            }));
            out.extend(packet.flatten().map(DrmEvent::File));
        }
        // Keep what the next frame looks back at.
        follow.at += FRAME as f64;
        let size = FRAME / layout.grid.plan.symbols;
        let keep = (layout.grid.plan.every as usize + 1) * size;
        let gone = (follow.at as usize)
            .saturating_sub(keep)
            .min(self.audio.len());
        self.audio.drain(..gone);
        follow.at -= gone as f64;
        self.follow = Some(follow);
    }
}

/// Add how strong the signal is at each delay, from a guard early to a guard
/// late.
fn add_delays(channel: &[Complex32], plan: &Plan, delays: &mut [f32]) {
    let count = channel.len() as f32;
    for (n, power) in delays.iter_mut().enumerate() {
        let delay = (n * DELAY) as f32 - plan.guard as f32;
        let step = Complex32::from_polar(1.0, TAU * delay / plan.len as f32);
        let mut turn = Complex32::new(1.0, 0.0);
        let mut sum = Complex32::default();
        for (k, h) in channel.iter().enumerate() {
            let window = 1.0 - (TAU * (k as f32 + 0.5) / count).cos();
            sum += h * turn * window;
            turn *= step;
        }
        *power += sum.norm_sqr();
    }
}

/// The middle between the first and the last echo that matter, in samples.
fn middle(delays: &[f32]) -> f64 {
    let least = 0.06 * delays.iter().copied().fold(0.0, f32::max);
    let first = delays.iter().position(|p| *p > least).unwrap_or(0);
    let last = delays.iter().rposition(|p| *p > least).unwrap_or(0);
    ((first + last) * DELAY) as f64 / 2.0
}

/// The data that ends with the newest frame.
fn read_data(follow: &mut Follow, form: Form, cells: usize) -> Option<Vec<bool>> {
    if follow.code.as_ref().is_none_or(|(old, ..)| *old != form) {
        let code = Code::data(form.points, form.strong, cells);
        follow.code = Some((form, code, super::code::order(cells, 5)));
    }
    let (_, code, order) = follow.code.as_ref()?;
    let depth = if form.long { SPREAD } else { 1 };
    let first = follow.past.len().checked_sub(depth)?;
    let mut all = vec![(Complex32::default(), 0.0); cells];
    for (n, to) in order.iter().enumerate() {
        all[*to] = *follow.past[first + n % depth].get(n)?;
    }
    Some(code.decode(&all))
}
