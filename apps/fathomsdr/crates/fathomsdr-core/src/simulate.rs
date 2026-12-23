//! Made-up signals for every mode, to try a receiver without one.
//!
//! They are made on this computer and are the same each time. Nothing here
//! was heard on the air, and nothing sends it.

use std::f64::consts::TAU;

use crate::rds::MadeUpData;
use crate::recording::Datatype;
use crate::samples::Iq;
use crate::Demod;

/// What to make.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scene {
    /// AM, narrow FM, both sidebands and Morse around 7.1 MHz.
    Modes,
    /// FM broadcast stations around 100.1 MHz: strong and in stereo, weak and
    /// in stereo, and mono.
    Broadcast,
}

/// Where a signal is, and how to hear it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MadeUp {
    /// The frequency to tune to, Hz.
    pub dial_hz: f64,
    pub demod: Demod,
    pub width_hz: f64,
    /// What it is, for a list.
    pub about: &'static str,
}

const FM: Demod = Demod::Fm {
    deviation_hz: 3_000.0,
};
const WIDE: Demod = Demod::Fm {
    deviation_hz: 75_000.0,
};
const CW: Demod = Demod::Cw { pitch_hz: 600.0 };

const fn made_up(dial_hz: f64, demod: Demod, width_hz: f64, about: &'static str) -> MadeUp {
    MadeUp {
        dial_hz,
        demod,
        width_hz,
        about,
    }
}

const MODES: [MadeUp; 5] = [
    made_up(7_062_000.0, CW, 500.0, "Morse: TEST"),
    made_up(7_075_000.0, Demod::Lsb, 2_700.0, "1200 Hz tone"),
    made_up(7_088_000.0, Demod::Usb, 2_700.0, "800 and 1500 Hz tones"),
    made_up(7_120_000.0, Demod::Am, 6_000.0, "1000 Hz tone"),
    made_up(7_135_000.0, FM, 12_500.0, "600 Hz tone"),
];
const BROADCAST: [MadeUp; 3] = [
    made_up(99_800_000.0, WIDE, 200_000.0, "stereo and weak, 800 Hz"),
    made_up(
        100_300_000.0,
        WIDE,
        200_000.0,
        "stereo, left 1000 Hz, then right 400 Hz",
    ),
    made_up(100_000_000.0, WIDE, 200_000.0, "mono, 600 Hz"),
];

/// `TEST` in Morse, one character for each length of a dot.
const TEST: &[u8] = b"111000100010101000111000000000";
/// 20 words a minute.
const DOT_S: f64 = 0.06;

impl Scene {
    /// `modes` or `fm`.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "modes" => Some(Self::Modes),
            "fm" => Some(Self::Broadcast),
            _ => None,
        }
    }

    #[must_use]
    pub fn sample_rate(self) -> f64 {
        match self {
            Self::Modes => 96_000.0,
            Self::Broadcast => 1_024_000.0,
        }
    }

    #[must_use]
    pub fn center_hz(self) -> f64 {
        match self {
            Self::Modes => 7_100_000.0,
            Self::Broadcast => 100_100_000.0,
        }
    }

    /// How its samples are best kept.
    #[must_use]
    pub fn datatype(self) -> Datatype {
        match self {
            Self::Modes => Datatype::Ci16Le,
            Self::Broadcast => Datatype::Cu8,
        }
    }

    #[must_use]
    pub fn signals(self) -> &'static [MadeUp] {
        match self {
            Self::Modes => &MODES,
            Self::Broadcast => &BROADCAST,
        }
    }
}

/// Makes the samples of a [`Scene`], from its start.
pub struct Simulation {
    scene: Scene,
    made: u64,
    dice: u64,
    /// Turns of each station so far.
    phases: [f64; 3],
    /// The radio data of the two stereo stations.
    data: Option<[MadeUpData; 2]>,
}

impl Simulation {
    #[must_use]
    pub fn new(scene: Scene) -> Self {
        Self {
            scene,
            made: 0,
            dice: 0x9e37_79b9_7f4a_7c15,
            phases: [0.0; 3],
            data: (scene == Scene::Broadcast).then(made_up_data),
        }
    }

    #[must_use]
    pub fn scene(&self) -> Scene {
        self.scene
    }

    /// Fill `out` with what comes next.
    pub fn fill(&mut self, out: &mut [Iq]) {
        for sample in out {
            let t = self.made as f64 / self.scene.sample_rate();
            self.made += 1;
            let (re, im) = match self.scene {
                Scene::Modes => modes(t),
                Scene::Broadcast => self.stations(t),
            };
            *sample = [(re + self.noise()) as f32, (im + self.noise()) as f32];
        }
    }

    /// White enough, with a standard deviation of 0.002.
    fn noise(&mut self) -> f64 {
        let mut sum = 0.0;
        for _ in 0..4 {
            self.dice ^= self.dice << 13;
            self.dice ^= self.dice >> 7;
            self.dice ^= self.dice << 17;
            sum += (self.dice >> 11) as f64 / (1u64 << 53) as f64 - 0.5;
        }
        0.002 * sum * 3f64.sqrt()
    }

    fn stations(&mut self, t: f64) -> (f64, f64) {
        let side = |hz: f64, height: f64| {
            // The treble as ITU-R BS.450 has it, with 50 µs.
            let w = TAU * hz * 50e-6;
            height * (1.0 + w * w).sqrt() * (TAU * (hz * t).fract()).sin()
        };
        let stereo = |left: f64, right: f64| {
            let theta = TAU * (19_000.0 * t).fract();
            (left + right) / 2.0 + (left - right) / 2.0 * (2.0 * theta).sin() + 0.09 * theta.sin()
        };
        let first = t.fract() < 0.5;
        let on = |yes: bool| if yes { 0.7 } else { 0.0 };
        let data = self.data.as_ref().map_or([0.0; 2], |data| {
            // About 2 kHz of deviation.
            data.each_ref().map(|d| 0.027 * d.at(t))
        });
        let sent = [
            (0.02, stereo(side(800.0, 0.7), 0.0) + data[0]),
            (
                0.4,
                stereo(side(1_000.0, on(first)), side(400.0, on(!first))) + data[1],
            ),
            (0.2, side(600.0, 0.6)),
        ];
        let rate = self.scene.sample_rate();
        let (mut re, mut im) = (0.0, 0.0);
        for ((signal, phase), (height, sound)) in BROADCAST.iter().zip(&mut self.phases).zip(sent) {
            let offset = signal.dial_hz - self.scene.center_hz();
            *phase = (*phase + (offset + 75_000.0 * sound) / rate).fract();
            let (sin, cos) = (TAU * *phase).sin_cos();
            re += height * cos;
            im += height * sin;
        }
        (re, im)
    }
}

/// Identities that no station has: reserved, and without call letters.
fn made_up_data() -> [MadeUpData; 2] {
    let groups = |identity, kind, names: &[&str], text| {
        MadeUpData::new(&MadeUpData::groups(identity, kind, names, text))
    };
    [
        groups(0x0AB1, 1, &["WEAK ONE"], "Made up: a weak station"),
        groups(
            0x0AB2,
            14,
            &["FATHOM", "MADE UP"],
            "Made up: left, then right",
        ),
    ]
}

fn modes(t: f64) -> (f64, f64) {
    let at = |signal: &MadeUp| TAU * ((signal.dial_hz - 7_100_000.0) * t).fract();
    let turn = |angle: f64, height: f64| {
        let (sin, cos) = angle.sin_cos();
        (height * cos, height * sin)
    };
    let tone = |hz: f64| TAU * (hz * t).fract();
    let [cw, lsb, usb, am, fm] = MODES.each_ref().map(at);
    // Rises and falls over 5 ms, so that it does not click.
    let dot = t / DOT_S;
    let key = |n: usize| f64::from(TEST[n % TEST.len()] - b'0');
    let ramp = (dot.fract() * DOT_S / 0.005).min(1.0);
    let n = dot as usize;
    let before = if n == 0 { 0.0 } else { key(n - 1) };
    let keyed = before + (key(n) - before) * (0.5 - 0.5 * (TAU / 2.0 * ramp).cos());
    [
        turn(cw, 0.1 * keyed),
        turn(lsb - tone(1_200.0), 0.1),
        turn(usb + tone(800.0), 0.05),
        turn(usb + tone(1_500.0), 0.05),
        turn(am, 0.1 * (1.0 + 0.6 * tone(1_000.0).sin())),
        // A deviation of 3 kHz at 600 Hz is 5 radians.
        turn(fm + 5.0 * tone(600.0).sin(), 0.1),
    ]
    .into_iter()
    .fold((0.0, 0.0), |sum, s| (sum.0 + s.0, sum.1 + s.1))
}
